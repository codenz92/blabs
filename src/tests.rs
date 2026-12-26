use super::*;

fn sam() -> Me {
    let list = |s: &str| vec![s.to_string()];
    Me::new(Some("sam".into()), list("Sam Doe"), list("Sams-Laptop.local"), list("sam.doe@mail.test"))
}

fn kinds(data: &[u8]) -> Vec<Kind> {
    scan(data, &sam()).iter().map(|h| h.kind).collect()
}

/// Fake keys are put together here so the source never contains one, which would set off other scanners.
fn fake(start: &str, len: usize) -> String {
    let body: String = "A1B2C3D4E5F6G7H8J9K0".chars().cycle().take(len).collect();
    format!("{start}{body}")
}

#[test]
fn finds_each_thing_once() {
    assert_eq!(kinds(b"\0/Users/sam/dev/a.rs\0"), [Kind::Home]);
    assert_eq!(kinds(b"built by sam ok"), [Kind::Username]);
    assert_eq!(kinds(b"(c) sam doe"), [Kind::Name]);
    assert_eq!(kinds(b"on sams-laptop.local"), [Kind::Computer]);
    assert_eq!(kinds(b"mail sam.doe@mail.test"), [Kind::Email]);
    assert_eq!(kinds(b"mail kim@corp.test"), [Kind::OtherEmail]);
}

#[test]
fn username_must_be_a_whole_word() {
    assert!(kinds(b"sample flotsam same, thanks to Sam").is_empty());
}

#[test]
fn accented_letters_are_letters() {
    assert!(kinds("ēsam samē".as_bytes()).is_empty());
    let wide: Vec<u8> = "ēsam samē".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert!(kinds(&wide).is_empty());
    assert_eq!(kinds("“sam”".as_bytes()), [Kind::Username]);
    assert_eq!(kinds(b"\xffsam\xff"), [Kind::Username]);
}

#[test]
fn homes_on_every_system() {
    let hits = scan(b"\0/Users/sam/dev/a.rs\0x/home/kim/b.c\0C:\\Users\\Lee\\c.c\0", &sam());
    let found: Vec<_> = hits.iter().map(|h| (h.offset, h.yours, h.text.as_str())).collect();
    assert_eq!(
        found,
        [(1, true, "/Users/sam/dev/a.rs"), (22, false, "/home/kim/b.c"), (36, false, "C:\\Users\\Lee\\c.c")]
    );
}

#[test]
fn windows_paths_however_they_are_written() {
    for path in
        [r"C:\Users\sam\x.c", r"C:\\Users\\sam\\x.c", "C:/Users/sam/x.c", "/c/Users/sam/x.c", r"c:\users\SAM\x.c"]
    {
        let hits = scan(path.as_bytes(), &sam());
        assert_eq!((hits.len(), hits[0].kind, hits[0].yours), (1, Kind::Home, true), "{path}");
        assert!(!hits[0].masked.to_lowercase().contains("sam"), "{path}");
    }
}

#[test]
fn ignores_folders_that_are_nobodys() {
    assert!(kinds(b"/Users/Shared/x\0/Users/\0/Users//x\0/home/%s/x\0/Users/runner/x\0/Users/admin/x\0/Users/kim\0")
        .is_empty());
}

#[test]
fn finds_text_stored_two_bytes_per_letter() {
    let wide: Vec<u8> = "C:\\Users\\sam\\x.c".encode_utf16().flat_map(u16::to_le_bytes).collect();
    for pad in [0, 1] {
        let data = [vec![0; pad], wide.clone()].concat();
        let hits = scan(&data, &sam());
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].offset, hits[0].yours), (pad, true));
        assert_eq!(hits[0].masked, "C:\\Users\\█████\\x.c");
    }
}

#[test]
fn keys_and_what_only_looks_like_one() {
    for (_, start, min, _) in KEYS {
        assert_eq!(kinds(fake(start, min).as_bytes()), [Kind::Key], "{start}");
        assert!(kinds(fake(start, min - 1).as_bytes()).is_empty(), "{start}");
        assert!(kinds(format!("{start}{}", "x".repeat(min)).as_bytes()).is_empty(), "{start}");
    }
    let aws = fake("AKIA", 16);
    assert!(kinds(format!("B{aws} {aws}Q /{aws} {aws}+").as_bytes()).is_empty());
    let header = format!("-----BEGIN RSA {}-----", "PRIVATE KEY");
    assert!(kinds(header.as_bytes()).is_empty());
    assert_eq!(kinds(fake(&format!("{header}\n"), 64).as_bytes()), [Kind::Key]);
}

#[test]
fn things_that_only_look_like_emails() {
    assert!(kinds(
        b"icon@2x.png git@github.com aes128-gcm@openssh.com kim@example.com memcpy@GLIBC_2.14 a@b.c @x.com x@ v16@0:8"
    )
    .is_empty());
}

#[test]
fn hides_everything_private_in_everything_it_prints() {
    let text = format!("/Users/sam/samtool/kim.c Sam Doe on Sams-Laptop {} kim@corp.test sam", fake("ghp_", 36));
    let hits = scan(text.as_bytes(), &sam());
    assert_eq!(hits.len(), 6);
    for hit in &hits {
        let low = hit.masked.to_lowercase();
        assert!(
            !low.contains("sam") && !low.contains("doe") && !low.contains("a1b2") && !low.contains("kim@"),
            "{low}"
        );
    }
    assert_eq!(hits[0].masked, "/Users/█████/█████tool/kim.c");
}

#[test]
fn cutting_a_key_short_doesnt_show_the_rest() {
    let text = format!("{}  sam", fake("ghp_", 60));
    let hits = scan(text.as_bytes(), &sam());
    assert_eq!(hits[1].kind, Kind::Username);
    assert_eq!(hits[1].masked, "█████  █████");
}

#[test]
fn common_words_are_not_searched_for() {
    let me = Me::new(Some("admin".into()), vec!["Admin".into()], vec!["localhost".into()], vec![]);
    assert!(me.searchable_username().is_none() && me.names.is_empty() && me.computers.is_empty());
    assert!(scan(b"admin on localhost", &me).is_empty());
    assert!(scan(b"/home/admin/x", &me)[0].yours);
}

#[test]
fn survives_anything() {
    const NOISE: &[u8] = b"@./\\sam-:Uers\0\xe2\x96 -B";
    assert!(scan(b"", &sam()).is_empty() && scan(b"s", &sam()).is_empty());
    assert_eq!(kinds(b"\xff\xfe/Users/sam/\xff\xffx\0/Users/\xff/x\0/Users/"), [Kind::Home]);
    let mut x = 1u32;
    let mut noise = || {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        NOISE[(x >> 24) as usize % NOISE.len()]
    };
    for len in 0..3000 {
        scan(&(0..len % 200).map(|_| noise()).collect::<Vec<u8>>(), &sam());
    }
}
