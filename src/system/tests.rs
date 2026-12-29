use super::*;

fn text(value: &str) -> Val {
    Val::Str(value.into())
}

fn invoke(name: &str, args: &[&str]) -> Result<Val, String> {
    let mut stack = vec![Val::Null];
    stack.extend(args.iter().map(|s| text(s)));
    // The compiler adds the empty body.
    if name == "hostSend" {
        stack.push(text(""));
    }
    let result = call(name, &mut stack);
    assert_eq!(stack, [Val::Null]);
    result
}

fn flags(args: &[&str]) -> Result<(), String> {
    configure(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
}

#[test]
fn only_serve_command_grants_loopback_by_default() {
    configure_serve(&[]).unwrap();
    HOST.with_borrow(|host| {
        assert_eq!(host.listen, Some("127.0.0.1:8000".parse().unwrap()));
        assert!(host.serve && host.announce_http && !host.public);
        assert!(host.listener.is_none() && host.workers.is_none());
        assert!(host.read.is_none() && host.write.is_none());
        assert!(host.connect.is_none() && host.exec.is_empty() && host.provider.is_none());
    });
    configure_serve(&["--listen-public".into(), "192.0.2.7:8000".into()]).unwrap();
    HOST.with_borrow(|host| {
        assert!(host.public && host.announce_http);
        assert_eq!(host.listen, Some("192.0.2.7:8000".parse().unwrap()));
    });
    assert_eq!(
        configure_serve(&["--port".into(), "+1".into()]),
        Err(DENIED.into())
    );
    HOST.with_borrow(|host| assert!(host.listen.is_none()));
    assert_eq!(flags(&["--serve", "--port", "8000"]), Err(DENIED.into()));
}

#[test]
fn public_listener_accepts_a_name_for_a_local_address() {
    flags(&["--listen-public", "localhost:8000"]).unwrap();
    HOST.with_borrow(|host| {
        assert!(host.public);
        assert_eq!(host.listen, Some("127.0.0.1:8000".parse().unwrap()));
    });
}

#[test]
fn public_listener_accepts_every_interface_when_asked() {
    flags(&["--listen-public", "0.0.0.0:8000"]).unwrap();
    HOST.with_borrow(|host| {
        assert!(host.public);
        assert_eq!(host.listen, Some("0.0.0.0:8000".parse().unwrap()));
    });
}

#[test]
fn a_listener_takes_an_ipv6_address() {
    for (flag, value, public) in [
        ("--listen", "[::1]:8000", false),
        ("--listen-public", "[2001:db8::7]:8000", true),
        ("--listen-public", "[::]:8000", true),
    ] {
        flags(&[flag, value]).unwrap();
        HOST.with_borrow(|host| {
            assert_eq!(host.public, public);
            assert_eq!(host.listen, Some(value.parse().unwrap()));
        });
    }
}

#[test]
fn failed_configuration_revokes_all_grants() {
    for invalid in [
        &["--read"][..],
        &["--write", ""],
        &["--read", "--write"],
        &["--other", "."],
        &["--read", ".", "--read", "."],
        &["--write", ".", "--write", "."],
        &["--listen", "127.0.0.1:0", "--listen", "127.0.0.1:1"],
        &["--listen", "localhost:0"],
        &["--listen", "[::]:80"],
        &["--listen", "[::2]:80"],
        &["--listen", "::1:80"],
        &["--listen", "[::ffff:127.0.0.1]:80"],
        &["--listen-public", "[ff02::1]:80"],
        &["--listen-public", "[::ffff:192.0.2.7]:80"],
        &["--listen-public", "[fe80::1%1]:80"],
        &["--listen", "0.0.0.0:0"],
        &["--listen", "127.0.0.2:1"],
        &["--listen", "127.0.0.1:65536"],
        &["--serve", "--listen", "127.0.0.1:0", "--serve"],
        &["--workers", "2", "--listen", "127.0.0.1:0"],
        &["--serve", "--listen", "127.0.0.1:0", "--workers", "0"],
        &["--serve", "--listen", "127.0.0.1:0", "--workers", "33"],
        &["--serve", "--listen", "127.0.0.1:0", "--workers", "+4"],
        &["--serve", "--listen", "127.0.0.1:0", "--workers", "01"],
        &[
            "--serve",
            "--listen",
            "127.0.0.1:0",
            "--workers",
            "1",
            "--workers",
            "2",
        ],
        &["--listen-public", "224.0.0.1:80"],
        &["--listen-public", "0:80"],
        &["--listen-public", "no-such-host.invalid:80"],
        &["--listen-public", "localhost"],
        &["--listen-public", "255.255.255.255:80"],
        &["--listen-public", "127.0.0.1:0", "--listen", "127.0.0.1:0"],
    ] {
        flags(&["--read", ".", "--write", ".", "--listen", "127.0.0.1:0"]).unwrap();
        assert_eq!(flags(invalid), Err(DENIED.into()), "{invalid:?}");
        HOST.with_borrow(|h| assert!(h.read.is_none() && h.write.is_none() && h.listen.is_none()));
    }
    assert_eq!(invoke("hostRead", &["Cargo.toml"]), Err(DENIED.into()));
    assert_eq!(invoke("hostReceive", &["\n"]), Err(DENIED.into()));
    assert_eq!(invoke("hostSend", &["x"]), Err(DENIED.into()));
    assert_eq!(
        call("hostRead", &mut vec![Val::Null]),
        Err("KS_TYPE".into())
    );
    assert_eq!(call("hostWrite", &mut vec![]), Err("KS_STACK".into()));
}

#[test]
fn a_failed_start_stops_the_others_and_is_not_retried() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let calls = AtomicUsize::new(0);
    flags(&["--serve", "--listen", "127.0.0.1:0", "--workers", "3"]).unwrap();
    let execute = || {
        calls.fetch_add(1, Ordering::Relaxed);
        assert!(parallel() && !deadline_active());
        HOST.with_borrow(|host| {
            assert!(host.serve && host.stream.is_none());
            assert!(host.listener.as_ref().unwrap().get().is_none());
            assert!(host.read.is_none() && host.write.is_none());
            assert!(host.exec.is_empty() && host.connect.is_none());
        });
        Err::<(), _>("KS_ASSERT")
    };
    assert_eq!(run(execute, || execute, |code| code), Err("KS_ASSERT"));
    // The first worker, then the caller that reports it.
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    configure(&[]).unwrap();
}

