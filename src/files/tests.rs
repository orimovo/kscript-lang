use super::*;

#[test]
fn digest_matches_the_reference_at_every_block_boundary() {
    use sha2::{Digest, Sha256};
    let deadline = Instant::now() + STALL;
    for size in [
        0,
        1,
        55,
        56,
        63,
        64,
        65,
        CHUNK - 1,
        CHUNK,
        CHUNK + 1,
        3 * CHUNK + 7,
    ] {
        let bytes: Vec<u8> = (0..size).map(|i| (i * 31 % 251) as u8).collect();
        let want: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let got = digest(&mut bytes.as_slice(), size as u64, deadline);
        assert_eq!(got, Ok(want), "{size}");
    }
}

#[test]
fn only_plain_lowercase_names_are_served() {
    for good in ["a.css", "brand/icon-1024.png", "a/b/c_d.woff2"] {
        assert!(plain(good), "{good}");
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
        "A.css",
        "a%2e.css",
        "a\\b",
        "c:x",
        "progra~1",
        "a b",
        "a/b/c/d/e/f/g/h/i",
    ] {
        assert!(!plain(bad), "{bad}");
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
    use std::{io::Write, net::TcpListener};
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
    let Ok(Val::Map(info)) = files.info(&root, "a.txt", deadline) else {
        panic!("a plain file is described");
    };
    let Val::Str(hash) = &info["sha256"] else {
        panic!("the hash is text");
    };
    let (file, seen) = files.unchanged(&root, "a.txt", hash, deadline).unwrap();
    let mut rewrite = fs::OpenOptions::new().write(true).open(&path).unwrap();
    rewrite.write_all(b"other and longer").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (server, _) = listener.accept().unwrap();
    assert_eq!(stream(&server, b"head", file, seen), Err("KS_IO"));
    drop(server);
    let mut got = Vec::new();
    client.read_to_end(&mut got).unwrap();
    assert_eq!(got, b"head");
    fs::remove_dir_all(&root).unwrap();
}
