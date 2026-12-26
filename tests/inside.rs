//! Folders, zips and tars, and ones that have been tampered with.

use std::{fs, path::Path, path::PathBuf, process::Command};

const PATH: &[u8] = b"\0/Users/sam/dev/x.c\0";

struct File<'a> {
    name: &'a str,
    method: u16,
    flags: u16,
    packed: &'a [u8],
    data: &'a [u8],
}

fn plain<'a>(name: &'a str, data: &'a [u8]) -> File<'a> {
    File { name, method: 0, flags: 0, packed: data, data }
}

fn zip(files: &[File]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for f in files {
        let crc = !f.data.iter().fold(!0u32, |crc, &b| {
            (0..8).fold(crc ^ b as u32, |n, _| if n & 1 == 1 { n >> 1 ^ 0xedb8_8320 } else { n >> 1 })
        });
        let mut about = [20, f.flags, f.method, 0, 0].map(u16::to_le_bytes).concat();
        about.extend([crc, f.packed.len() as u32, f.data.len() as u32].map(u32::to_le_bytes).concat());
        about.extend([f.name.len() as u16, 0].map(u16::to_le_bytes).concat());
        list.extend([b"PK\x01\x02\x14\0", &about[..], &[0; 10], &(out.len() as u32).to_le_bytes()].concat());
        list.extend(f.name.as_bytes());
        out.extend([b"PK\x03\x04", &about[..], f.name.as_bytes(), f.packed].concat());
    }
    let (n, start) = ((files.len() as u16).to_le_bytes(), (out.len() as u32).to_le_bytes());
    let size = (list.len() as u32).to_le_bytes();
    [&out[..], &list, b"PK\x05\x06\0\0\0\0", &n, &n, &size, &start, &[0; 2]].concat()
}

fn file(name: &str, data: &[u8]) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::write(&path, data).unwrap();
    path
}

/// The exit code, and everything it printed, errors too.
fn blabs(path: &Path) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_blabs")).args(["--user", "sam", "--list"]).arg(path).output().unwrap();
    (out.status.code().unwrap(), String::from_utf8([out.stdout, out.stderr].concat()).unwrap())
}

#[track_caller]
fn expect(path: &Path, code: i32, parts: &[&str]) {
    let (got, out) = blabs(path);
    assert_eq!(got, code, "{out}");
    for part in parts {
        assert!(out.contains(part), "{part:?} is missing from:\n{out}");
    }
    assert!(!out.replace(&*path.to_string_lossy(), "").contains("sam"), "{out}");
}

#[test]
fn opens_a_zip() {
    let zip = zip(&[plain("read.me", b"hi"), plain("bin/app", PATH)]);
    let parts = ["looked in      2 files", "home folders   1 place\n  bin/app\n    0x00000001  /Users/*****/dev/x.c\n"];
    expect(&file("plain.zip", &zip), 1, &parts);
}

#[test]
fn opens_a_compressed_zip() {
    let (data, packed) = deflated();
    let zip = zip(&[File { name: "log", method: 8, flags: 0, packed: &packed, data: &data }]);
    expect(
        &file("packed.zip", &zip),
        1,
        &["looked in      1 file\n", "home folders   40 places", "/Users/*****/dev/moth/"],
    );
}

#[test]
fn opens_zips_inside_zips_and_programs() {
    let inner = zip(&[plain("app", PATH)]);
    let outer = zip(&[plain("lib/in.zip", &inner)]);
    expect(&file("nested.zip", &outer), 1, &["home folders   1 place\n  lib/in.zip/app\n"]);
    let program = [b"\x7fELF PK\x05\x06", PATH, &inner, b"the end", &inner].concat();
    expect(&file("program", &program), 1, &["looked in      2 files", "home folders   3 places"]);
}

#[test]
fn a_zip_inside_itself_ends() {
    let mut data = zip(&[plain("app", PATH)]);
    for _ in 0..20 {
        data = zip(&[plain("z", &data)]);
    }
    expect(&file("deep.zip", &data), 2, &["too many files packed inside each other"]);
}

#[test]
fn looks_at_names() {
    let zip = zip(&[plain("Users/sam/x.c", b""), plain("logs/sam.txt", b""), plain("\x1b[2J.txt", PATH)]);
    let parts =
        ["Users/*****/x.c\n    in its name", "username       1 place\n  logs/*****.txt\n    in its name", "  ?[2J.txt"];
    expect(&file("names.zip", &zip), 1, &parts);
}

#[test]
fn a_folder_called_home_is_not_a_home_folder() {
    let page = zip(&[plain("src/pages/home/menu/index.js", b"hi")]);
    expect(&file("page.zip", &page), 0, &["home folders   none", "nothing found"]);
    let backup = zip(&[plain("home/kim/notes.txt", b"hi")]);
    expect(&file("backup.zip", &backup), 1, &["home folders   1 place", "in its name"]);
}