#[test]
fn parallel_services_cannot_duplicate_effects_before_receive() {
    let dir = Temp::new();
    let root = dir.0.to_str().unwrap();
    for workers in ["2", "32"] {
        flags(&[
            "--listen",
            "127.0.0.1:0",
            "--serve",
            "--workers",
            workers,
            "--write",
            root,
            "--read",
            root,
        ])
        .unwrap();
        assert!(parallel());
        assert_eq!(invoke("hostWrite", &["first", "x"]), Err(DENIED.into()));
        assert_eq!(invoke("hostRead", &["first"]), Err(DENIED.into()));
        assert!(!dir.0.join("first").exists());
    }
    flags(&[
        "--serve",
        "--workers",
        "1",
        "--listen",
        "127.0.0.1:0",
        "--write",
        root,
    ])
    .unwrap();
    assert!(!parallel());
    assert_eq!(invoke("hostWrite", &["first", "x"]), Ok(Val::Bool(true)));
}

#[test]
fn public_listener_requires_a_separate_exact_grant() {
    let address = "192.0.2.7:8080";
    assert_eq!(flags(&["--listen", address]), Err(DENIED.into()));
    flags(&["--serve", "--listen-public", address]).unwrap();
    HOST.with_borrow(|host| {
        assert!(host.serve && host.listener.is_none());
        assert_eq!(host.listen, Some(address.parse().unwrap()));
    });
    assert_eq!(invoke("hostRead", &["Cargo.toml"]), Err(DENIED.into()));
    assert_eq!(invoke("hostWrite", &["new", "x"]), Err(DENIED.into()));
    configure(&[]).unwrap();
}

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ksystem-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("sub")).unwrap();
        let value = root.to_str().unwrap();
        flags(&["--read", value, "--write", value]).unwrap();
        Self(root)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        configure(&[]).unwrap();
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn create_once_and_read_utf8() {
    let dir = Temp::new();
    let full = "é".repeat(MAX_BYTES / 2);
    assert_eq!(
        invoke("hostWrite", &["sub/file", &full]),
        Ok(Val::Bool(true))
    );
    assert_eq!(
        invoke("hostWrite", &["sub/file", ""]),
        Err("KS_EXISTS".into())
    );
    assert_eq!(invoke("hostRead", &["sub/file"]), Ok(text(&full)));
    fs::write(dir.0.join("invalid"), [255]).unwrap();
    assert_eq!(invoke("hostRead", &["invalid"]), Err("KS_UTF8".into()));
    assert_eq!(invoke("hostRead", &["sub"]), Err(DENIED.into()));
    std::thread::spawn(|| {
        assert_eq!(invoke("hostRead", &["sub/file"]), Err(DENIED.into()));
    })
    .join()
    .unwrap();
    flags(&["--read", dir.0.to_str().unwrap()]).unwrap();
    assert_eq!(invoke("hostWrite", &["denied", "x"]), Err(DENIED.into()));
    assert!(!dir.0.join("denied").exists());
    flags(&["--write", dir.0.to_str().unwrap()]).unwrap();
    assert_eq!(invoke("hostRead", &["sub/file"]), Err(DENIED.into()));
}

