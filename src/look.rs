//! Looks through a file or a folder, and everything inside it.

use crate::{
    emails, ends_path, find, gzip, homes,
    inflate::TOO_BIG,
    keys, masked, merge, scan, scan_text, tar,
    zip::{self, Entry, CANT_OPEN},
    Hit, Kind, Me,
};
use std::{
    fs, io,
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
    sync::{Mutex, MutexGuard},
    thread,
};

/// Files bigger than this take turns, so that a few of them at once don't fill the memory.
const BIG: u64 = 64 << 20;

/// The most one file can unpack to. A zip of a few kilobytes can be made to fill all the memory there is.
const BIGGEST: u64 = 1 << 30;

/// The most that everything in one file can unpack to, zips inside it included.
const MOST: u64 = 8 << 30;

/// How many files deep to go. It's possible to make a zip that contains itself.
const DEEPEST: usize = 8;

/// What was found, and what couldn't be looked at.
#[derive(Default)]
pub struct Report {
    pub is_folder: bool,
    pub found: Vec<Found>,
    /// How many files inside it were looked through.
    pub inside: usize,
    /// Files that couldn't be checked, and why. The name is empty for the file that was asked about.
    pub missed: Vec<(String, String)>,
}

pub struct Found {
    /// Which file inside, or empty for the file that was asked about.
    pub file: String,
    pub place: Place,
    pub hit: Hit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Inside,
    /// In the name of the file.
    Name,
    /// Tars keep the username of whoever packed them.
    Owner,
}

impl Report {
    fn add(&mut self, other: Report) {
        self.found.extend(other.found);
        self.inside += other.inside;
        self.missed.extend(other.missed);
    }
}

/// Looks through a file, or everything in a folder. Zips and tars are opened, and so is anything like that inside them.
pub fn look(path: &Path, me: &Me) -> io::Result<Report> {
    if !fs::metadata(path)?.is_dir() {
        let first = Inside { me, used: &AtomicU64::new(0), deep: 0, alone: true };
        return Ok(first.look_in(fs::read(path)?, "", &mut Turn::new(&Mutex::new(()))));
    }
    let mut report = Report { is_folder: true, ..Report::default() };
    let items = walk(path, &mut report)?;
    let look_at = |item: &Item, turn: &mut Turn| {
        let mut report = look_at_text(&item.name, Place::Name, &item.name, me);
        let data = match &item.kind {
            Is::Folder => return report,
            Is::Link(to) => Ok(to.clone().into_bytes()),
            Is::File(size) => {
                turn.wait_if(*size > BIG);
                fs::read(&item.path)
            }
        };
        match data {
            Ok(data) => {
                report.inside += 1;
                let inside = Inside { me, used: &AtomicU64::new(0), deep: 0, alone: false };
                report.add(inside.look_in(data, &item.name, turn));
            }
            Err(e) => report.missed.push((item.name.clone(), e.to_string())),
        }
        report
    };
    each(&items, look_at).into_iter().for_each(|r| report.add(r));
    Ok(report)
}

/// `name` with everything private starred out.
pub fn hide(name: &str, me: &Me) -> String {
    // Paths inside a zip don't start with a slash, but /Users/ is only a home folder with one.
    let text = format!("/{name}");
    let data = text.as_bytes();
    let mine = me.names.iter().chain(&me.computers).chain(&me.emails).chain(&me.also).chain(&me.username);
    let mut hide: Vec<_> = mine.flat_map(|text| find(data, text)).collect();
    hide.extend(keys(data).into_iter().map(|(_, secret)| secret));
    hide.extend(homes(data).into_iter().map(|(_, owner)| owner));
    hide.extend(emails(data).into_iter().map(|r| r.start..r.start + text[r].find('@').unwrap_or(0)));
    masked(data, 1..data.len(), &merge(hide))
}

#[derive(Clone, Copy)]
struct Inside<'a> {
    me: &'a Me,
    /// How much has been unpacked so far from the file this is all in.
    used: &'a AtomicU64,
    /// How many files this is inside.
    deep: usize,
    /// Whether nothing else is being looked at.
    alone: bool,
}

