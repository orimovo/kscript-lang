use super::*;

fn masked(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![(u8::from(fin) << 7) | opcode];
    match payload.len() {
        n @ 0..=125 => out.push(0x80 | n as u8),
        n @ 126..=65535 => {
            out.push(0x80 | 126);
            out.extend((n as u16).to_be_bytes());
        }
        n => {
            out.push(0x80 | 127);
            out.extend((n as u64).to_be_bytes());
        }
    }
    let key = [0x12, 0x34, 0x56, 0x78];
    out.extend(key);
    out.extend(payload.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
    out
}

fn request(extra: &str) -> String {
    format!(
        "GET /rooms/7 HTTP/1.1\r\nHost: a.test\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n{extra}\r\n"
    )
}

#[test]
fn the_accept_key_matches_the_protocol_example() {
    assert_eq!(
        accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );
    assert_eq!(base64(b"ab"), "YWI=");
    assert_eq!(sha1(b"abc")[..4], [0xa9, 0x99, 0x3e, 0x36]);
}

#[test]
fn a_valid_upgrade_request_is_accepted() {
    assert!(handshake(&request("")).is_some());
    let with_origin = handshake(&request("Origin: https://a.test\r\n")).unwrap();
    assert_eq!(with_origin.origin.as_deref(), Some("https://a.test"));
}

#[test]
fn each_missing_or_wrong_header_refuses_the_upgrade() {
    let good = request("");
    for (from, to) in [
        ("Upgrade: websocket\r\n", ""),
        ("Upgrade: websocket", "Upgrade: h2c"),
        ("Connection: Upgrade\r\n", ""),
        ("Connection: Upgrade", "Connection: close"),
        ("Sec-WebSocket-Version: 13", "Sec-WebSocket-Version: 8"),
        ("Sec-WebSocket-Version: 13\r\n", ""),
        ("Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n", ""),
        ("dGhlIHNhbXBsZSBub25jZQ==", "short"),
        // Spare bits in the last character make a different 16 bytes.
        ("dGhlIHNhbXBsZSBub25jZQ==", "dGhlIHNhbXBsZSBub25jZR=="),
        ("Host: a.test\r\n", ""),
        ("GET ", "POST "),
        ("HTTP/1.1", "HTTP/1.0"),
        ("/rooms/7", "rooms/7"),
    ] {
        assert!(good.contains(from), "{from}");
        assert!(handshake(&good.replacen(from, to, 1)).is_none(), "{from}");
    }
}

#[test]
fn repeated_or_smuggling_headers_refuse_the_upgrade() {
    for extra in [
        "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n",
        "Origin: a\r\nOrigin: b\r\n",
        "Host: b\r\n",
        "Upgrade: websocket\r\n",
        "Sec-WebSocket-Version: 13\r\n",
        "Sec-WebSocket-Protocol: a\r\nSec-WebSocket-Protocol: b\r\n",
        "Content-Length: 0\r\nContent-Length: 0\r\n",
        "Transfer-Encoding: chunked\r\n",
        "Content-Length: 5\r\n",
        "Bad Name: x\r\n",
        "no colon\r\n",
    ] {
        assert!(handshake(&request(extra)).is_none(), "{extra}");
    }
    // A proxy may add a second line of a list field. The fields that decide
    // the upgrade stay single.
    for extra in [
        "X-Forwarded-For: 10.0.0.1\r\nX-Forwarded-For: 10.0.0.2\r\n",
        "Cookie: a=1\r\nCookie: b=2\r\n",
    ] {
        assert!(handshake(&request(extra)).is_some(), "{extra}");
    }
    let joined = handshake(&request("Connection: keep-alive\r\n"));
    assert!(joined.is_some());
    // Bytes after the head are not part of the handshake.
    assert!(handshake(&format!("{}GET / HTTP/1.1\r\n\r\n", request(""))).is_none());
}

#[test]
fn client_frames_decode_and_unmask() {
    let bytes = masked(true, 1, b"hello");
    let Parsed::Frame {
        fin,
        opcode,
        payload,
        used,
    } = parse(&bytes, 100)
    else {
        panic!("frame");
    };
    assert!(fin);
    assert_eq!(opcode, 1);
    assert_eq!(payload, b"hello");
    assert_eq!(used, bytes.len());
    // Every prefix of a frame needs more input and none fails.
    for end in 0..bytes.len() {
        assert!(matches!(parse(&bytes[..end], 100), Parsed::Need), "{end}");
    }
}

#[test]
fn extended_lengths_decode() {
    for size in [125usize, 126, 65535, 65536] {
        let bytes = masked(true, 1, &vec![b'a'; size]);
        let Parsed::Frame { payload, .. } = parse(&bytes, 1 << 20) else {
            panic!("{size}");
        };
        assert_eq!(payload.len(), size);
    }
}

#[test]
fn the_end_of_a_message_is_seen_before_it_is_read() {
    for size in [0, 5, 125, 126, 70_000] {
        for (fin, opcode) in [(true, 1), (true, 0), (false, 1), (true, 9)] {
            let frame = masked(fin, opcode, &vec![b'a'; size]);
            let last = fin && opcode < 8;
            for at in [0, 1, 3, frame.len() - 1] {
                let (read, more) = frame.split_at(at);
                assert_eq!(ends(read, more), last);
                assert!(!ends(read, &more[..more.len() - 1]));
            }
        }
    }
    // The longest length there is.
    assert!(!ends(&[0x82, 0xff], &[0xff; 100]));
    // Other frames can come before the last one.
    let frames = [masked(false, 0, &[b'a'; 300]), masked(true, 9, b"ping")];
    let last = masked(true, 0, b"end");
    let all = [frames.concat(), last].concat();
    for at in 0..all.len() {
        let (read, more) = all.split_at(at);
        assert!(ends(read, more));
        assert!(!ends(read, &more[..more.len() - 1]));
    }
}

#[test]
fn malformed_headers_fail_with_a_close_code() {
    let fail = |bytes: &[u8]| match parse(bytes, 1 << 20) {
        Parsed::Fail(code) => code,
        _ => 0,
    };
    // Unmasked client frame.
    assert_eq!(fail(&[0x81, 0x00]), PROTOCOL);
    // Reserved bits and opcodes.
    assert_eq!(fail(&[0xc1, 0x80, 0, 0, 0, 0]), PROTOCOL);
    assert_eq!(fail(&[0x83, 0x80, 0, 0, 0, 0]), PROTOCOL);
    assert_eq!(fail(&[0x8b, 0x80, 0, 0, 0, 0]), PROTOCOL);
    // A fragmented or long control frame.
    assert_eq!(fail(&[0x09, 0x80, 0, 0, 0, 0]), PROTOCOL);
    assert_eq!(fail(&[0x89, 0xfe, 0, 126]), PROTOCOL);
    // A length that was not written in its shortest form.
    assert_eq!(fail(&[0x81, 0xfe, 0, 5]), PROTOCOL);
    assert_eq!(fail(&[0x81, 0xff, 0, 0, 0, 0, 0, 0, 0, 5]), PROTOCOL);
    // The top length bit.
    assert_eq!(fail(&[0x81, 0xff, 0x80, 0, 0, 0, 0, 0, 0, 0]), PROTOCOL);
}

#[test]
fn an_oversize_length_fails_before_the_payload_arrives() {
    let mut header = vec![0x81, 0xff];
    header.extend((1u64 << 40).to_be_bytes());
    assert!(matches!(parse(&header, 1 << 20), Parsed::Fail(TOO_BIG)));
    let mut header = vec![0x81, 0xfe];
    header.extend(1001u16.to_be_bytes());
    assert!(matches!(parse(&header, 1000), Parsed::Fail(TOO_BIG)));
    assert!(matches!(parse(&header, 1001), Parsed::Need));
}

#[test]
fn server_frames_are_unmasked_with_the_shortest_length() {
    assert_eq!(frame(1, b"hi"), [0x81, 2, b'h', b'i']);
    assert_eq!(frame(1, &[0; 126])[..4], [0x81, 126, 0, 126]);
    assert_eq!(frame(1, &vec![0; 65536])[..2], [0x81, 127]);
}

#[test]
fn close_codes_follow_the_registry() {
    for code in [
        1000, 1001, 1002, 1003, 1007, 1008, 1009, 1010, 1011, 1012, 1013, 1014, 3000, 4999,
    ] {
        assert!(valid_close_code(code), "{code}");
    }
    for code in [0, 999, 1004, 1005, 1006, 1015, 1016, 2999, 5000] {
        assert!(!valid_close_code(code), "{code}");
    }
    for code in [1000, 1008, 1009, 4000, 4999] {
        assert!(app_close_code(code).is_ok(), "{code}");
    }
    for code in [0, 999, 1001, 1002, 1003, 1006, 3999, 5000, -1] {
        assert!(app_close_code(code).is_err(), "{code}");
    }
}

#[test]
fn names_and_labels_use_a_small_alphabet() {
    assert!(tag("user:7/main"));
    for bad in ["", "a b", "a\r\nb", "é", &"x".repeat(MAX_TAG + 1)] {
        assert!(!tag(bad), "{bad}");
    }
}

// A connected pair of real sockets, the first one nonblocking as the host
// keeps it.
fn pair() -> (TcpStream, TcpStream) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (server, _) = listener.accept().unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    (server, client)
}