#[test]
fn reject_escapes_and_device_paths() {
    let _dir = Temp::new();
    for name in [
        "",
        ".",
        "..",
        "sub/../out",
        "sub/./out",
        "sub//out",
        "sub/",
        "/root",
        r"..\outside",
        r"\\server\file",
        "C:/out",
        "file:stream",
        "file\0x",
        ".. /out",
        "nul.txt",
        "COM1",
        "LPT³.xyz",
        "conout$",
        "AUX .txt",
    ] {
        assert_eq!(invoke("hostRead", &[name]), Err(DENIED.into()), "{name:?}");
        assert_eq!(
            invoke("hostWrite", &[name, "x"]),
            Err(DENIED.into()),
            "{name:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn refuse_symlinks_and_special_files() {
    use std::os::unix::fs::symlink;
    let dir = Temp::new();
    let sub = dir.0.join("sub");
    let grant = sub.to_str().unwrap();
    fs::write(dir.0.join("outside"), "x").unwrap();
    symlink("..", sub.join("alias")).unwrap();
    symlink("../outside", sub.join("link")).unwrap();
    symlink("../new", sub.join("dangling")).unwrap();
    flags(&["--read", grant, "--write", grant]).unwrap();
    for file in ["alias/outside", "link", "dangling"] {
        assert_eq!(invoke("hostRead", &[file]), Err(DENIED.into()));
        assert!(invoke("hostWrite", &[file, "x"]).is_err());
    }
    assert_eq!(invoke("hostWrite", &["alias/new", "x"]), Err(DENIED.into()));
    assert!(!dir.0.join("new").exists());
    assert_eq!(fs::read(dir.0.join("outside")).unwrap(), b"x");
    // A trailing separator or dot must not make the check follow the link.
    for name in ["alias", "alias/", "alias/.", "alias/sub", "alias/sub/"] {
        for flag in ["--read", "--write"] {
            assert_eq!(
                flags(&[flag, sub.join(name).to_str().unwrap()]),
                Err(DENIED.into()),
                "{flag} {name}"
            );
        }
    }
    flags(&["--read", "/dev"]).unwrap();
    assert_eq!(invoke("hostRead", &["null"]), Err(DENIED.into()));
}

#[test]
fn a_delimiter_is_found_where_it_first_begins() {
    for (bytes, delimiter, at) in [
        ("", "\n", None),
        ("a\nb\n", "\n", Some(1)),
        ("\r\n\r\n", "\r\n\r\n", Some(0)),
        ("a\r\r\n\r\r\n\r\nb", "\r\n\r\n", Some(5)),
        ("a\r\n\r", "\r\n\r\n", None),
        ("aaab", "aab", Some(1)),
        ("é|", "|", Some(2)),
    ] {
        let found = find(bytes.as_bytes(), delimiter.as_bytes());
        assert_eq!(found, at, "{bytes:?}");
    }
}

#[test]
fn frame_includes_split_delimiter_and_respects_byte_limit() {
    let deadline = Instant::now() + TIMEOUT;
    let read = |bytes: &[u8]| read_text(bytes, Some(b"\r\n"), deadline).map(|(text, _)| text);
    let split = format!("{}\r\n", "a".repeat(8191));
    assert_eq!(
        read_text(format!("{split}tail").as_bytes(), Some(b"\r\n"), deadline),
        Ok((text(&split), b"tail".to_vec()))
    );
    let full = format!("{}\r\n", "a".repeat(FRAME - 2));
    assert_eq!(read(full.as_bytes()), Ok(text(&full)));
    assert_eq!(read(format!("a{full}").as_bytes()), Err(LIMIT));
    assert_eq!(read(b"unterminated"), Err("KS_STREAM"));
    assert_eq!(read(b"\xff\r\n"), Err("KS_UTF8"));
    assert_eq!(read(b"ok\r\n\xff"), Ok(text("ok\r\n")));
    assert_eq!(send(io::sink(), b"x", Instant::now()), Err("KS_TIMEOUT"));
}

fn listen() -> std::net::SocketAddr {
    flags(&["--listen", "127.0.0.1:0"]).unwrap();
    HOST.with_borrow_mut(|h| h.listener().unwrap().local_addr().unwrap())
}

#[test]
fn one_reply_per_connection_and_one_listener() {
    let addr = listen();
    assert_eq!(addr.ip(), Ipv4Addr::LOCALHOST);
    assert_ne!(addr.port(), 0);
    assert_eq!(invoke("hostReceive", &[""]), Err("KS_STREAM".into()));
    assert_eq!(
        invoke("hostReceive", &[&"x".repeat(FRAME + 1)]),
        Err(LIMIT.into())
    );
    assert_eq!(invoke("hostSend", &["x"]), Err("KS_STREAM".into()));
    for request in ["one\n", "two\n"] {
        let mut client = TcpStream::connect(addr).unwrap();
        client.set_read_timeout(Some(TIMEOUT)).unwrap();
        client.write_all(request.as_bytes()).unwrap();
        assert_eq!(invoke("hostReceive", &["\n"]), Ok(text(request)));
        assert_eq!(invoke("hostReceive", &["\n"]), Err("KS_STREAM".into()));
        assert_eq!(invoke("hostSend", &["é"]), Ok(Val::Bool(true)));
        assert_eq!(invoke("hostSend", &["x"]), Err("KS_STREAM".into()));
        let mut received = String::new();
        client.read_to_string(&mut received).unwrap();
        assert_eq!(received, "é");
    }
    let mut client = TcpStream::connect(addr).unwrap();
    client.write_all(b"x").unwrap();
    assert_eq!(invoke("hostReceive", &["x"]), Ok(text("x")));
    assert_eq!(
        invoke("hostSend", &[&"x".repeat(MAX_BYTES + 1)]),
        Err(LIMIT.into())
    );
    assert_eq!(invoke("hostSend", &["x"]), Err("KS_STREAM".into()));
}

/// A service with one request to answer.
fn asked() -> TcpStream {
    flags(&["--serve", "--listen", "127.0.0.1:0"]).unwrap();
    let addr = HOST.with_borrow_mut(|h| h.listener().unwrap().local_addr().unwrap());
    let mut client = TcpStream::connect(addr).unwrap();
    client.set_read_timeout(Some(TIMEOUT)).unwrap();
    client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    invoke("hostReceive", &["\r\n\r\n"]).unwrap();
    client
}

#[test]
fn a_reply_after_the_deadline_is_not_begun() {
    let mut client = asked();
    HOST.with_borrow_mut(|h| h.deadline = Some(Instant::now()));
    assert_eq!(invoke("hostSend", &["late"]), Err("KS_TIMEOUT".into()));
    // Its worker still has the connection, to say so.
    let connection = HOST.with_borrow_mut(|h| h.stream.take()).unwrap();
    failed(&connection.socket, false, "", "");
    let mut reply = Vec::new();
    client.read_to_end(&mut reply).unwrap();
    assert!(reply.starts_with(b"HTTP/1.1 500"));
}

// Windows takes one send of any size, however full its buffers are.
#[cfg(not(windows))]
#[test]
fn a_reply_without_room_leaves_its_worker_soon() {
    // The client takes it after a moment, or never.
    for reads in [true, false] {
        let mut client = asked();
        // The system takes no more for this client.
        let filled = HOST.with_borrow(|h| {
            h.sockets.keep(0);
            let stream = &h.stream.as_ref().unwrap().socket;
            stream.set_nonblocking(true).unwrap();
            let mut filled = 0;
            for _ in 0..20 {
                filled += push(stream, &vec![b'x'; 8 << 20]).unwrap();
                std::thread::sleep(Duration::from_millis(5));
            }
            filled
        });
        let started = Instant::now();
        let reader = std::thread::spawn(move || {
            if !reads {
                std::thread::sleep(ROOM + Duration::from_secs(1));
            }
            std::thread::sleep(Duration::from_millis(200));
            let mut reply = Vec::new();
            let _ = client.read_to_end(&mut reply);
            reply.len()
        });
        let sent = invoke("hostSend", &[&"x".repeat(MAX_BYTES)]);
        let took = started.elapsed();
        assert_eq!(sent.is_ok(), reads);
        // The run had time left.
        assert!(reads || sent.is_err_and(|code| code == LIMIT));
        assert!(
            took < if reads {
                ROOM
            } else {
                ROOM + Duration::from_secs(1)
            }
        );
        assert_eq!(reader.join().unwrap() == filled + MAX_BYTES, reads);
    }
}

#[test]
fn finishing_a_reply_does_not_wait_for_the_peer_to_close() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    // Some clients send more than one read takes.
    for extra in [0, 5, 64, 65, 20_000] {
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client.set_read_timeout(Some(TIMEOUT)).unwrap();
        let (mut server, _) = listener.accept().unwrap();
        server.set_read_timeout(Some(TIMEOUT)).unwrap();
        client.write_all(&vec![b'x'; extra]).unwrap();
        while extra > 0 && server.peek(&mut vec![0; extra]).unwrap() < extra {}
        server.write_all(b"ok").unwrap();
        end(&server).unwrap();
        // Nothing is left that would turn the close into a reset.
        assert!(!matches!(server.peek(&mut [0]), Ok(1..)));
        let mut reply = Vec::new();
        client.read_to_end(&mut reply).unwrap();
        assert_eq!(reply, b"ok");
    }
}

#[test]
fn a_client_that_left_is_no_failed_request() {
    // A served site, where the host owns the sockets.
    flags(&["--serve", "--listen", "127.0.0.1:0"]).unwrap();
    let addr = HOST.with_borrow_mut(|h| h.listener().unwrap().local_addr().unwrap());
    let mut client = TcpStream::connect(addr).unwrap();
    client
        .write_all(b"GET / HTTP/1.1\r\nHost: a\r\n\r\n")
        .unwrap();
    assert!(invoke("hostReceive", &["\r\n\r\n"]).is_ok());
    drop(client);
    std::thread::sleep(Duration::from_millis(100));
    // Larger than one write, so the reset is back before the whole answer is out.
    let answer = "x".repeat(MAX_BYTES);
    assert_eq!(invoke("hostSend", &[&answer]), Ok(Val::Bool(true)));

    // The first write still goes out and brings the reset back, so only the
    // close after it fails. Windows may close such a socket without an error.
    #[cfg(unix)]
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        drop(client);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(push(&server, b"answer"), Ok(6));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(end(&server), Err(LEFT));
        assert_eq!(push(&server, b"more"), Err(LEFT));
    }
}

