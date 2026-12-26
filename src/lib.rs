//! Looks through the raw bytes of files for things that identify who built them.

mod gzip;
mod inflate;
mod look;
mod tar;
mod zip;

pub use look::{hide, look, Found, Place, Report};
use std::{ops::Range, thread};

/// Printed in place of anything private. Always the same width, so it doesn't give away the length.
pub const MASK: &str = "*****";

/// Stands in for a letter outside ASCII when UTF-16 is squashed to one byte each. Never valid in real text.
const WIDE_LETTER: u8 = 0xff;

/// Accounts, folders and computers that could be anyone's. "runner" is GitHub's build machine.
const COMMON: [&str; 23] = [
    "root",
    "shared",
    "public",
    "user",
    "users",
    "admin",
    "administrator",
    "runner",
    "ubuntu",
    "build",
    "builder",
    "home",
    "test",
    "dev",
    "app",
    "guest",
    "default",
    "localhost",
    "mac",
    "imac",
    "mac-mini",
    "macbook-air",
    "macbook-pro",
];

/// Keys with a recognisable start: name, start, how many characters must follow, symbols allowed besides letters and digits.
const KEYS: [(&str, &str, usize, &[u8]); 16] = [
    ("AWS", "AKIA", 16, b""),
    ("AWS", "ASIA", 16, b""),
    ("GitHub", "ghp_", 36, b""),
    ("GitHub", "gho_", 36, b""),
    ("GitHub", "ghu_", 36, b""),
    ("GitHub", "ghs_", 36, b""),
    ("GitHub", "github_pat_", 82, b"_"),
    ("Slack", "xoxb-", 24, b"-"),
    ("Slack", "xoxp-", 24, b"-"),
    ("Stripe", "sk_live_", 24, b""),
    ("Stripe", "rk_live_", 24, b""),
    ("Google", "AIza", 35, b"_-"),
    ("Anthropic", "sk-ant-", 40, b"_-"),
    ("OpenAI", "sk-proj-", 40, b"_-"),
    ("npm", "npm_", 36, b""),
    ("GitLab", "glpat-", 20, b"_-"),
];

const TOO_COMMON: &str = "too short or common to mean anything";

/// What to look for.
#[derive(Default)]
pub struct Me {
    pub username: Option<String>,
    pub names: Vec<String>,
    pub computers: Vec<String>,
    pub emails: Vec<String>,
    pub also: Vec<String>,
    /// Kinds there was something to look for, but no point, and why.
    pub skipped: Vec<(Kind, &'static str)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Home,
    Username,
    Name,
    Computer,
    Email,
    Key,
    Also,
    OtherEmail,
}

#[derive(Debug)]
pub struct Hit {
    pub kind: Kind,
    /// Where it starts in the file.
    pub offset: usize,
    /// Whether it points at the person in `Me`, not somebody else.
    pub yours: bool,
    /// What was found, with a little of the text around it.
    pub text: String,
    /// The same, with everything private starred out.
    pub masked: String,
}

impl Me {
    /// Drops anything that would match by accident or that isn't private.
    pub fn new(username: Option<String>, names: Vec<String>, computers: Vec<String>, emails: Vec<String>) -> Me {
        let username = username.filter(|n| !n.is_empty());
        let same = |a: &str| username.as_deref().is_some_and(|u| u.eq_ignore_ascii_case(a));
        let mut skipped = Vec::new();
        if names.iter().any(|n| same(n)) {
            skipped.push((Kind::Name, "it's the same as your username"));
        } else if names.iter().any(|n| !n.is_empty()) {
            skipped.push((Kind::Name, TOO_COMMON));
        }
        if computers.iter().any(|c| !c.is_empty()) {
            skipped.push((Kind::Computer, TOO_COMMON));
        }
        let private = |e: &String| e.ends_with("noreply.github.com");
        if emails.iter().any(private) {
            skipped.push((Kind::Email, "yours is already private"));
        }
        if username.as_deref().is_some_and(|n| !searchable(n)) {
            skipped.push((Kind::Username, TOO_COMMON));
        }
        let names = names.into_iter().filter(|n| searchable(n) && !same(n)).collect();
        let computers = computers.into_iter().map(|c| c.strip_suffix(".local").unwrap_or(&c).to_string());
        let computers = computers.filter(|c| searchable(c)).collect();
        let emails = emails.into_iter().filter(|e| e.contains('@') && !private(e)).collect();
        let (names, computers, emails) = (unique(names), unique(computers), unique(emails));
        Me { username, names, computers, emails, also: Vec::new(), skipped }
    }