impl Inside<'_> {
    /// `name` is how to get to this file from the top.
    fn look_in(self, mut data: Vec<u8>, name: &str, turn: &mut Turn) -> Report {
        let mut report = Report::default();
        let mut miss = |why: &str| report.missed.push((name.to_string(), why.to_string()));
        if is_closed(&data) {
            miss(CANT_OPEN);
        }
        let mut unzipped = None;
        if gzip::is_gzip(&data) {
            match self.gunzip(&data, turn) {
                Ok((inner, packed)) => {
                    packed.into_iter().for_each(|r| data[r].fill(0));
                    unzipped = Some(inner);
                }
                Err(why) => miss(why),
            }
        }
        let (mut entries, mut problem) = tar::entries(&data);
        if entries.is_empty() {
            (entries, problem) = zip::entries(&data);
        }
        problem.into_iter().for_each(&mut miss);
        if self.deep == DEEPEST && !entries.is_empty() {
            entries.clear();
            miss("too many files packed inside each other");
        }

        let look_at = |entry: &Entry, turn: &mut Turn| self.look_at(entry, &data, name, turn);
        // In a folder there are other files being looked at already.
        let inside: Vec<_> =
            if self.alone { each(&entries, look_at) } else { entries.iter().map(|e| look_at(e, turn)).collect() };

        // What's left is anything around the files, and the list of them. Don't count what was in the files again.
        for (entry, (_, opened)) in entries.iter().zip(&inside) {
            entry.details.iter().for_each(|r| data[r.clone()].fill(0));
            if *opened {
                data[entry.packed.clone()].fill(0);
            }
        }
        let found = |hit| Found { file: name.to_string(), place: Place::Inside, hit };
        let hits = scan(&data, self.me).into_iter().filter(|hit| !is_web_address(&data, hit));
        report.found.extend(hits.map(found));
        inside.into_iter().for_each(|(r, _)| report.add(r));

        if let Some(inner) = unzipped {
            drop(data);
            let mut inner = Inside { deep: self.deep + 1, ..self }.look_in(inner, name, turn);
            // It's one file, unless it's a tar.
            inner.inside = inner.inside.max(1);
            // Where things are is counted from the start of what came out, not of this file.
            let unpacked = if name.is_empty() { "(unpacked)".to_string() } else { format!("{name} (unpacked)") };
            inner.found.iter_mut().filter(|f| f.file == name).for_each(|f| f.file.clone_from(&unpacked));
            report.add(inner);
        }
        report
    }

    /// Looks at a file inside this one, and says whether it could be opened.
    fn look_at(self, entry: &Entry, data: &[u8], outer: &str, turn: &mut Turn) -> (Report, bool) {
        let name = if outer.is_empty() { entry.name.clone() } else { format!("{outer}/{}", entry.name) };
        let mut report = look_at_text(&entry.name, Place::Name, &name, self.me);
        report.add(look_at_text(&entry.owner, Place::Owner, &name, self.me));
        if entry.is_folder() {
            return (report, true);
        }
        turn.wait_if(entry.size > BIG);
        let fits = entry.size <= BIGGEST && self.used.fetch_add(entry.size, Relaxed) + entry.size <= MOST;
        let unpacked = if fits { entry.unpack(data) } else { Err(TOO_BIG) };
        let opened = unpacked.is_ok();
        match unpacked {
            Ok(inner) => {
                report.inside += 1;
                report.add(Inside { deep: self.deep + 1, alone: false, ..self }.look_in(inner, &name, turn));
            }
            Err(why) => report.missed.push((name, why.to_string())),
        }
        (report, opened)
    }

    fn gunzip(self, data: &[u8], turn: &mut Turn) -> Result<(Vec<u8>, Vec<Range<usize>>), &'static str> {
        if self.deep == DEEPEST {
            return Err("too many files packed inside each other");
        }
        // There's no telling how big it is until it's out.
        let mut out = gzip::unpack(data, BIG as usize);
        if out == Err(TOO_BIG) {
            turn.wait_if(true);
            out = gzip::unpack(data, BIGGEST as usize);
        }
        let size = out.as_ref().map_or(0, |(out, _)| out.len() as u64);
        if self.used.fetch_add(size, Relaxed) + size > MOST {
            return Err(TOO_BIG);
        }
        out
    }
}

/// Whether it's compressed or packed in some way that can't be opened here.
fn is_closed(data: &[u8]) -> bool {
    const STARTS: [&[u8]; 9] = [
        b"\xfd7zXZ\0",             // .xz
        b"\x28\xb5\x2f\xfd",       // .zst
        b"\x04\x22\x4d\x18",       // .lz4
        b"7z\xbc\xaf\x27\x1c",     // .7z
        b"Rar!\x1a\x07",           // .rar
        b"MSCF\0\0\0\0",           // .cab
        b"xar!\0",                 // .pkg on macOS
        b"!<arch>\ndebian-binary", // .deb
        b"\xed\xab\xee\xdb",       // .rpm
    ];
    let bzip2 = data.starts_with(b"BZh") && data[3..].get(1..7) == Some(b"1AY&SY");
    let dmg = data.len() >= 512 && data[data.len() - 512..].starts_with(b"koly\0\0\0");
    bzip2 || dmg || STARTS.iter().any(|start| data.starts_with(start))
}

