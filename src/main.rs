mod me;

use blabs::{Kind, Me};
use std::{env, ffi::OsString, fs, process::ExitCode};

const HELP: &str = "\
Finds what a program gives away about whoever built it: your username, home
folder, real name, computer name and email, and any keys left inside.

usage: blabs [options] <file>...

  --list         show every place, not only the counts
  --show         don't black out private things
  --also <text>  look for this too, can be used more than once
  --user <name>  look for this username instead of yours
  --help, --version

exit code: 0 nothing found, 1 something found, 2 could not check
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
        return fail("no file given, try --help");
    }

    let me = Me { also, ..me::look_up(user) };
    let (mut found, mut failed) = (false, false);
    for (i, file) in files.iter().enumerate() {
        if files.len() > 1 {
            println!("{}{}", if i > 0 { "\n" } else { "" }, file.to_string_lossy());
        }
        match check(file, &me, list, show) {
            Ok(hit) => found |= hit,
            Err(e) => {
                eprintln!("blabs: {}: {e}", file.to_string_lossy());
                failed = true;
            }
        }
    }
    ExitCode::from(if failed { 2 } else { found as u8 })
}

fn check(file: &OsString, me: &Me, list: bool, show: bool) -> std::io::Result<bool> {
    let hits = blabs::scan(&fs::read(file)?, me);
    let unknown = |missing: bool| missing.then_some("not checked, don't know yours, use --also");
    let username = match &me.username {
        Some(_) if me.searchable_username().is_none() => Some("not checked, too common a word"),
        name => unknown(name.is_none()),
    };
    let mut rows = vec![
        (Kind::Home, "home folders", None),
        (Kind::Username, "username", username),
        (Kind::Name, "real name", unknown(me.names.is_empty())),
        (Kind::Computer, "computer name", unknown(me.computers.is_empty())),
        (Kind::Email, "your email", unknown(me.emails.is_empty())),
        (Kind::Key, "keys", None),
        (Kind::OtherEmail, "other emails", None),
    ];
    if !me.also.is_empty() {
        rows.insert(6, (Kind::Also, "also", None));
    }
    for (kind, label, not_checked) in rows {
        let these: Vec<_> = hits.iter().filter(|h| h.kind == kind).collect();
        println!("{label:<15}{}", not_checked.map_or_else(|| places(these.len()), String::from));
        for h in these.iter().filter(|_| list) {
            println!("  {:#010x}  {}", h.offset, if show { &h.text } else { &h.masked });
        }
    }

    let any = |test: fn(&blabs::Hit) -> bool| hits.iter().any(test);
    let result = match (any(|h| h.yours && h.kind != Kind::Key), any(|h| h.kind == Kind::Key)) {
        (true, true) => "this file knows who you are, and has a key in it",
        (true, false) => "this file knows who you are",
        (false, true) => "this file has a key in it",
        _ if any(|h| h.kind == Kind::Home) => "this file knows who somebody is",
        _ => "nothing found",
    };
    println!("{:<15}{result}", "result");
    Ok(any(|h| h.kind != Kind::OtherEmail))
}

fn places(n: usize) -> String {
    match n {
        0 => "none".into(),
        1 => "1 place".into(),
        n => format!("{n} places"),
    }
}

fn say(text: &str) -> ExitCode {
    println!("{text}");
    ExitCode::SUCCESS
}

fn fail(why: &str) -> ExitCode {
    eprintln!("blabs: {why}");
    ExitCode::from(2)
}
