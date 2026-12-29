use super::*;

// Reference hashes from Python's hashlib. The image crate compiles these tests
// too and has no SHA-256 dependency.
#[test]
fn digest_matches_the_reference_at_every_block_boundary() {
    let deadline = Instant::now() + STALL;
    for (size, want) in [
        (
            0,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ),
        (
            1,
            "6e340b9cffb37a989ca544e6bb780a2c78901d3fb33738768511a30617afa01d",
        ),
        (
            55,
            "5458389fd37b67768b5f165f23d2c9022c09c6e72f11f2c2fe5758d0836e7fb2",
        ),
        (
            56,
            "abbbbc5fbfb4258624e16b44a1ab421bf5b2a4cd1658aaed6e2c790705a5c513",
        ),
        (
            63,
            "6c620e057c22f5d3ed1a3ddbbbfd5644b531af3d1ca9a276eadc4efbdb5122a5",
        ),
        (
            64,
            "37fd14d59d20906ab02c3e8b5b7ccf56cd026f9ed2777c0e4b413f22bdb4823e",
        ),
        (
            65,
            "f6cc2c6adcdc6aba12e9588dabfb605def0f1ec6def93ebaccedcaab728cae9e",
        ),
        (
            CHUNK - 1,
            "d59358646886ed452f150ade03978962b04ef0e7809a3ee9670a24f68307fbeb",
        ),
        (
            CHUNK,
            "755682d23142311edaceadbb28c139b343b1ee0507241771d1530db1441747c9",
        ),
        (
            CHUNK + 1,
            "c638ada79f237f0e4c87f2b4cabdc0cefd07da1c06e7000bc5f85352432de0e4",
        ),
        (
            3 * CHUNK + 7,
            "7e1ecbf7fa2446d2c46e7c60fae9d9714f39b58d413bf4c59a7339606f85eaa5",
        ),
    ] {
        let bytes: Vec<u8> = (0..size).map(|i| (i * 31 % 251) as u8).collect();
        let got = digest(&mut bytes.as_slice(), size as u64, deadline);
        assert_eq!(got, Ok(want.to_string()), "{size}");
    }
}

#[test]
fn a_name_is_decoded_once_and_hides_nothing() {
    for (good, name) in [
        ("a.css", "a.css"),
        ("brand/icon-1024.png", "brand/icon-1024.png"),
        ("A.css", "A.css"),
        ("progra~1", "progra~1"),
        ("May%20report%20(2).pdf", "May report (2).pdf"),
        ("%C3%A9t%c3%a9.pdf", "\u{e9}t\u{e9}.pdf"),
        ("100%25.txt", "100%.txt"),
    ] {
        assert_eq!(named(good).as_deref(), Some(name), "{good}");
    }
    for bad in [
        "",
        "/a.css",
        "a/",
        "a//b",
        ".env",
        "a/.git/x",
        "..",
        "a/../b",
        "a%2e.css",
        "%2e%2e/b",
        "a%2Fb",
        "a%5Cb",
        "a\\b",
        "%61.css",
        "a%.css",
        "a%2",
        "a%+1.css",
        "a%0A.css",
        "a%C2%85.css",
        "a%FF.css",
        "a%00.css",
        "c:x",
        "a.",
        "a%20",
        "con.css",
        "a/b/c/d/e/f/g/h/i",
    ] {
        assert_eq!(named(bad), None, "{bad}");
    }
}

#[test]
fn a_transfer_never_holds_a_worker_past_the_ceiling() {
    assert_eq!(allowance(0), STALL);
    assert!(allowance(2 * 1024 * 1024) > STALL);
    assert_eq!(allowance(MAX_FILE), CEILING);
    assert_eq!(allowance(u64::MAX), CEILING);
}

#[test]
fn a_file_rewritten_after_its_check_is_cut_short() {
    use std::io::Write;
    let root = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("ks-files-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir(&root).unwrap();
    let path = root.join("a.txt");
    fs::write(&path, "first").unwrap();
    let deadline = Instant::now() + STALL;
    let mut files = Files::default();
    let Ok(Val::Map(info)) = files.info(&root, "a.txt", deadline, |_| {}) else {
        panic!("a plain file is described");
    };
    let Val::Str(hash) = &info["sha256"] else {
        panic!("the hash is text");
    };
    let (file, seen) = files.unchanged(&root, "a.txt", hash, deadline).unwrap();
    let mut rewrite = fs::OpenOptions::new().write(true).open(&path).unwrap();
    rewrite.write_all(b"other and longer").unwrap();
    // The chunk that ends the file is not sent, so the reply is too short.
    let mut chunk = Vec::new();
    assert_eq!(Rest::new(file, seen).next(&mut chunk), Err("KS_IO"));
    fs::remove_dir_all(&root).unwrap();
}

/// A new version of a file takes its place while a visitor still gets the old.
#[test]
fn a_file_replaced_while_it_is_sent_arrives_whole() {
    let root = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("ks-files-replaced-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir(&root).unwrap();
    fs::write(root.join("a.txt"), "first").unwrap();
    let deadline = Instant::now() + STALL;
    let mut files = Files::default();
    let Ok(Val::Map(info)) = files.info(&root, "a.txt", deadline, |_| {}) else {
        panic!("a plain file is described");
    };
    let Val::Str(hash) = &info["sha256"] else {
        panic!("the hash is text");
    };
    let (file, seen) = files.unchanged(&root, "a.txt", hash, deadline).unwrap();
    fs::write(root.join("next"), "second").unwrap();
    fs::rename(root.join("next"), root.join("a.txt")).unwrap();
    let mut rest = Rest::new(file, seen);
    let mut chunk = Vec::new();
    assert_eq!(rest.next(&mut chunk), Ok(true));
    assert_eq!(chunk, b"first");
    assert!(files.unchanged(&root, "a.txt", hash, deadline).is_none());
    fs::remove_dir_all(&root).unwrap();
}

/// What a visitor may ask for has one name.
#[cfg(unix)]
#[test]
fn a_file_with_a_second_name_is_not_served() {
    let root = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("ks-files-second-{}", std::process::id()));
    fs::create_dir_all(root.join("public")).unwrap();
    fs::write(root.join("outside"), "outside").unwrap();
    fs::write(root.join("public/own"), "own").unwrap();
    fs::hard_link(root.join("outside"), root.join("public/second")).unwrap();
    let until = Instant::now() + Duration::from_secs(60);
    assert!(public(&root.join("public"), "own", until).is_some());
    assert!(public(&root.join("public"), "second", until).is_none());
    let read = Some(root.join("public"));
    assert!(chosen(&read, "own", until).is_ok_and(|file| file.is_some()));
    assert!(chosen(&read, "second", until).is_err());
    fs::remove_dir_all(root).unwrap();
}