#[test]
fn says_what_it_couldnt_open() {
    let locked = File { flags: 1, ..plain("a", b"??") };
    let zstd = File { method: 93, ..plain("b", b"??") };
    let damaged = File { data: b"was this", ..plain("c", b"now this") };
    let lies = File { method: 8, packed: b"\x4b\x4c\x84\x01\0", ..plain("d", b"aaa") };
    let parts = [
        "couldn't check 4 files",
        "nothing found, but not everything was checked",
        "/a: needs a password",
        "/b: packed in a way blabs can't open",
        "/c: damaged",
        "/d: damaged",
    ];
    expect(&file("missed.zip", &zip(&[locked, zstd, damaged, lies])), 2, &parts);
    let cut = zip(&[plain("a", b"hi")]);
    expect(&file("cut.zip", &cut[..cut.len() - 9]), 2, &["looks like a zip, but it's damaged"]);
}

/// Without compressing it, which gzip allows.
fn gzip(data: &[u8]) -> Vec<u8> {
    let len = data.len() as u16;
    let crc = &zip(&[plain("", data)])[14..18];
    let block = [&b"\x01"[..], &len.to_le_bytes(), &(!len).to_le_bytes(), data].concat();
    [&b"\x1f\x8b\x08\x08\0\0\0\0\0\x03a.tar\0"[..], &block, crc, &(data.len() as u32).to_le_bytes()].concat()
}

/// One file in a tar, without the empty blocks that end it.
fn tarred(name: &str, kind: u8, link: &str, owner: &str, data: &[u8]) -> Vec<u8> {
    let mut header = [0; 512];
    let mut put = |at: usize, text: &str| header[at..at + text.len()].copy_from_slice(text.as_bytes());
    put(0, name);
    put(124, &format!("{:011o}", data.len()));
    put(148, "        ");
    put(157, link);
    put(257, "ustar\x0000");
    put(265, owner);
    header[156] = kind;
    let sum: u32 = header.iter().map(|&b| b as u32).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut out = [&header, data].concat();
    out.resize(out.len().next_multiple_of(512), 0);
    out
}

#[test]
fn opens_a_tar_and_a_tar_gz() {
    let long = format!("{}/Users/sam/x.c", "d".repeat(100));
    let record = |text: String| format!("{} {text}\n", text.len() + 5);
    let tar = [
        tarred("app/", b'5', "", "kim", b""),
        tarred("app/bin", b'0', "", "sam", PATH),
        tarred("app/link", b'2', "/home/kim/lib.so", "", b""),
        tarred("", b'L', "", "", long.as_bytes()),
        tarred("cut short", b'0', "", "", b""),
        tarred("", b'x', "", "", record(format!("path={long}")).as_bytes()),
        tarred("cut short", b'0', "", "", b""),
        vec![0; 1024],
    ]
    .concat();
    let parts = [
        "looked in      4 files",
        "home folders   4 places\n  app/bin\n    0x00000001  /Users/*****/dev/x.c\n  app/link\n    0x00000000  /home/*****/lib.so\n",
        "d/Users/*****/x.c\n    in its name\n",
        "username       1 place\n  app/bin\n    as its owner\n",
    ];
    expect(&file("a.tar", &tar), 1, &parts);
    expect(&file("a.tar.gz", &gzip(&tar)), 1, &parts);
    expect(
        &file("in.zip", &zip(&[plain("a.tgz", &gzip(&tar))])),
        1,
        &["looked in      5 files", "\n  a.tgz/app/bin\n"],
    );
    expect(&file("cut.tar", &tar[..1600]), 2, &["part of the tar is damaged", "\n  app/bin\n"]);
}

#[test]
fn opens_a_gz() {
    let (one, two) = (gzip(PATH), gzip(b"/home/kim/b.c\0"));
    let parts =
        ["looked in      1 file\n", "home folders   1 place\n  (unpacked)\n    0x00000001  /Users/*****/dev/x.c"];
    expect(&file("one.gz", &one), 1, &parts);
    expect(&file("two.gz", &[&one[..], &two].concat()), 1, &["looked in      1 file\n", "home folders   2 places"]);
    expect(&file("cut.gz", &one[..one.len() - 3]), 2, &["cut.gz: damaged"]);
    let mut wrong = one.clone();
    *wrong.last_mut().unwrap() ^= 1;
    expect(&file("wrong.gz", &wrong), 2, &["wrong.gz: damaged"]);
}