    /// The username, unless it's a word like "admin" that would be found in every program.
    pub fn searchable_username(&self) -> Option<&str> {
        self.username.as_deref().filter(|n| searchable(n))
    }
}

/// Everything found in `data`, in the order it appears.
pub fn scan(data: &[u8], me: &Me) -> Vec<Hit> {
    // Windows programs store text as UTF-16, two bytes per letter. Squash it to one and look again,
    // once for text starting on an even byte and once for odd.
    let wide = |odd: usize| {
        let squash = |pair: &[u8; 2]| match u16::from_le_bytes(*pair) {
            c @ 0..=0x7f => c as u8,
            // Below 0x2000 are the alphabets: Latin, Greek, Cyrillic and so on. Above it, random data looks like letters.
            c @ 0x80..0x2000 if char::from_u32(c.into()).is_some_and(char::is_alphabetic) => WIDE_LETTER,
            _ => 0,
        };
        let narrow: Vec<u8> = data.get(odd..).unwrap_or(&[]).as_chunks().0.iter().map(squash).collect();
        scan_text(&narrow, me, Some(odd))
    };
    let mut hits = thread::scope(|s| {
        let others = [s.spawn(|| wide(0)), s.spawn(|| wide(1))];
        let mut hits = scan_text(data, me, None);
        hits.extend(others.into_iter().flat_map(|t| t.join().expect("scan failed")));
        hits
    });
    hits.sort_by_key(|h| h.offset);
    hits
}

/// `wide` is set for squashed UTF-16, and says which byte it started on.
fn scan_text(data: &[u8], me: &Me, wide: Option<usize>) -> Vec<Hit> {
    let mut found: Vec<(Kind, Range<usize>, bool)> = Vec::new();
    let mut hide: Vec<Range<usize>> = Vec::new();

    for (range, secret) in keys(data) {
        found.push((Kind::Key, range, true));
        hide.push(secret);
    }
    for (kind, texts) in
        [(Kind::Email, &me.emails), (Kind::Name, &me.names), (Kind::Computer, &me.computers), (Kind::Also, &me.also)]
    {
        for text in texts {
            // Text is often stored with no gap after it, so only insist on a whole word when it's short.
            for range in find(data, text).filter(|r| text.len() >= 8 || whole_word(data, r, wide.is_some())) {
                found.push((kind, range.clone(), true));
                hide.push(range);
            }
        }
    }
    for (path, owner) in homes(data) {
        let name = &data[owner.clone()];
        let yours = me.username.as_deref().is_some_and(|u| u.as_bytes().eq_ignore_ascii_case(name));
        let name = String::from_utf8_lossy(name);
        if !yours && common(&name) {
            continue;
        }
        hide.extend(find(&data[path.clone()], &name).map(|r| r.start + path.start..r.end + path.start));
        found.push((Kind::Home, path, yours));
    }
    let taken = merge(found.iter().map(|f| f.1.clone()).collect());
    for range in emails(data) {
        let at = range.start + data[range.clone()].iter().position(|&b| b == b'@').unwrap_or(0);
        hide.push(range.start..at);
        if !overlaps(&taken, &range) {
            found.push((Kind::OtherEmail, range, false));
        }
    }
    if let Some(name) = &me.username {
        // A username inside a path or an email is already counted there.
        let taken = merge(found.iter().map(|f| f.1.clone()).collect());
        for range in find(data, name) {
            // Exact case only: "sam" the account, not Sam in a list of contributors.
            let exact = &data[range.clone()] == name.as_bytes() && whole_word(data, &range, wide.is_some());
            if me.searchable_username().is_some() && exact && !overlaps(&taken, &range) {
                found.push((Kind::Username, range.clone(), true));
            }
            hide.push(range);
        }
    }

    let hide = merge(hide);
    let hit = |(kind, range, yours): (Kind, Range<usize>, bool)| {
        let around = if kind == Kind::Home { range.clone() } else { context(data, &range) };
        let text = String::from_utf8_lossy(&data[around.clone()]).into_owned();
        Hit {
            kind,
            offset: wide.map_or(range.start, |odd| range.start * 2 + odd),
            yours,
            text,
            masked: masked(data, around, &hide),
        }
    };
    found.into_iter().map(hit).collect()
}

/// Paths inside a home folder, on macOS, Linux and Windows, and where the owner's name is.
fn homes(data: &[u8]) -> Vec<(Range<usize>, Range<usize>)> {
    let mut homes = Vec::new();
    // The last one is a Windows path inside JSON or source code, where every backslash is doubled.
    let roots = [("/Users/", b'/'), ("/home/", b'/'), (":\\Users\\", b'\\'), (":\\\\Users\\\\", b'\\')];
    for (root, sep) in roots {
        for at in find(data, root) {
            let end = at.start + data[at.start..].iter().position(ends_path).unwrap_or(data.len() - at.start);
            let Some(len) = data[at.end..end].iter().position(|&b| b == sep) else { continue };
            let owner = at.end..at.end + len;
            let Ok(name) = std::str::from_utf8(&data[owner.clone()]) else { continue };
            let looks_real = name.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-'));
            if name.is_empty() || !looks_real {
                continue;
            }
            // Windows paths start one byte earlier, at the drive letter.
            let drive = sep == b'\\' && at.start > 0 && data[at.start - 1].is_ascii_alphabetic();
            homes.push((at.start - drive as usize..end, owner));
        }
    }
    homes
}

fn emails(data: &[u8]) -> Vec<Range<usize>> {
    const FILES: [&str; 12] = ["png", "jpg", "jpeg", "gif", "svg", "webp", "js", "ts", "css", "so", "dll", "dylib"];
    let at_signs = data.iter().enumerate().filter(|(_, &b)| b == b'@').map(|(i, _)| i);
    let email = |at: usize| {
        let before = |b: &&u8| b.is_ascii_alphanumeric() || b"._%+-".contains(b);
        let after = |b: &&u8| b.is_ascii_alphanumeric() || b".-".contains(b);
        let len = data[..at].iter().rev().take(64).take_while(before).count();
        let skip = data[at - len..at].iter().take_while(|b| !b.is_ascii_alphanumeric()).count();
        let start = at - len + skip;
        let len = data[at + 1..].iter().take(100).take_while(after).count();
        let domain = std::str::from_utf8(&data[at + 1..at + 1 + len]).ok()?.trim_end_matches(['.', '-']);
        let (site, end) = domain.rsplit_once('.')?;
        let real = at - start >= 2
            && site.len() >= 2
            && site.split('.').all(|part| !part.is_empty())
            && (2..=12).contains(&end.len())
            && end.bytes().all(|b| b.is_ascii_alphabetic());
        // SSH names its algorithms like emails: chacha20-poly1305@openssh.com.
        let not_people =
            ["example", "openssh", "libssh"].iter().any(|s| site == *s || site.ends_with(&format!(".{s}")));
        let ignore = &data[start..at] == b"git" || not_people || FILES.contains(&end);
        (real && !ignore).then_some(start..at + 1 + domain.len())
    };
    at_signs.filter_map(email).collect()
}

/// Where each key is, and the part of it that has to stay secret.
fn keys(data: &[u8]) -> Vec<(Range<usize>, Range<usize>)> {
    let mut keys = Vec::new();
    for (who, start, min, symbols) in KEYS {
        for at in find(data, start).filter(|r| &data[r.clone()] == start.as_bytes()) {
            let len = data[at.end..].iter().take_while(|b| b.is_ascii_alphanumeric() || symbols.contains(b)).count();
            let body = &data[at.end..at.end + len];
            // These two have such plain starts that they turn up inside other encoded data,
            // so they have to stand alone and be exactly the right length.
            let plain = who == "AWS" || who == "Google";
            let encoded = |b: Option<&u8>| b.is_some_and(|b| b.is_ascii_alphanumeric() || b"+/=".contains(b));
            let alone = !encoded(at.start.checked_sub(1).and_then(|i| data.get(i))) && !encoded(data.get(at.end + len));
            let wrong_case = who == "AWS" && body.iter().any(u8::is_ascii_lowercase);
            if len < min || wrong_case || (plain && !(alone && len == min)) {
                continue;
            }
            if !placeholder(body) {
                keys.push((at.start..at.end + len, at.end..at.end + len));
            }
        }
    }
    for at in find(data, "-----BEGIN ") {
        // Programs that read keys contain this header too, so there has to be a key after it.
        let header = &data[at.end..(at.end + 40).min(data.len())];
        let Some(end) = find(header, "PRIVATE KEY-----").next().map(|r| at.end + r.end) else { continue };
        let blank = data[end..].iter().take_while(|b| b.is_ascii_whitespace()).count();
        let base64 = |b: &&u8| b.is_ascii_alphanumeric() || b"+/=\r\n".contains(b);
        let len = data[end + blank..].iter().take_while(base64).count();
        let body = end + blank..end + blank + len;
        if len >= 40 && !placeholder(&data[body.clone()]) {
            keys.push((at.start..body.end, body));
        }
    }
    keys
}

/// "xxxxxxxx" and the example keys used in documentation.
fn placeholder(key: &[u8]) -> bool {
    let mut seen = key.to_vec();
    seen.sort_unstable();
    seen.dedup();
    seen.len() < 8 || find(key, "example").next().is_some()
}

/// The readable text either side of `range`.
fn context(data: &[u8], range: &Range<usize>) -> Range<usize> {
    let text = |b: &&u8| (b' '..=b'~').contains(b);
    let before = data[..range.start].iter().rev().take(30).take_while(text).count();
    let after = data[range.end..].iter().take(30).take_while(text).count();
    range.start - before..range.end + after
}

/// `range` as text, with every part that overlaps `hide` starred out. `hide` must come from `merge`.
fn masked(data: &[u8], range: Range<usize>, hide: &[Range<usize>]) -> String {
    let mut out = String::new();
    let mut at = range.start;
    for h in &hide[hide.partition_point(|h| h.end <= range.start)..] {
        if h.start >= range.end {
            break;
        }
        out += &String::from_utf8_lossy(&data[at..h.start.max(at)]);
        out += MASK;
        at = h.end.min(range.end);
    }
    out + &String::from_utf8_lossy(&data[at..range.end])
}

/// Sorted, with anything that overlaps or touches joined together.
fn merge(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.retain(|r| !r.is_empty());
    ranges.sort_by_key(|r| r.start);
    let mut out: Vec<Range<usize>> = Vec::new();
    for r in ranges {
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

fn overlaps(merged: &[Range<usize>], range: &Range<usize>) -> bool {
    merged.get(merged.partition_point(|m| m.end <= range.start)).is_some_and(|m| m.start < range.end)
}

/// "sam" is a whole word in "/sam/" but not in "sample" or "ēsam".
fn whole_word(data: &[u8], range: &Range<usize>, wide: bool) -> bool {
    let letter = |piece: &[u8]| match piece {
        [b] if wide && *b == WIDE_LETTER => true,
        _ => std::str::from_utf8(piece).is_ok_and(|s| s.chars().all(char::is_alphanumeric)),
    };
    // A letter is one to four bytes long.
    let before = (1..=range.start.min(4)).any(|n| letter(&data[range.start - n..range.start]));
    let after = (1..=(data.len() - range.end).min(4)).any(|n| letter(&data[range.end..range.end + n]));
    !before && !after
}

/// Every place `text` appears, ignoring case.
fn find<'a>(data: &'a [u8], text: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
    let text = text.as_bytes();
    let last = if text.is_empty() { 0 } else { (data.len() + 1).saturating_sub(text.len()) };
    // Nearly all of a file is nothing like `text`. So rule out 64 places at once, by their first two letters.
    // Setting this bit makes capitals small. It muddles some symbols too, but whatever is left is checked properly.
    const SMALL: u8 = 0x20;
    let maybe = move |at: usize| match (text, data.get(at..at + 65)) {
        (&[a, b, ..], Some(d)) => {
            let same = |i: usize| (d[i] | SMALL == a | SMALL) & (d[i + 1] | SMALL == b | SMALL);
            (0..64).fold(false, |any, i| any | same(i))
        }
        _ => true,
    };
    (0..last)
        .step_by(64)
        .filter(move |&at| maybe(at))
        .flat_map(move |at| at..last.min(at + 64))
        .filter(move |&i| data[i..i + text.len()].eq_ignore_ascii_case(text))
        .map(move |i| i..i + text.len())
}

fn ends_path(b: &u8) -> bool {
    *b <= b' ' || *b == 0x7f || b"\"'`<>|*?;,()[]{}".contains(b)
}

/// Whether finding this would mean anything.
fn searchable(text: &str) -> bool {
    text.len() > 2 && !common(text)
}

fn common(text: &str) -> bool {
    COMMON.iter().any(|c| c.eq_ignore_ascii_case(text))
}

fn unique(mut list: Vec<String>) -> Vec<String> {
    list.sort_by_key(|s| s.to_lowercase());
    list.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    list
}

#[cfg(test)]
mod tests;