#[test]
fn replies_flush_even_with_unread_input_and_preserve_frame_boundaries() {
    let addr = listen();
    for size in [128, FRAME, FRAME + 1] {
        let mut client = TcpStream::connect(addr).unwrap();
        client.set_read_timeout(Some(TIMEOUT)).unwrap();
        client.write_all(b"head\n").unwrap();
        assert_eq!(invoke("hostReceive", &["\n"]), Ok(text("head\n")));
        // The server deliberately ignores trailing data after its frame.
        client.write_all(b"ignored").unwrap();
        let reply = "x".repeat(size);
        // A reply may exceed the peer's socket buffer.
        let reader = std::thread::spawn(move || {
            let mut data = vec![0; size];
            client.read_exact(&mut data).unwrap();
            data
        });
        assert_eq!(invoke("hostSend", &[&reply]), Ok(Val::Bool(true)));
        assert_eq!(reader.join().unwrap(), reply.as_bytes());
        assert_eq!(invoke("hostSend", &["again"]), Err("KS_STREAM".into()));
    }
}

#[test]
fn rejected_frames_do_not_leave_a_reply_socket() {
    let addr = listen();
    for (request, code) in [
        (vec![b'x'; FRAME], LIMIT),
        (vec![0xff, b'\n'], "KS_UTF8"),
        (b"incomplete".to_vec(), "KS_STREAM"),
    ] {
        let mut client = TcpStream::connect(addr).unwrap();
        client.set_write_timeout(Some(TIMEOUT)).unwrap();
        let writer = std::thread::spawn(move || client.write_all(&request));
        assert_eq!(invoke("hostReceive", &["\n"]), Err(code.into()));
        writer.join().unwrap().unwrap();
        assert_eq!(invoke("hostSend", &["x"]), Err("KS_STREAM".into()));
    }
}

#[test]
fn delayed_body_keeps_the_original_deadline() {
    let addr = listen();
    let mut client = TcpStream::connect(addr).unwrap();
    client.write_all(b"head\nA").unwrap();
    assert_eq!(invoke("hostReceive", &["\n"]), Ok(text("head\n")));
    let deadline = Instant::now() + Duration::from_millis(40);
    let result = HOST.with_borrow_mut(|host| host.receive_bytes(2, deadline));
    assert_eq!(result, Err("KS_TIMEOUT"));
    assert!(Instant::now() >= deadline);
    assert_eq!(invoke("hostReceive", &["\n"]), Err("KS_STREAM".into()));
    configure(&[]).unwrap();
}

