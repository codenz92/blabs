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

#[test]
fn web_addresses_are_not_home_folders() {
    let wide = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let websites = [
        "https://quad9.net/home/privacy/",
        "https://quad9.net/home/privacy/now.html",
        "/cast/home/wallpaper/image",
        "/home/cid/",
        "/v1/users/me/keys",
        "/Home/Index/2",
    ];
    for text in websites {
        for data in [text.as_bytes().to_vec(), wide(text)] {
            let (code, out) = blabs(&["--list"], &file("website", &data));
            assert_eq!(code, 0, "{text}\n{out}");
        }
    }
    let homes = [
        "file:///home/kim/x.c",
        "-I/home/kim/include",
        "/rustc/library/core/src/str.rs/home/kim/x.rs",
        "/mnt/home/kim/x.c",
        "wss:///home/kim/x.c",
        "https://docs.rs/index.html#eof/home/kim/x.c",
        "https://docs.rs/url/home/kim/.cargo/x.rs",
        "https://docs.rs/url/Users/kim/x.c",
        "C:/msys64/home/kim/x.c",
        "/Volumes/Work/Users/kim/x.c",
        "https://quad9.net/home/sam/", // Yours counts anywhere.
        "/v1/users/sam/keys",
    ];
    for text in homes {
        for data in [text.as_bytes().to_vec(), wide(text)] {
            let (code, out) = blabs(&["--list"], &file("home", &data));
            assert_eq!(code, 1, "{text}\n{out}");
        }
    }
}