#[test]
fn says_when_it_cant_look_inside() {
    for (name, start) in [("a.xz", &b"\xfd7zXZ\0"[..]), ("a.zst", b"\x28\xb5\x2f\xfd"), ("a.bz2", b"BZh91AY&SY")] {
        expect(&file(name, start), 2, &["packed in a way blabs can't open", "not everything was checked"]);
    }
    expect(&file("words", b"BZh is how bzip2 starts"), 0, &["nothing found"]);
}

#[test]
fn files_that_share_bytes_are_only_unpacked_once() {
    let mut zip = zip(&[plain("a", PATH), plain("b", PATH)]);
    // Point the second one at the first.
    let second = zip.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
    zip[second + 42..second + 46].fill(0);
    expect(&file("shared.zip", &zip), 2, &["files in the zip overlap", "looked in      1 file\n"]);
}

#[test]
fn survives_a_damaged_zip_or_tar() {
    let (data, packed) = deflated();
    let packed = File { name: "log", method: 8, flags: 0, packed: &packed, data: &data };
    let good = zip(&[packed, plain("app", PATH)]);
    let tar = [tarred("app", b'0', "", "", PATH), tarred("b", b'x', "", "", b"8 path=b\n")].concat();
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("damaged");
    fs::create_dir_all(&folder).unwrap();
    for (name, good) in [("zip", good), ("gz", gzip(&tar)), ("tar", tar)] {
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0xff;
            fs::write(folder.join(format!("{i}.{name}")), bad).unwrap();
        }
    }
    let (code, out) = blabs(&folder);
    assert!(code == 2 && out.contains("this folder knows who you are"), "{code} {out}");
}

#[test]
fn looks_through_a_folder() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("My.app");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("Contents/MacOS")).unwrap();
    fs::create_dir_all(folder.join("sam")).unwrap();
    expect(&folder, 1, &["looked in      0 files", "username       1 place\n  *****/\n    in its name"]);
    fs::remove_dir(folder.join("sam")).unwrap();
    fs::write(folder.join("Contents/Info"), "hi").unwrap();
    expect(&folder, 0, &["looked in      1 file\n", "nothing found"]);
    fs::write(folder.join("Contents/MacOS/app"), PATH).unwrap();
    fs::write(folder.join("Contents/lib.jar"), zip(&[plain("x/y", PATH)])).unwrap();
    let parts = [
        "looked in      4 files",
        "home folders   2 places\n  Contents/MacOS/app\n    0x00000001",
        "\n  Contents/lib.jar/x/y\n    0x00000001",
        "this folder knows who you are",
    ];
    expect(&folder, 1, &parts);
}

#[cfg(unix)]
#[test]
fn reads_links_but_doesnt_follow_them() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("links");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    std::os::unix::fs::symlink("..", folder.join("loop")).unwrap();
    std::os::unix::fs::symlink("/Users/sam/dev/lib.so", folder.join("lib.so")).unwrap();
    expect(&folder, 1, &["looked in      2 files", "home folders   1 place\n  lib.so\n"]);
}

#[test]
fn a_reader_that_stops_early_is_fine() {
    use std::{io::Read, process::Stdio};
    let path = file("long", &b"/Users/sam/dev/a/long/path/to/some/file.c\0".repeat(20_000));
    let mut command = Command::new(env!("CARGO_BIN_EXE_blabs"));
    let command = command.args(["--user", "sam", "--list"]).arg(path).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    child.stdout.take().unwrap().read_exact(&mut [0; 10]).unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!((out.status.code(), String::from_utf8_lossy(&out.stderr).as_ref()), (Some(1), ""));
}

/// Text, and what Python's zlib makes of it: `c = zlib.compressobj(9, 8, -15); c.compress(text) + c.flush()`.
fn deflated() -> (Vec<u8>, Vec<u8>) {
    let text: String = (0..40).map(|i| format!("{i}: /Users/sam/dev/moth/file{}.c\n", i * 7919 % 1000)).collect();
    let packed = "7dd3414a45310c85e1b9ab7005b649da26711f6f01a257147c085e71fdf6dc79ce383f043e92fefcd86ee7f173b6f3e5dede\
    8ebf76fffefd68ef9f5f477f7a7d907a9c923bd03a088b1d581df8f41d8c3a58be7630eb60e6dcc122818c1d781d0cb31d44\
    1dd8d41d641da80ba07a5d485e94c4523a2c85602a2c8560e600a610cd58d014c2e9014e219edee129047429408588ce0151\
    21a463815409a9054895906a5ee7c94805a64a4cc560aac474825409693a489590468254096908489590ba815409e99a2035\
    423a1da446484780d408e9e8d7cb135253901a21d5015323a6b2606acc14a44648016a043415a0966c0540ff01";
    let packed = (0..packed.len()).step_by(2).map(|i| u8::from_str_radix(&packed[i..i + 2], 16).unwrap()).collect();
    (text.into_bytes(), packed)
}