#[test]
fn deadline_bounds_accept_and_incomplete_frames() {
    let addr = listen();
    let timeout =
        || HOST.with_borrow_mut(|h| h.receive("\n", Instant::now() + Duration::from_millis(20)));
    assert_eq!(timeout(), Err("KS_TIMEOUT"));
    let mut client = TcpStream::connect(addr).unwrap();
    client.write_all(b"partial").unwrap();
    assert_eq!(timeout(), Err("KS_TIMEOUT"));
    assert_eq!(invoke("hostSend", &["x"]), Err("KS_STREAM".into()));
    configure(&[]).unwrap();
    HOST.with_borrow(|h| assert!(h.listener.is_none() && h.stream.is_none()));
}

#[cfg(feature = "ide")]
#[test]
fn planning_deadline_respects_and_restores_the_callers_budget() {
    assert!(!deadline_active());
    with_plan_deadline(|| assert!(deadline_active()));
    assert!(!deadline_active());
    let expired = Instant::now();
    HOST.with_borrow_mut(|host| host.deadline = Some(expired));
    assert_eq!(with_plan_deadline(check_deadline), Err("KS_TIMEOUT"));
    HOST.with_borrow_mut(|host| assert_eq!(host.deadline.take(), Some(expired)));
}

/// A thread that helps with a request keeps its limits on what it reads.
#[cfg(feature = "parallel-exec")]
#[test]
fn a_helper_reads_as_strictly_as_the_request_it_helps() {
    let long = format!("[{}1]", "1,".repeat(20_000));
    let read = |text: &str| crate::values::Val::Str(text.into()).method("parseJson", &[]);
    let until = Instant::now() + Duration::from_secs(60);
    HOST.with_borrow_mut(|host| host.deadline = Some(until));
    let given = deadline();
    HOST.with_borrow_mut(|host| host.deadline = None);
    assert_eq!(given, (Some(until), true));
    std::thread::scope(|scope| {
        for (given, fits) in [(given, false), ((Some(until), false), true)] {
            let (long, read) = (&long, &read);
            scope.spawn(move || {
                inherit(given);
                let _allowed = crate::room::allow(1 << 30, check_deadline, answering);
                assert_eq!(read(long).is_ok(), fits);
            });
        }
    });
}

#[test]
fn an_expired_run_deadline_fails_the_next_check() {
    configure(&["--deadline".into(), "1".into()]).unwrap();
    assert!(check_run().is_ok());
    std::thread::sleep(Duration::from_millis(1100));
    assert!(check_run().is_err());
    assert!(check_deadline().is_err());
    configure(&[]).unwrap();
    assert!(check_run().is_ok());
}

#[test]
fn public_files_need_their_own_grant_and_reject_a_changed_file() {
    let dir = Temp::new();
    let file = dir.0.join("a.css");
    fs::write(&file, "one").unwrap();
    let root = dir.0.to_str().unwrap();
    flags(&["--read", root, "--listen", "127.0.0.1:0"]).unwrap();
    assert_eq!(invoke("hostFileInfo", &["a.css"]), Err(DENIED.into()));
    assert_eq!(
        invoke("hostSendFile", &["head", "a.css", ""]),
        Err(DENIED.into())
    );

    flags(&["--public", root, "--listen", "127.0.0.1:0"]).unwrap();
    let Ok(Val::Map(info)) = invoke("hostFileInfo", &["a.css"]) else {
        panic!("a plain file is described");
    };
    let Val::Str(hash) = &info["sha256"] else {
        panic!("the hash is text");
    };
    assert_eq!(invoke("hostFileInfo", &["missing.css"]), Ok(Val::Null));
    // Another disk may tell these names apart. Neither gives the file.
    assert_eq!(invoke("hostFileInfo", &["A.css"]), Ok(Val::Null));
    fs::write(&file, "three").unwrap();
    // The reply socket is left alone, so no listener is needed to see this.
    assert_eq!(
        invoke("hostSendFile", &["head", "a.css", hash]),
        Ok(Val::Bool(false))
    );
    assert_eq!(invoke("hostRead", &["a.css"]), Err(DENIED.into()));
}

#[test]
fn sending_a_file_does_not_raise_the_request_budget() {
    let dir = Temp::new();
    fs::write(dir.0.join("a.css"), "one").unwrap();
    let root = dir.0.to_str().unwrap();
    // A writable public folder is refused in either direction.
    for write in [root.to_string(), format!("{root}/sub")] {
        assert_eq!(
            flags(&["--public", root, "--write", &write]),
            Err(DENIED.into())
        );
    }
    flags(&["--public", root, "--listen", "127.0.0.1:0"]).unwrap();
    let address = HOST.with_borrow_mut(|h| h.listener().unwrap().local_addr().unwrap());
    let client = std::thread::spawn(move || {
        let mut stream = TcpStream::connect(address).unwrap();
        stream.write_all(b"head\n").unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        reply
    });
    assert_eq!(invoke("hostReceive", &["\n"]), Ok(text("head\n")));
    let budget = Instant::now() + TIMEOUT;
    HOST.with_borrow_mut(|h| h.deadline = Some(budget));
    let Ok(Val::Map(info)) = invoke("hostFileInfo", &["a.css"]) else {
        panic!("a plain file is described");
    };
    let Val::Str(hash) = &info["sha256"] else {
        panic!("the hash is text");
    };
    assert_eq!(
        invoke("hostSendFile", &["reply:", "a.css", hash]),
        Ok(Val::Bool(true))
    );
    let after = HOST.with_borrow_mut(|h| h.deadline.take().unwrap());
    assert!(after >= budget && after < budget + Duration::from_secs(2));
    assert_eq!(client.join().unwrap(), "reply:one");
}

