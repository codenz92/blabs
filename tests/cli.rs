use std::{fs, path::PathBuf, process::Command};

fn file(name: &str, data: &[u8]) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::write(&path, data).unwrap();
    path
}

fn blabs(args: &[&str], path: &PathBuf) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_blabs")).args(["--user", "sam"]).args(args).arg(path).output().unwrap();
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap())
}

#[test]
fn finds_you_and_hides_your_name() {
    let (code, out) = blabs(&["--list"], &file("guilty", b"\x7fELF\0/Users/sam/dev/x.c\0"));
    assert_eq!(code, 1);
    assert!(out.contains("this file knows who you are") && out.contains("/Users/*****/dev/x.c"), "{out}");
    assert!(!out.contains("sam"), "{out}");
}

#[test]
fn show_prints_the_real_path() {
    let (_, out) = blabs(&["--list", "--show"], &file("shown", b"/Users/sam/dev/x.c\0"));
    assert!(out.contains("/Users/sam/dev/x.c"), "{out}");
}

#[test]
fn somebody_else() {
    let (code, out) = blabs(&[], &file("other", b"/home/kim/x.c\0"));
    assert_eq!(code, 1);
    assert!(out.contains("this file knows who somebody is"), "{out}");
}

#[test]
fn clean_file() {
    let (code, out) = blabs(&[], &file("clean", b"hello\0"));
    assert_eq!(code, 0);
    assert!(out.contains("nothing found"), "{out}");
}

#[test]
fn missing_file_is_an_error() {
    assert_eq!(blabs(&[], &PathBuf::from("does-not-exist")).0, 2);
}

#[test]
fn looks_for_extra_text() {
    let (code, out) = blabs(&["--also", "Project Moth"], &file("also", b"project moth v2\0"));
    assert_eq!(code, 1);
    assert!(out.contains("also           1 place"), "{out}");
}

#[test]
fn other_peoples_emails_dont_count() {
    let (code, out) = blabs(&["--list"], &file("emails", b"by kim@corp.test\0"));
    assert_eq!(code, 0);
    assert!(out.contains("other emails   1 place") && out.contains("by *****@corp.test"), "{out}");
}