/// Whether what looks like a home folder is part of a website, like `quad9.net/home/privacy/` or `/pages/home/menu/`.
/// Only for other people's folders. Yours is worth knowing about wherever it is.
fn is_web_address(data: &[u8], hit: &Hit) -> bool {
    /// Where home folders are sometimes kept, instead of at the top.
    const PLACES: [&str; 9] = ["mnt", "media", "net", "nfs", "export", "usr", "var", "data", "rootfs"];
    // Websites hardly ever have /Users/ in them, and never a hidden folder like .cargo.
    let real = !hit.text.starts_with('/') || hit.text.starts_with("/Users/") || hit.text.contains("/.");
    if hit.kind != Kind::Home || hit.yours || real {
        return false;
    }
    if !hit.text.starts_with("/home/") {
        return true; // Real ones are never /users/ or /Home/.
    }
    let step = if data.get(hit.offset + 1) == Some(&0) { 2 } else { 1 }; // UTF-16 or not.
    let back = (1..300).map_while(|i| data.get(hit.offset.checked_sub(i * step)?)).take_while(|b| !ends_path(b));
    let mut before: Vec<u8> = back.copied().collect();
    before.reverse();
    let before = String::from_utf8_lossy(&before);
    // Programs can store text with no gap after it, so a path can start where a web address ends.
    if let Some((kind, site)) = before.rsplit_once("://") {
        return !kind.ends_with("file") && !site.is_empty() && !site.contains('#');
    }
    let nothing_in_it = hit.text.ends_with('/') && hit.text.matches('/').count() == 3;
    // With a dot, it's the end of a file name, and another path starts right after it.
    let in_a_folder = before.rsplit_once('/').is_some_and(|(_, last)| !last.is_empty() && !last.contains('.'));
    let place = before.split('/').nth(1).is_some_and(|first| PLACES.contains(&first)) || before.contains(":/");
    nothing_in_it || in_a_folder && !place
}

/// Looks at something that was kept about `file`.
fn look_at_text(text: &str, place: Place, file: &str, me: &Me) -> Report {
    let data = format!("/{text}").into_bytes();
    let hits = scan_text(&data, me, None).into_iter().filter(|hit| !is_web_address(&data, hit));
    let found = hits.map(|hit| Found { file: file.to_string(), place, hit }).collect();
    Report { found, ..Report::default() }
}

struct Item {
    path: PathBuf,
    /// The way to it from the folder that was asked about.
    name: String,
    kind: Is,
}

enum Is {
    Folder,
    File(u64),
    Link(String),
}

/// Everything in a folder and the folders inside it, in order of name.
fn walk(top: &Path, report: &mut Report) -> io::Result<Vec<Item>> {
    let mut items = Vec::new();
    fs::read_dir(top)?;
    let mut folders = vec![(top.to_path_buf(), String::new())];
    while let Some((folder, inside)) = folders.pop() {
        let folder = match fs::read_dir(folder) {
            Ok(folder) => folder,
            Err(e) => {
                report.missed.push((inside, e.to_string()));
                continue;
            }
        };
        for item in folder {
            let item = match item {
                Ok(item) => item,
                Err(e) => {
                    report.missed.push((inside.clone(), e.to_string()));
                    continue;
                }
            };
            let path = item.path();
            let mut name = format!("{inside}{}", item.file_name().to_string_lossy());
            let kind = item.metadata().and_then(|about| {
                Ok(if about.is_symlink() {
                    // Don't follow it, or it could lead anywhere. But where it leads is stored in it, and can have a name in.
                    Some(Is::Link(fs::read_link(&path)?.to_string_lossy().into_owned()))
                } else if about.is_dir() {
                    name.push('/');
                    folders.push((path.clone(), name.clone()));
                    Some(Is::Folder)
                } else {
                    // Pipes and devices have nothing in them, and reading one can wait forever.
                    about.is_file().then_some(Is::File(about.len()))
                })
            });
            match kind {
                Ok(Some(kind)) => items.push(Item { path, name, kind }),
                Ok(None) => {}
                Err(e) => report.missed.push((name, e.to_string())),
            }
        }
    }
    items.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(items)
}

/// Only one worker at a time can have big files open.
struct Turn<'a> {
    lock: &'a Mutex<()>,
    mine: Option<MutexGuard<'a, ()>>,
}

impl<'a> Turn<'a> {
    fn new(lock: &'a Mutex<()>) -> Turn<'a> {
        Turn { lock, mine: None }
    }

    /// Once it's had, it's kept until this job is done.
    fn wait_if(&mut self, big: bool) {
        if big && self.mine.is_none() {
            self.mine = self.lock.lock().ok();
        }
    }
}

/// Does the work for every job, a few at once, and gives the answers in the same order.
fn each<T: Sync, R: Send>(jobs: &[T], work: impl Fn(&T, &mut Turn) -> R + Sync) -> Vec<R> {
    let (next, turn, done) = (AtomicUsize::new(0), Mutex::new(()), Mutex::new(Vec::new()));
    // Looking through a file already uses three threads.
    let workers = thread::available_parallelism().map_or(1, |n| n.get().div_ceil(2)).min(jobs.len());
    thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Relaxed);
                let Some(job) = jobs.get(i) else { break };
                let answer = work(job, &mut Turn::new(&turn));
                done.lock().expect("a worker failed").push((i, answer));
            });
        }
    });
    let mut done = done.into_inner().expect("a worker failed");
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, answer)| answer).collect()
}