#[test]
fn a_reply_takes_bytes_and_a_part_of_a_file_that_is_still_the_same() {
    let dir = Temp::new();
    fs::write(dir.0.join("raw"), b"\x89PNG\0\xff").unwrap();
    let root = dir.0.to_str().unwrap();
    let send = |name: &str, args: &[Val]| call(name, &mut args.to_vec());
    let head = text("reply:");
    let raw = Val::Bytes(b"\0\xff".as_slice().into());
    let part = |name: &str, from: i64, length: i64, size: i64, changed: i64| {
        let numbers = [from, length, size, changed].map(Val::Int);
        [&[text("reply:"), text(name)], &numbers[..]].concat()
    };
    // The right to answer is not the right to read, nor the reverse.
    for grant in [["--listen", "127.0.0.1:0"], ["--read", root]] {
        flags(&grant).unwrap();
        let refused = send("hostSendRange", &part("raw", 0, 1, 6, 0));
        assert_eq!(refused, Err(DENIED.into()));
    }
    flags(&["--read", root, "--listen", "127.0.0.1:0"]).unwrap();
    let Ok(Val::Map(info)) = invoke("hostStat", &["raw"]) else {
        panic!("a plain file is described");
    };
    let Val::Int(changed) = info["changed"] else {
        panic!("the time is a number");
    };
    let address = HOST.with_borrow_mut(|h| h.listener().unwrap().local_addr().unwrap());
    let asked = |name: &str, args: &[Val]| {
        let client = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.write_all(b"head\n").unwrap();
            let mut reply = Vec::new();
            stream.read_to_end(&mut reply).unwrap();
            reply
        });
        assert_eq!(invoke("hostReceive", &["\n"]), Ok(text("head\n")));
        // None of these is sent, and the connection stays for the reply.
        for (at, (size, time)) in [(5, changed), (6, changed + 1), (7, changed)]
            .into_iter()
            .enumerate()
        {
            let old = part("raw", 0, 1, size, time);
            assert_eq!(send("hostSendRange", &old), Ok(Val::Bool(false)), "{at}");
        }
        for (name, from, length) in [
            ("none", 0, 1),
            ("../raw", 0, 1),
            ("raw", 0, 7),
            ("raw", 5, 2),
            ("raw", -1, 1),
            ("raw", 0, -1),
            ("raw", i64::MAX, 1),
        ] {
            let outside = part(name, from, length, 6, changed);
            assert_eq!(send("hostSendRange", &outside), Ok(Val::Bool(false)));
        }
        assert_eq!(send(name, args), Ok(Val::Bool(true)));
        assert_eq!(send(name, args), Err("KS_STREAM".into()));
        client.join().unwrap()
    };
    assert_eq!(asked("hostSend", &[head.clone(), raw]), b"reply:\0\xff");
    let middle = part("raw", 4, 2, 6, changed);
    assert_eq!(asked("hostSendRange", &middle), b"reply:\0\xff");
    let whole = part("raw", 0, 6, 6, changed);
    assert_eq!(asked("hostSendRange", &whole), b"reply:\x89PNG\0\xff");
    // Text and bytes are all that a body can be.
    for body in [Val::Null, Val::Int(1), Val::Bool(true)] {
        assert_ne!(send("hostSend", &[head.clone(), body]), Ok(Val::Bool(true)));
    }
}

#[test]
fn a_redis_read_spends_what_is_left_of_the_request() {
    // Accepts into the backlog and never answers.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = silent.local_addr().unwrap().to_string();
    flags(&["--connect", &addr]).unwrap();
    let started = Instant::now();
    HOST.with_borrow_mut(|h| h.deadline = Some(started + Duration::from_millis(100)));
    let mut stack = vec![Val::List(crate::gc::Shared::new(vec![text("PING")]))];
    assert_eq!(call("hostRedisRead", &mut stack), Err("KS_TIMEOUT".into()));
    // Well under the limit of a call outside a request.
    assert!(started.elapsed() < TIMEOUT / 2);
    HOST.with_borrow_mut(|h| h.deadline = None);
}

#[test]
fn host_calls_refuse_hidden_values_before_anything_else() {
    // No grant is set, so only the earlier refusal can answer KS_HIDDEN.
    let hidden = Val::Str("secret".into()).hide();
    let nested = Val::List(crate::gc::Shared::new(vec![hidden.clone()]));
    for (name, args) in [
        ("hostRead", vec![hidden.clone()]),
        ("hostSend", vec![nested.clone(), text("")]),
        ("hostService", vec![nested.clone()]),
        ("hostServiceRead", vec![nested.clone()]),
        (
            "hostServiceBytes",
            vec![nested.clone(), Val::Bytes([1][..].into())],
        ),
        (
            "hostServiceSave",
            vec![nested.clone(), text("a"), Val::Duration(1)],
        ),
        ("hostRedisRead", vec![nested]),
        ("hostWrite", vec![Val::Str("a.txt".into()), hidden]),
    ] {
        let mut stack = args;
        assert_eq!(call(name, &mut stack), Err("KS_HIDDEN".into()), "{name}");
    }
}