fn options(pairs: &[(&'static str, Val)]) -> crate::values::Entries {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

fn status(result: &Val) -> Option<i64> {
    let Val::Map(m) = result else { return None };
    match m.get("status") {
        Some(Val::Int(n)) => Some(*n),
        _ => None,
    }
}

fn handle(result: &Val) -> Option<i64> {
    let Val::Map(m) = result else { return None };
    match m.get("socket") {
        Some(Val::Int(n)) => Some(*n),
        _ => None,
    }
}

fn event_kind(value: &Val) -> String {
    let Val::Map(m) = value else { panic!() };
    match m.get("kind") {
        Some(Val::Str(s)) => s.to_string(),
        _ => panic!(),
    }
}

fn wait_event(sockets: &Sockets) -> (u64, Val) {
    for _ in 0..600 {
        if let Some(found) = sockets.event() {
            return found;
        }
        sockets.wait(Duration::from_millis(5));
    }
    panic!("no event");
}

fn read_until(client: &mut TcpStream, end: &[u8]) -> Vec<u8> {
    let mut got = Vec::new();
    let mut byte = [0u8; 1];
    while !got.ends_with(end) {
        client.read_exact(&mut byte).unwrap();
        got.push(byte[0]);
    }
    got
}

#[test]
fn refused_upgrades_take_nothing_from_the_table() {
    let sockets = Sockets::default();
    let (server, _client) = pair();
    let origins = Val::List(Shared::new(vec![Val::Str("https://ok.test".into())]));
    let cases = [
        (request("Origin: https://evil.test\r\n"), FORBIDDEN),
        (request("Origin: https://ok.test.evil\r\n"), FORBIDDEN),
        (
            request("").replace("Upgrade: websocket", "Upgrade: nope"),
            BAD_REQUEST,
        ),
    ];
    for (head, expected) in cases {
        let result = sockets
            .upgrade(
                &server,
                None,
                vec![],
                &head,
                &options(&[("origins", origins.clone())]),
            )
            .unwrap();
        assert_eq!(status(&result), Some(expected));
        assert!(handle(&result).is_none());
    }
    assert!(sockets.lock().sockets.is_empty());
    assert!(sockets.lock().names.is_empty());
}

#[test]
fn an_unlisted_origin_is_refused_without_any_list() {
    let sockets = Sockets::default();
    let (server, _client) = pair();
    let head = request("Origin: https://a.test\r\n");
    let result = sockets
        .upgrade(&server, None, vec![], &head, &options(&[]))
        .unwrap();
    assert_eq!(status(&result), Some(FORBIDDEN));
    // A client that is not a browser sends no Origin.
    let result = sockets
        .upgrade(&server, None, vec![], &request(""), &options(&[]))
        .unwrap();
    assert!(handle(&result).is_some());
}

#[test]
fn bad_options_are_errors_not_upgrades() {
    let sockets = Sockets::default();
    let (server, _client) = pair();
    for bad in [
        options(&[("maxMessage", Val::Int(0))]),
        options(&[("maxMessage", Val::Int(MAX_MESSAGE as i64 + 1))]),
        options(&[("maxMessage", Val::Str("x".into()))]),
        options(&[("name", Val::Str("a b".into()))]),
        options(&[("labels", Val::List(Shared::new(vec![Val::Int(1)])))]),
        options(&[("labels", Val::List(Shared::new(vec![Val::Str("".into())])))]),
    ] {
        assert!(
            sockets
                .upgrade(&server, None, vec![], &request(""), &bad)
                .is_err()
        );
    }
    assert!(sockets.lock().sockets.is_empty());
}

#[test]
fn a_socket_receives_sends_and_closes_over_real_tcp() {
    let sockets = Sockets::default();
    let (server, mut client) = pair();
    let opened = sockets
        .upgrade(
            &server,
            None,
            vec![],
            &request(""),
            &options(&[("maxMessage", Val::Int(60 * 1024))]),
        )
        .unwrap();
    let id = handle(&opened).unwrap();
    drop(server);
    let head = String::from_utf8(read_until(&mut client, b"\r\n\r\n")).unwrap();
    assert!(head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="));

    // 48 KiB arrives intact, however the transport splits it.
    let payload = "é0123456789".repeat(4096)[..48 * 1024].to_owned();
    let payload = payload.trim_end_matches(|c: char| !c.is_ascii()).to_owned();
    client
        .write_all(&masked(true, 1, payload.as_bytes()))
        .unwrap();
    // The upgrading request holds the socket until it releases it.
    assert!(sockets.event().is_none());
    sockets.release(id as u64);
    let (event_id, event) = wait_event(&sockets);
    assert_eq!(event_id, id as u64);
    assert_eq!(event_kind(&event), "message");
    let Val::Map(m) = &event else { panic!() };
    assert_eq!(m.get("data"), Some(&Val::Str(payload.clone().into())));
    // Events for one socket run in order: the next waits for the release.
    client.write_all(&masked(true, 1, b"second")).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert!(sockets.event().is_none());
    sockets.release(event_id);
    assert_eq!(event_kind(&wait_event(&sockets).1), "message");
    sockets.release(id as u64);

    let sent = sockets
        .act(
            "send",
            &options(&[("socket", Val::Int(id)), ("text", Val::Str("hi".into()))]),
        )
        .unwrap();
    assert_eq!(sent, Val::Bool(true));
    let mut reply = [0u8; 4];
    client.read_exact(&mut reply).unwrap();
    assert_eq!(reply, [0x81, 2, b'h', b'i']);

    let closed = sockets
        .act(
            "close",
            &options(&[("socket", Val::Int(id)), ("code", Val::Int(4001))]),
        )
        .unwrap();
    assert_eq!(closed, Val::Bool(true));
    let mut close = [0u8; 4];
    client.read_exact(&mut close).unwrap();
    assert_eq!(close, [0x88, 2, 0x0f, 0xa1]);
    client
        .write_all(&masked(true, 8, &4001u16.to_be_bytes()))
        .unwrap();
    let (_, event) = wait_event(&sockets);
    assert_eq!(event_kind(&event), "close");
    // A closed handle reaches nothing, and is not an error.
    let again = sockets
        .act(
            "send",
            &options(&[("socket", Val::Int(id)), ("text", Val::Str("x".into()))]),
        )
        .unwrap();
    assert_eq!(again, Val::Bool(false));
}

fn open(sockets: &Sockets, extra: &[(&'static str, Val)]) -> (i64, TcpStream) {
    let (server, mut client) = pair();
    let result = sockets
        .upgrade(&server, None, vec![], &request(""), &options(extra))
        .unwrap();
    let Some(id) = handle(&result) else {
        return (-(status(&result).unwrap()), client);
    };
    sockets.release(id as u64);
    read_until(&mut client, b"\r\n\r\n");
    (id, client)
}

fn close_code(client: &mut TcpStream) -> u16 {
    let mut head = [0u8; 4];
    client.read_exact(&mut head).unwrap();
    assert_eq!(head[0], 0x88);
    u16::from_be_bytes([head[2], head[3]])
}

#[test]
fn violations_close_with_the_documented_code() {
    let sockets = Sockets::default();
    let max = [("maxMessage", Val::Int(1000))];
    let big = vec![b'a'; 1001];
    let cases: Vec<(Vec<u8>, u16)> = vec![
        (masked(true, 2, b"x"), UNSUPPORTED),
        (masked(true, 1, &[0xff, 0xfe]), BAD_DATA),
        (masked(true, 1, &big), TOO_BIG),
        (vec![0x81, 0x01, b'x'], PROTOCOL),
        (masked(true, 0, b"x"), PROTOCOL),
        (masked(false, 9, b""), PROTOCOL),
        (masked(true, 8, &[1]), PROTOCOL),
        (masked(true, 8, &1005u16.to_be_bytes()), PROTOCOL),
    ];
    for (bytes, expected) in cases {
        let (id, mut client) = open(&sockets, &max);
        assert!(id > 0);
        client.write_all(&bytes).unwrap();
        assert_eq!(close_code(&mut client), expected);
    }
}

#[test]
fn fragments_count_towards_one_message() {
    let sockets = Sockets::default();
    let (_, mut client) = open(&sockets, &[("maxMessage", Val::Int(10))]);
    client.write_all(&masked(false, 1, b"123456")).unwrap();
    client.write_all(&masked(false, 0, b"7890")).unwrap();
    client.write_all(&masked(true, 0, b"1")).unwrap();
    assert_eq!(close_code(&mut client), TOO_BIG);

    let (_, mut client) = open(&sockets, &[("maxMessage", Val::Int(10))]);
    // A data frame in the middle of a fragmented message is a violation.
    client.write_all(&masked(false, 1, b"12")).unwrap();
    client.write_all(&masked(true, 1, b"34")).unwrap();
    assert_eq!(close_code(&mut client), PROTOCOL);

    // A multi-byte character may be split between fragments.
    let sockets = Sockets::default();
    let (_, mut client) = open(&sockets, &[]);
    let bytes = "é".as_bytes();
    client.write_all(&masked(false, 1, &bytes[..1])).unwrap();
    client.write_all(&masked(true, 0, &bytes[1..])).unwrap();
    assert_eq!(event_kind(&wait_event(&sockets).1), "message");
}

#[test]
fn a_ping_gets_a_pong_between_fragments() {
    let sockets = Sockets::default();
    let (_, mut client) = open(&sockets, &[]);
    client.write_all(&masked(false, 1, b"ab")).unwrap();
    client.write_all(&masked(true, 9, b"p")).unwrap();
    let mut pong = [0u8; 3];
    client.read_exact(&mut pong).unwrap();
    assert_eq!(pong, [0x8a, 1, b'p']);
    client.write_all(&masked(true, 0, b"c")).unwrap();
    let Val::Map(m) = wait_event(&sockets).1 else {
        panic!()
    };
    assert_eq!(m.get("data"), Some(&Val::Str("abc".into())));
}

#[test]
fn a_peer_close_is_echoed_and_reported_once() {
    let sockets = Sockets::default();
    let (_, mut client) = open(&sockets, &[]);
    client
        .write_all(&masked(true, 8, &1001u16.to_be_bytes()))
        .unwrap();
    // 1001 is not a code a peer may send in this registry.
    assert_eq!(close_code(&mut client), 1001);
    let Val::Map(m) = wait_event(&sockets).1 else {
        panic!()
    };
    assert_eq!(m.get("peer"), Some(&Val::Bool(true)));
    assert!(sockets.event().is_none());
}

#[test]
fn an_abrupt_disconnect_reports_close_1006() {
    let sockets = Sockets::default();
    let (_, client) = open(&sockets, &[]);
    drop(client);
    let Val::Map(m) = wait_event(&sockets).1 else {
        panic!()
    };
    assert_eq!(m.get("code"), Some(&Val::Int(1006)));
}

#[test]
fn a_name_has_one_owner_until_it_is_replaced() {
    let sockets = Sockets::default();
    let name = ("name", Val::Str("user:7".into()));
    let (first, mut first_client) = open(&sockets, std::slice::from_ref(&name));
    assert!(first > 0);
    // A second claim is refused and the first keeps working.
    let (second, _) = open(&sockets, std::slice::from_ref(&name));
    assert_eq!(second, -CONFLICT);
    let sent = sockets
        .act(
            "send",
            &options(&[
                ("name", Val::Str("user:7".into())),
                ("text", Val::Str("a".into())),
            ]),
        )
        .unwrap();
    assert_eq!(sent, Val::Bool(true));
    let mut reply = [0u8; 3];
    first_client.read_exact(&mut reply).unwrap();
    assert_eq!(reply, [0x81, 1, b'a']);
    // Replacing closes the old socket and takes the name.
    let (third, mut third_client) = open(&sockets, &[name, ("replace", Val::Bool(true))]);
    assert!(third > 0);
    assert_eq!(close_code(&mut first_client), POLICY);
    sockets
        .act(
            "send",
            &options(&[
                ("name", Val::Str("user:7".into())),
                ("text", Val::Str("b".into())),
            ]),
        )
        .unwrap();
    let mut reply = [0u8; 3];
    third_client.read_exact(&mut reply).unwrap();
    assert_eq!(reply, [0x81, 1, b'b']);
    // An unknown name reaches nothing.
    let missing = sockets
        .act("close", &options(&[("name", Val::Str("nobody".into()))]))
        .unwrap();
    assert_eq!(missing, Val::Bool(false));
}

#[test]
fn a_label_can_close_but_never_send() {
    let sockets = Sockets::default();
    let labels = || Val::List(Shared::new(vec![Val::Str("team:3".into())]));
    let (_, mut a) = open(&sockets, &[("labels", labels())]);
    let (_, mut b) = open(&sockets, &[("labels", labels())]);
    let (_, mut other) = open(&sockets, &[]);
    for op in ["send", "close"] {
        let by_label = options(&[
            ("name", Val::Str("team:3".into())),
            ("text", Val::Str("x".into())),
        ]);
        assert_eq!(sockets.act(op, &by_label).unwrap(), Val::Bool(false));
    }
    let count = sockets
        .act(
            "closeAll",
            &options(&[
                ("label", Val::Str("team:3".into())),
                ("code", Val::Int(4000)),
            ]),
        )
        .unwrap();
    assert_eq!(count, Val::Int(2));
    assert_eq!(close_code(&mut a), 4000);
    assert_eq!(close_code(&mut b), 4000);
    other
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    assert!(other.read(&mut [0u8; 1]).is_err());
    // The label does not name a socket for any other call.
    let bad = options(&[
        ("label", Val::Str("team:3".into())),
        ("code", Val::Int(1002)),
    ]);
    assert!(sockets.act("closeAll", &bad).is_err());
}

#[test]
fn a_target_needs_exactly_one_of_handle_or_name() {
    let sockets = Sockets::default();
    let both = options(&[
        ("socket", Val::Int(1)),
        ("name", Val::Str("a".into())),
        ("text", Val::Str("x".into())),
    ]);
    assert!(sockets.act("send", &both).is_err());
    assert!(
        sockets
            .act("send", &options(&[("text", Val::Str("x".into()))]))
            .is_err()
    );
    assert!(
        sockets
            .act(
                "send",
                &options(&[("socket", Val::Int(-1)), ("text", Val::Str("x".into()))])
            )
            .is_err()
    );
    assert!(
        sockets
            .act("broadcast", &options(&[("socket", Val::Int(1))]))
            .is_err()
    );
}

#[test]
fn the_socket_count_is_bounded() {
    let sockets = Sockets::default();
    sockets.configure(None, None, Some(256));
    let mut keep = Vec::new();
    for _ in 0..MAX_SOCKETS {
        let (id, client) = open(&sockets, &[]);
        assert!(id > 0);
        keep.push(client);
    }
    let (refused, _) = open(&sockets, &[]);
    assert_eq!(refused, -UNAVAILABLE);
}

#[test]
fn a_send_queue_that_never_drains_is_bounded() {
    let sockets = Sockets::default();
    let (id, _client) = open(&sockets, &[]);
    let text = Val::Str("x".repeat(MAX_MESSAGE).into());
    let mut refused = false;
    for _ in 0..8 {
        let result = sockets.act(
            "send",
            &options(&[("socket", Val::Int(id)), ("text", text.clone())]),
        );
        if result.is_err() {
            refused = true;
            break;
        }
    }
    assert!(refused);
    assert!(sockets.lock().out_total <= MAX_KEPT);
    let too_long = Val::Str("x".repeat(MAX_MESSAGE + 1).into());
    assert!(
        sockets
            .act(
                "send",
                &options(&[("socket", Val::Int(id)), ("text", too_long)])
            )
            .is_err()
    );
}

#[test]
fn handles_are_not_sequential() {
    let sockets = Sockets::default();
    let (a, _ca) = open(&sockets, &[]);
    let (b, _cb) = open(&sockets, &[]);
    assert!(a > 0 && b > 0 && a != b && (a - b).abs() > 1000);
}

#[test]
fn the_reader_thread_ends_with_its_host() {
    let sockets = Sockets::default();
    let (_, _client) = open(&sockets, &[]);
    let inner = Arc::downgrade(&sockets.0);
    drop(sockets);
    for _ in 0..200 {
        if inner.upgrade().is_none() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the reader thread kept the sockets alive");
}

#[test]
fn a_peer_that_stops_reading_loses_its_socket() {
    let sockets = Sockets::default();
    let (id, _client) = open(&sockets, &[]);
    let text = Val::Str("x".repeat(MAX_MESSAGE).into());
    let options = options(&[("socket", Val::Int(id)), ("text", text)]);
    // Keep offering data until the kernel buffers are full and the queue
    // stops draining. A refused send is part of that, not the end.
    for _ in 0..1000 {
        let _ = sockets.act("send", &options);
        let dead = sockets
            .lock()
            .sockets
            .get(&(id as u64))
            .is_some_and(|s| s.state == State::Dead);
        if dead {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let Val::Map(m) = wait_event(&sockets).1 else {
        panic!()
    };
    assert_eq!(m.get("kind"), Some(&Val::Str("close".into())));
    assert_eq!(m.get("code"), Some(&Val::Int(i64::from(POLICY))));
    assert_eq!(sockets.lock().out_total, 0);
}

#[test]
fn a_frame_that_starts_and_never_finishes_is_closed() {
    let sockets = Sockets::default();
    let (_, mut client) = open(&sockets, &[]);
    client.write_all(&masked(true, 1, b"hello")[..4]).unwrap();
    assert_eq!(close_code(&mut client), PROTOCOL);
}

#[test]
fn a_peer_that_ignores_our_close_is_dropped() {
    let sockets = Sockets::default();
    let (id, mut client) = open(&sockets, &[]);
    sockets
        .act("close", &options(&[("socket", Val::Int(id))]))
        .unwrap();
    assert_eq!(close_code(&mut client), 1000);
    let Val::Map(m) = wait_event(&sockets).1 else {
        panic!()
    };
    assert_eq!(m.get("peer"), Some(&Val::Bool(false)));
    let mut byte = [0u8; 1];
    assert_eq!(client.read(&mut byte).unwrap(), 0);
}

#[test]
fn bare_control_bytes_in_a_header_refuse_the_upgrade() {
    for extra in [
        "X: a\nSec-WebSocket-Version: 99\r\n",
        "X: a\rb\r\n",
        "X: a\0b\r\n",
        "X: a\n\r\n",
    ] {
        assert!(handshake(&request(extra)).is_none(), "{extra:?}");
    }
    assert!(handshake(&request("X: a\r\n")).is_some());
}

#[test]
fn a_failed_upgrading_request_closes_the_socket_and_drops_messages() {
    let sockets = Sockets::default();
    let (server, mut client) = pair();
    let opened = sockets
        .upgrade(&server, None, vec![], &request(""), &options(&[]))
        .unwrap();
    let id = handle(&opened).unwrap() as u64;
    // A message arrives before the request ends.
    read_until(&mut client, b"\r\n\r\n");
    client.write_all(&masked(true, 1, b"early")).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    sockets.fail(id);
    sockets.release(id);
    assert_eq!(close_code(&mut client), 1011);
    let Val::Map(m) = wait_event(&sockets).1 else {
        panic!()
    };
    assert_eq!(m.get("kind"), Some(&Val::Str("close".into())));
    assert!(sockets.event().is_none());
    assert_eq!(sockets.lock().queued, 0);
}

mod binary;
mod client;
mod clock;
mod closing;
mod heads;

/// A host whose sockets have no room left for what `id` is sent.
fn without_room(sockets: &Sockets) -> (i64, TcpStream) {
    let opened = open(sockets, &[]);
    let mut table = sockets.lock();
    table.limits.share = 2000;
    table.out_total = 1500;
    drop(table);
    opened
}

fn send_by(sockets: &Sockets, id: i64, size: usize, deadline: Instant) -> Checked<Val> {
    let text = Val::Str("a".repeat(size).into());
    let request = options(&[("socket", Val::Int(id)), ("text", text)]);
    sockets.act_by("send", &request, deadline)
}

#[test]
fn a_send_without_room_ends_with_its_run() {
    let sockets = Sockets::default();
    let (id, _client) = without_room(&sockets);
    let started = Instant::now();
    let sent = send_by(&sockets, id, 1000, started + Duration::from_millis(100));
    assert_eq!(sent, Err("KS_TIMEOUT"));
    assert!(started.elapsed() < crate::system::ROOM / 2);
    // With time left it is the room that is missing.
    let sent = send_by(&sockets, id, 1000, started + Duration::from_secs(30));
    assert_eq!(sent, Err(LIMIT));
}

#[test]
fn a_socket_has_its_limit_after_a_wait_too() {
    let sockets = Sockets::default();
    let (id, _client) = without_room(&sockets);
    let late = Instant::now() + Duration::from_secs(30);
    std::thread::scope(|scope| {
        let sent = scope.spawn(|| send_by(&sockets, id, 1000, late).err());
        std::thread::sleep(Duration::from_millis(100));
        {
            // Another worker filled it, and then there was room again.
            let mut table = sockets.lock();
            let sock = table.sockets.values_mut().next().unwrap();
            sock.stream = Box::new(Stuck);
            sock.out = vec![0; MAX_OUT].into();
            table.limits.share = 4 * MAX_OUT;
        }
        assert_eq!(sent.join().unwrap(), Some(LIMIT));
    });
}

/// A client that reads nothing and says nothing.
struct Stuck;
impl Transport for Stuck {
    fn pull(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::WouldBlock.into())
    }
    fn push(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::WouldBlock.into())
    }
    fn close(&mut self) {}
}

#[test]
fn an_app_close_carries_its_reason() {
    let sockets = Sockets::default();
    let (_, mut client) = open(&sockets, &[("name", Val::Str("room".into()))]);
    let close = |reason: String| {
        let given = options(&[
            ("name", Val::Str("room".into())),
            ("code", Val::Int(4000)),
            ("reason", Val::Str(reason.into())),
        ]);
        sockets.act("close", &given)
    };
    assert!(close("x".repeat(124)).is_err());
    close("gone home".to_owned()).unwrap();
    let mut frame = [0u8; 13];
    client.read_exact(&mut frame).unwrap();
    assert_eq!(&frame[..4], &[0x88, 11, 0x0f, 0xa0]);
    assert_eq!(&frame[4..], b"gone home");
}
