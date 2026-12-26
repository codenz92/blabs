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
        assert_eq!(hits[0].masked, "C:\\Users\\*****\\x.c");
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
    assert_eq!(hits[0].masked, "/Users/*****/*****tool/kim.c");
}

#[test]
fn cutting_a_key_short_doesnt_show_the_rest() {
    let text = format!("{}  sam", fake("ghp_", 60));
    let hits = scan(text.as_bytes(), &sam());
    assert_eq!(hits[1].kind, Kind::Username);
    assert_eq!(hits[1].masked, "*****  *****");
}

#[test]
fn common_words_are_not_searched_for() {
    let me = Me::new(Some("admin".into()), vec!["Admin".into()], vec!["localhost".into()], vec![]);
    assert!(me.searchable_username().is_none() && me.names.is_empty() && me.computers.is_empty());
    assert!(scan(b"admin on localhost", &me).is_empty());
    assert!(scan(b"/home/admin/x", &me)[0].yours);
}

#[test]
fn says_why_something_is_skipped() {
    let why = |me: Me, kind| me.skipped.iter().find(|(k, _)| *k == kind).map(|(_, why)| *why);
    let list = |s: &str| vec![s.to_string()];
    let private = "1+sam@users.noreply.github.com";
    let me = || Me::new(Some("sam".into()), list("Sam"), list("Mac.local"), list(private));
    assert_eq!(why(me(), Kind::Name), Some("it's the same as your username"));
    assert_eq!(why(me(), Kind::Computer), Some(TOO_COMMON));
    assert_eq!(why(me(), Kind::Email), Some("yours is already private"));
    assert_eq!(why(me(), Kind::Username), None);
    assert!(Me::new(None, vec![], vec![], vec![]).skipped.is_empty());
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

#[test]
fn unpacks_every_kind_of_block() {
    let (text, packed) = deflated();
    assert_eq!(inflate::inflate(&packed, text.len()), Ok((text, packed.len())));
    // Not compressed, and compressed with the built-in codes.
    assert_eq!(inflate::inflate(b"\x01\x03\0\xfc\xffsam and more", 3), Ok((b"sam".to_vec(), 8)));
    assert_eq!(inflate::inflate(b"\x4b\x4c\x84\x01\0 and more", 10), Ok((vec![b'a'; 10], 5)));
}

#[test]
fn unpacking_survives_anything() {
    let (text, packed) = deflated();
    assert_eq!(inflate::inflate(&packed, text.len() - 1), Err(inflate::TOO_BIG));
    for len in 0..packed.len() {
        assert_eq!(inflate::inflate(&packed[..len], text.len()), Err("damaged"), "cut to {len}");
    }
    for bit in 0..packed.len() * 8 {
        let mut broken = packed.clone();
        broken[bit / 8] ^= 1 << (bit % 8);
        assert!(!inflate::inflate(&broken, 5000).is_ok_and(|(out, _)| out.len() > 5000));
    }
}

#[test]
fn hides_private_things_in_file_names() {
    let hide = |name| look::hide(name, &sam());
    assert_eq!(hide("Users/sam/dev/x.c"), "Users/*****/dev/x.c");
    assert_eq!(hide("home/kim/Sam Doe.txt"), "home/*****/*****.txt");
    assert_eq!(hide("mail/kim@corp.test"), "mail/*****@corp.test");
    assert_eq!(hide("Contents/MacOS/app"), "Contents/MacOS/app");
}

#[test]
fn finds_text_wherever_it_starts() {
    for at in 0..200 {
        let data = [vec![b'.'; at], b"/uSERS/sam/x".to_vec(), vec![b'.'; 200 - at]].concat();
        assert_eq!(find(&data, "/Users/").map(|r| r.start).collect::<Vec<_>>(), [at]);
        assert_eq!(find(&data[..at + 7], "/Users/").count(), 1);
        assert_eq!(find(&data[..at + 6], "/Users/").count(), 0);
        assert_eq!(find(&data, "U").count(), 1);
    }
}