#[test]
fn a_request_deadline_bounds_a_process_whatever_its_own_limit() {
    let request = Instant::now() + Duration::from_secs(2);
    assert_eq!(
        process_deadline(900_000, Some(request)),
        Ok((request, false))
    );
    let (deadline, own) = process_deadline(100, Some(request)).unwrap();
    assert!(own && deadline < request);
    assert!(process_deadline(30_000, None).unwrap().1);
    for refused in [i64::MIN, -1, 0, 900_001, i64::MAX] {
        assert_eq!(process_deadline(refused, None), Err("KS_VALUE_LIMIT"));
    }
}

#[test]
fn a_new_file_has_its_name_only_when_it_is_whole() {
    let dir = Temp::new();
    let root = Some(dir.0.clone());
    let until = Instant::now() + TIMEOUT;
    let names = || {
        let names = fs::read_dir(&dir.0).unwrap();
        let mut names: Vec<_> = names.map(|name| name.unwrap().file_name()).collect();
        names.sort();
        names
    };
    let made = |name: &str, contents: &'static [u8]| {
        whole(&root, name, until, false, |file| {
            assert!(!dir.0.join("new").exists());
            send(file, contents, until)
        })
    };
    assert_eq!(made("new", b"\0one"), Ok(()));
    assert_eq!(fs::read(dir.0.join("new")).unwrap(), b"\0one");
    assert!(metadata(&dir.0.join("new")).unwrap().regular());
    // Another file keeps its name, whenever it came.
    let taken = whole(&root, "new", until, false, |_| Ok(()));
    assert_eq!(taken, Err("KS_EXISTS"));
    let raced = whole(&root, "late", until, false, |file| {
        fs::write(dir.0.join("late"), b"theirs").unwrap();
        send(file, b"ours", until)
    });
    assert_eq!(raced, Err("KS_EXISTS"));
    assert_eq!(fs::read(dir.0.join("late")).unwrap(), b"theirs");
    let failed = whole(&root, "half", until, false, |file| {
        send(file, b"some", until)?;
        Err::<(), _>("KS_STREAM")
    });
    assert_eq!(failed, Err("KS_STREAM"));
    for name in ["../out", "/out", "a/../b", ".kscript-1.tmp", "CON"] {
        assert_eq!(
            whole(&root, name, until, false, |_| Ok(())),
            Err(DENIED),
            "{name}"
        );
    }
    assert_eq!(whole(&None, "new", until, false, |_| Ok(())), Err(DENIED));
    assert_eq!(names(), ["late", "new", "sub"]);
}

/// Whoever looks for it in that moment finds nothing or all of it, and is
/// never told that the program may not read it.
#[test]
fn a_file_that_gets_its_name_is_not_refused() {
    let dir = Temp::new();
    let root = Some(dir.0.clone());
    let until = Instant::now() + Duration::from_secs(60);
    let now = std::sync::atomic::AtomicUsize::new(0);
    const FILES: usize = 200;
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                loop {
                    let file = now.load(std::sync::atomic::Ordering::Relaxed);
                    if file == FILES {
                        break;
                    }
                    let found = opened(&root, &file.to_string(), until).map(drop);
                    assert!(matches!(found, Ok(()) | Err(MISSING)), "{found:?}");
                }
            });
        }
        for file in 0..FILES {
            whole(&root, &file.to_string(), until, false, |_| Ok(())).unwrap();
            now.store(file + 1, std::sync::atomic::Ordering::Relaxed);
        }
    });
}

#[test]
fn a_form_is_read_and_saved_by_the_number_of_its_part() {
    let dir = Temp::new();
    let root = dir.0.to_str().unwrap();
    let ask = |name: &str, args: &[Val]| call(name, &mut args.to_vec());
    let post = |body: &[u8]| {
        let addr = HOST.with_borrow_mut(|h| h.listener().unwrap().local_addr().unwrap());
        let mut client = TcpStream::connect(addr).unwrap();
        client.write_all(b"POST / HTTP/1.1\r\n\r\n").unwrap();
        client.write_all(body).unwrap();
        invoke("hostReceive", &["\r\n\r\n"]).unwrap();
        client
    };
    let form = b"--x7\r\na: 1\r\n\r\n\x89PNG\0\r\n--x7--\r\n";
    let size = Val::Int(form.len() as i64);
    flags(&["--serve", "--listen", "127.0.0.1:0", "--write", root]).unwrap();
    let client = post(form);
    // Nothing is here before it is received.
    assert_eq!(ask("hostBodyParts", &[text("x7")]), Ok(Val::Bool(false)));
    let first = [Val::Int(0), Val::Int(0), Val::Int(9)];
    assert_eq!(ask("hostBodyBytes", &first), Err("KS_STREAM".into()));
    assert_eq!(
        ask("hostReceiveRaw", &[size]),
        Ok(Val::Bytes(form.as_slice().into()))
    );
    assert_eq!(ask("hostBodyParts", &[text("x8")]), Ok(Val::Null));
    let Ok(Val::List(parts)) = ask("hostBodyParts", &[text("x7")]) else {
        panic!("one part");
    };
    let Val::Map(part) = &parts[0] else {
        panic!("a part is a record");
    };
    assert_eq!(part["head"], text("a: 1"));
    assert_eq!(
        (&part["size"], &part["text"]),
        (&Val::Int(5), &Val::Bool(false))
    );
    let file = Val::Bytes(b"\x89PNG\0".as_slice().into());
    assert_eq!(ask("hostBodyBytes", &first), Ok(file));
    let save = |name: &str| ask("hostBodySave", &[Val::Int(0), text(name)]);
    assert_eq!(save("a.png"), Ok(Val::Bool(true)));
    assert_eq!(save("a.png"), Ok(Val::Bool(false)));
    assert_eq!(save("../a.png"), Err(DENIED.into()));
    assert_eq!(fs::read(dir.0.join("a.png")).unwrap(), b"\x89PNG\0");
    // It goes with its request.
    HOST.with_borrow_mut(|h| {
        h.stream = None;
        h.deadline = None;
        h.finish(false)
    });
    assert_eq!(ask("hostBodyParts", &[text("x7")]), Ok(Val::Bool(false)));
    drop(client);
    // A body that ends early is no body, and without the grant none is saved.
    flags(&["--serve", "--listen", "127.0.0.1:0"]).unwrap();
    let client = post(form);
    ask("hostReceiveRaw", &[Val::Int(form.len() as i64)]).unwrap();
    ask("hostBodyParts", &[text("x7")]).unwrap();
    assert_eq!(save("b.png"), Err(DENIED.into()));
    let wait = [Val::Int(2 << 20), text("x7")];
    assert_eq!(ask("hostBodyAccept", &wait), Ok(Val::Bool(false)));
    drop(client);
}

