mod me;

use blabs::{Found, Kind, Me, Place};
use std::{
    env,
    ffi::OsStr,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

const HELP: &str = "\
Finds what a program gives away about whoever built it: your username, home
folder, real name, computer name and email, and any keys left inside.

usage: blabs [options] <file or folder>...

Everything in a folder is checked. It opens .zip, .tar and .gz, and anything
else that's really one of those, like .jar, .apk and .ipa.

  --list         show every place, not only the counts
  --show         don't hide private things
  --also <text>  look for this too, can be used more than once
  --user <name>  look for this username instead of yours
  --help, --version

exit code: 0 nothing found, 1 something found, 2 could not check everything
Emails that aren't yours are listed but don't count, most come from libraries.";

fn main() -> ExitCode {
    let (mut files, mut also, mut user) = (Vec::new(), Vec::new(), None);
    let (mut list, mut show, mut rest) = (false, false, false);
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().and_then(|v| v.into_string().ok()).filter(|v| !v.is_empty());
        match arg.to_str() {
            _ if rest => files.push(arg),
            Some("--") => rest = true,
            Some("--help" | "-h") => return say(HELP),
            Some("--version" | "-V") => return say(concat!("blabs ", env!("CARGO_PKG_VERSION"))),
            Some("--list") => list = true,
            Some("--show") => show = true,
            Some("--user") => match value() {
                Some(name) => user = Some(name),
                None => return fail("--user needs a name"),
            },
            Some("--also") => match value() {
                Some(text) => also.push(text),
                None => return fail("--also needs some text"),
            },
            Some(a) if a.starts_with('-') => return fail(&format!("unknown option {a}")),
            _ => files.push(arg),
        }
    }
    if files.is_empty() {
        return fail("no file or folder given, try --help");
    }

    let me = Me { also, ..me::look_up(user) };
    let (mut found, mut failed) = (false, false);
    for (i, file) in files.iter().enumerate() {
        if files.len() > 1 {
            print(format!("{}{}\n", if i > 0 { "\n" } else { "" }, file.to_string_lossy()));
        }
        match check(file, &me, list, show) {
            Ok((hit, missed)) => {
                found |= hit;
                failed |= missed;
            }
            Err(e) => {
                eprintln!("blabs: {}: {e}", file.to_string_lossy());
                failed = true;
            }
        }
    }
    ExitCode::from(if failed { 2 } else { found as u8 })
}

/// Whether anything was found, and whether anything couldn't be checked.
fn check(file: &OsStr, me: &Me, list: bool, show: bool) -> io::Result<(bool, bool)> {
    let report = blabs::look(Path::new(file), me)?;
    // Names inside a file can be private too, and a zip from somewhere else can have anything in them.
    let name = |name: &str| safe(&if show { name.to_string() } else { blabs::hide(name, me) });
    const ENOUGH: usize = 10;
    for (inside, why) in report.missed.iter().take(ENOUGH) {
        let slash = if inside.is_empty() { "" } else { "/" };
        eprintln!("blabs: {}{slash}{}: {why}", file.to_string_lossy(), name(inside));
    }
    if report.missed.len() > ENOUGH {
        eprintln!("blabs: and {} more", report.missed.len() - ENOUGH);
    }

    let mut out = Vec::new();
    // Why there's nothing to look for, if there isn't.
    let unknown = |kind: Kind, missing: bool| {
        let why = me.skipped.iter().find(|(k, _)| *k == kind).map_or("don't know yours, use --also", |(_, why)| why);
        missing.then(|| format!("not checked, {why}"))
    };
    let mut rows = vec![
        (Kind::Home, "home folders", None),
        (Kind::Username, "username", unknown(Kind::Username, me.searchable_username().is_none())),
        (Kind::Name, "real name", unknown(Kind::Name, me.names.is_empty())),
        (Kind::Computer, "computer name", unknown(Kind::Computer, me.computers.is_empty())),
        (Kind::Email, "your email", unknown(Kind::Email, me.emails.is_empty())),
        (Kind::Key, "keys", None),
        (Kind::OtherEmail, "other emails", None),
    ];
    if !me.also.is_empty() {
        rows.insert(6, (Kind::Also, "also", None));
    }
    if report.is_folder || report.inside > 0 {
        writeln!(out, "{:<15}{}", "looked in", count(report.inside, "file"))?;
    }
    for (kind, label, not_checked) in rows {
        let these: Vec<_> = report.found.iter().filter(|f| f.hit.kind == kind).collect();
        let places = if these.is_empty() { "none".into() } else { count(these.len(), "place") };
        writeln!(out, "{label:<15}{}", not_checked.unwrap_or(places))?;
        let mut last = "";
        for Found { file, place, hit } in these.into_iter().filter(|_| list) {
            if file != last {
                writeln!(out, "  {}", name(file))?;
                last = file;
            }
            let indent = if file.is_empty() { "" } else { "  " };
            match place {
                Place::Name => writeln!(out, "  {indent}in its name")?,
                Place::Owner => writeln!(out, "  {indent}as its owner")?,
                Place::Inside => writeln!(
                    out,
                    "  {indent}{:#010x}  {}",
                    hit.offset,
                    safe(if show { &hit.text } else { &hit.masked })
                )?,
            }
        }
    }
    if !report.missed.is_empty() {
        writeln!(out, "{:<15}{}", "couldn't check", count(report.missed.len(), "file"))?;
    }

    let any = |test: fn(&blabs::Hit) -> bool| report.found.iter().any(|f| test(&f.hit));
    let this = if report.is_folder { "this folder" } else { "this file" };
    let result = match (any(|h| h.yours && h.kind != Kind::Key), any(|h| h.kind == Kind::Key)) {
        (true, true) => format!("{this} knows who you are, and has a key in it"),
        (true, false) => format!("{this} knows who you are"),
        (false, true) => format!("{this} has a key in it"),
        _ if any(|h| h.kind == Kind::Home) => format!("{this} knows who somebody is"),
        _ if !report.missed.is_empty() => "nothing found, but not everything was checked".into(),
        _ => "nothing found".into(),
    };
    writeln!(out, "{:<15}{result}", "result")?;
    print(out);
    Ok((any(|h| h.kind != Kind::OtherEmail), !report.missed.is_empty()))
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Without anything that could make a terminal do something other than print it.
fn safe(text: &str) -> String {
    text.replace(char::is_control, "?")
}

/// It's fine if nothing is listening any more. `head` stops once it has enough.
fn print(text: impl AsRef<[u8]>) {
    if let Err(e) = io::stdout().write_all(text.as_ref()) {
        if e.kind() != io::ErrorKind::BrokenPipe {
            eprintln!("blabs: {e}");
            std::process::exit(2);
        }
    }
}

fn say(text: &str) -> ExitCode {
    print(format!("{text}\n"));
    ExitCode::SUCCESS
}

fn fail(why: &str) -> ExitCode {
    eprintln!("blabs: {why}");
    ExitCode::from(2)
}