#[test]
fn who_asks_goes_into_the_request_that_is_passed() {
    let request = || {
        Val::Map(Shared::new(crate::values::Entries::from([(
            "path".to_owned(),
            text("/"),
        )])))
    };
    let field = |value: &Val, name: &str| match value {
        Val::Map(map) => map.get(name).cloned(),
        _ => None,
    };
    let seen = |ip: &str| {
        Some(crate::proxy::Seen {
            ip: ip.parse().unwrap(),
            https: true,
            proxied: false,
            forwarded: false,
        })
    };
    // A request that a test made has none of the three.
    let none = with_peer(None, request());
    assert_eq!(field(&none, "ip"), None);
    assert_eq!(field(&none, "path"), Some(text("/")));
    assert_eq!(with_peer(None, Val::Null), Val::Null);
    for (ip, visitor) in [
        ("203.0.113.9", "203.0.113.9"),
        ("2001:db8:1:2:3::4", "2001:db8:1:2::/64"),
    ] {
        for into in [request(), Val::Null] {
            let kept = field(&into, "path");
            let found = with_peer(seen(ip), into);
            assert_eq!(field(&found, "ip"), Some(text(ip)));
            assert_eq!(field(&found, "visitor"), Some(text(visitor)));
            assert_eq!(field(&found, "scheme"), Some(text("https")));
            assert_eq!(field(&found, "path"), kept);
        }
    }
    // A copy that something else holds does not change.
    let held = request();
    let found = with_peer(seen("203.0.113.9"), held.clone());
    assert_eq!(field(&held, "ip"), None);
    assert_eq!(field(&found, "ip"), Some(text("203.0.113.9")));
}

#[test]
fn a_host_call_while_a_check_runs_is_refused() {
    // No program can ask for this: the compiler refuses it first. Each test
    // has its own thread, so the note goes with it.
    crate::refinement::left(1);
    assert_eq!(
        super::call("hostClock", &mut Vec::new()),
        Err("KS_CHECK".into())
    );
}

#[test]
fn a_folder_of_a_network_share_loses_its_long_prefix() {
    for (long, short) in [
        (r"\\?\C:\app", r"C:\app"),
        (r"\\?\UNC\server\share\app", r"\\server\share\app"),
        ("/srv/app", "/srv/app"),
    ] {
        assert_eq!(without_long_prefix(long), short);
    }
}

/// Reading a whole file, writing one and replacing one take 64 MiB. A part of a
/// file and what is added to one stay at 1 MiB.
#[test]
fn a_whole_file_is_read_and_written_past_a_mebibyte() {
    let dir = Temp::new();
    let root = dir.0.to_str().unwrap();
    flags(&["--read", root, "--edit", root, "--write", root]).unwrap();
    let ask = |name: &str, args: &[Val]| call(name, &mut args.to_vec());
    let long = "x".repeat(3 << 20);
    let bytes = Val::Bytes(long.as_bytes().into());
    let null = [text("a"), Val::Int(0), Val::Null];
    assert!(ask("hostWrite", &[text("a"), text(&long)]).is_ok());
    assert_eq!(ask("hostRead", &[text("a")]), Ok(text(&long)));
    assert_eq!(ask("hostReadBytes", &null), Ok(bytes.clone()));
    assert!(ask("hostReplace", &[text("a"), bytes.clone()]).is_ok());
    let part = [text("a"), Val::Int(0), Val::Int(2 << 20)];
    assert_eq!(ask("hostReadBytes", &part), Err("KS_VALUE_LIMIT".into()));
    let or_null = [text("a"), Val::Bool(false)];
    assert_eq!(
        ask("hostReadOrNull", &or_null),
        Err("KS_VALUE_LIMIT".into())
    );
    assert_eq!(
        ask("hostAppend", &[text("a"), bytes]),
        Err("KS_VALUE_LIMIT".into())
    );
    fs::File::create(dir.0.join("huge"))
        .unwrap()
        .set_len((64 << 20) + 1)
        .unwrap();
    let huge = ask("hostRead", &[text("huge")]);
    assert_eq!(huge, Err("KS_VALUE_LIMIT".into()));
}

/// A process that was stopped in the middle looks again, however late it is.
#[test]
fn a_call_that_was_stopped_for_long_looks_again() {
    let mut looks = 0;
    let found = settled(|| {
        looks += 1;
        if looks == 2 {
            std::thread::sleep(Duration::from_millis(1200));
        }
        if looks < 3 { Err(MOVED) } else { Ok(looks) }
    });
    assert_eq!(found, Ok(3));
    assert_eq!(settled(|| Err::<(), _>(MOVED)), Err(MOVED));
}
