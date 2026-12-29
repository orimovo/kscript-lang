//! Request heads over a real listener: the host thread reads them, so a
//! connection that stalls takes no worker with it.
use super::*;
use std::net::TcpListener;

fn serve(per_ip: u64, head: u64) -> (Sockets, std::net::SocketAddr) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let sockets = Sockets::default();
    sockets.configure(None, Some(head), Some(per_ip));
    sockets.attach(&listener, true, "\r\n\r\n").unwrap();
    (sockets, address)
}

fn connect(address: std::net::SocketAddr) -> TcpStream {
    let stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
}

fn ready(sockets: &Sockets, wait: Duration) -> Option<Ready> {
    match sockets.next(wait, true) {
        Some(Next::Http(ready)) => Some(ready),
        _ => None,
    }
}

#[test]
fn a_stalled_head_does_not_hold_up_a_complete_one() {
    let (sockets, address) = serve(16, 1);
    // Many connections that start a head and stop.
    let mut slow: Vec<TcpStream> = (0..8)
        .map(|_| {
            let mut s = connect(address);
            s.write_all(b"GET / HTTP/1.1\r\nHost:").unwrap();
            s
        })
        .collect();
    let mut good = connect(address);
    good.write_all(b"GET /x HTTP/1.1\r\nHost: a\r\n\r\nrest")
        .unwrap();
    let started = Instant::now();
    let got = ready(&sockets, Duration::from_secs(3)).expect("the complete head");
    assert!(started.elapsed() < Duration::from_millis(500));
    assert!(got.head.starts_with("GET /x"));
    // Bytes after the head are kept for the app.
    assert_eq!(got.remainder, b"rest");
    // The stalled ones are cut off at the head deadline, with no worker used.
    assert!(ready(&sockets, Duration::from_millis(1500)).is_none());
    for stream in &mut slow {
        let mut buf = [0u8; 256];
        let mut total = Vec::new();
        loop {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => total.extend_from_slice(&buf[..n]),
            }
        }
        assert!(String::from_utf8_lossy(&total).starts_with("HTTP/1.1 408"));
    }
    assert!(sockets.lock().heads.is_empty());
}

#[test]
fn one_address_waits_for_its_own_connections_to_end() {
    let (sockets, address) = serve(3, 1);
    let held: Vec<TcpStream> = (0..3).map(|_| connect(address)).collect();
    std::thread::sleep(Duration::from_millis(100));
    // The fourth is not refused: it is read once another ends.
    let mut fourth = connect(address);
    fourth.write_all(b"GET /4 HTTP/1.1\r\n\r\n").unwrap();
    assert!(ready(&sockets, Duration::from_millis(200)).is_none());
    drop(held);
    let got = ready(&sockets, Duration::from_secs(2)).unwrap();
    assert!(got.head.starts_with("GET /4"));
    drop(got);
    assert!(sockets.lock().ips.is_empty());
}

#[test]
fn a_visitor_behind_a_trusted_proxy_counts_alone() {
    let mut trust = crate::proxy::Trust::default();
    trust.add("127.0.0.1").unwrap();
    let (sockets, address) = serve(2, 1);
    sockets.trust(trust);
    let ask = |visitor: &str| {
        let mut stream = connect(address);
        let from = format!("X-Forwarded-For: {visitor}");
        write!(stream, "GET / HTTP/1.1\r\n{from}\r\n\r\n").unwrap();
        stream
    };
    let mut held = vec![];
    // Two are the most of one visitor, and of one network with IPv6.
    for visitor in [
        "203.0.113.9",
        "2001:db8:1:2::1",
        "203.0.113.9",
        "2001:db8:1:2::2",
    ] {
        let client = ask(visitor);
        let got = ready(&sockets, Duration::from_secs(2)).expect(visitor);
        assert!(got.seen.unwrap().proxied);
        held.push((client, got));
    }
    for visitor in ["203.0.113.9", "2001:db8:1:2::3"] {
        let mut reply = String::new();
        ask(visitor).read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 503"), "{reply}");
    }
    let other = ask("203.0.113.10");
    let got = ready(&sockets, Duration::from_secs(2)).unwrap();
    assert_eq!(got.seen.unwrap().network(), "203.0.113.10");
    drop((other, got, held));
    assert!(sockets.lock().ips.is_empty());
}

#[test]
fn a_full_address_is_answered_after_a_while() {
    let (sockets, address) = serve(1, 1);
    let mut first = connect(address);
    first.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    let got = ready(&sockets, Duration::from_secs(2)).unwrap();
    // One waits until its time is up. Beyond four, nobody waits.
    let mut waiting: Vec<TcpStream> = (0..5).map(|_| connect(address)).collect();
    let started = Instant::now();
    for stream in waiting.iter_mut().rev() {
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 503"), "{reply}");
        assert!(reply.contains("\r\nRetry-After: "));
        if started.elapsed() < Duration::from_millis(500) {
            continue;
        }
        assert!(started.elapsed() < Duration::from_secs(3));
    }
    drop(got);
    assert!(sockets.lock().parked.is_empty());
}

#[test]
fn a_body_is_read_before_a_worker_is_taken() {
    let (sockets, address) = serve(16, 5);
    let mut slow = connect(address);
    slow.write_all(b"POST / HTTP/1.1\r\nContent-Length: 6\r\n\r\nabc")
        .unwrap();
    assert!(ready(&sockets, Duration::from_millis(200)).is_none());
    slow.write_all(b"def").unwrap();
    let got = ready(&sockets, Duration::from_secs(2)).unwrap();
    assert_eq!(got.remainder, b"abcdef");
    // What is not clear, or waits for an answer, is the program's to judge.
    for head in [
        "Content-Length: 6\r\nContent-Length: 6",
        "Content-Length: +6",
        "Content-Length: 99999999",
        "Transfer-Encoding: identity",
        "Expect: something\r\nContent-Length: 6",
    ] {
        let mut stream = connect(address);
        write!(stream, "POST / HTTP/1.1\r\n{head}\r\n\r\n").unwrap();
        let got = ready(&sockets, Duration::from_secs(2)).expect(head);
        assert_eq!(got.remainder, b"");
    }
}

#[test]
fn a_client_that_holds_its_body_back_is_asked_for_it() {
    let (sockets, address) = serve(16, 5);
    let word = b"HTTP/1.1 100 Continue\r\n\r\n";
    let mut polite = connect(address);
    polite
        .write_all(b"POST / HTTP/1.1\r\nExpect: 100-Continue\r\nContent-Length: 6\r\n\r\n")
        .unwrap();
    // The body is read before a worker is taken, as for any other request.
    assert!(ready(&sockets, Duration::from_millis(200)).is_none());
    let mut got = vec![0; word.len()];
    polite.read_exact(&mut got).unwrap();
    assert_eq!(got, word);
    polite.write_all(b"abcdef").unwrap();
    let got = ready(&sockets, Duration::from_secs(2)).unwrap();
    assert_eq!(got.remainder, b"abcdef");
}

const CHUNKED: &str = "POST / HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n";

#[test]
fn a_body_in_chunks_reaches_the_program_with_its_length() {
    let (sockets, address) = serve(16, 5);
    let head = "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 6\r\n\r\n";
    let mut whole = connect(address);
    write!(whole, "{CHUNKED}3\r\nabc\r\n3\r\ndef\r\n0\r\n\r\n").unwrap();
    let got = ready(&sockets, Duration::from_secs(2)).unwrap();
    assert_eq!(
        (got.head.as_str(), got.remainder.as_slice()),
        (head, &b"abcdef"[..])
    );
    // Split anywhere, also in a size and in the last line.
    let mut slow = connect(address);
    slow.write_all(CHUNKED.as_bytes()).unwrap();
    for part in [
        "0",
        "3\r",
        "\nab",
        "c\r\n",
        "A\r\n0123456789\r\n0\r\n",
        "\r",
    ] {
        assert!(
            ready(&sockets, Duration::from_millis(30)).is_none(),
            "{part:?}"
        );
        slow.write_all(part.as_bytes()).unwrap();
    }
    slow.write_all(b"\n").unwrap();
    let got = ready(&sockets, Duration::from_secs(2)).unwrap();
    assert_eq!(got.remainder, b"abc0123456789");
}

#[test]
fn chunks_that_are_not_plain_and_whole_reach_no_program() {
    let (sockets, address) = serve(64, 5);
    let large = crate::values::MAX_BYTES;
    for (sent, status) in [
        ("3;x=1\r\nabc\r\n0\r\n\r\n".to_owned(), "400"),
        ("3 \r\nabc\r\n0\r\n\r\n".to_owned(), "400"),
        ("0x3\r\nabc\r\n0\r\n\r\n".to_owned(), "400"),
        ("+3\r\nabc\r\n0\r\n\r\n".to_owned(), "400"),
        ("\r\n".to_owned(), "400"),
        ("3\nabc\r\n0\r\n\r\n".to_owned(), "400"),
        ("3\r\nabcd\r\n0\r\n\r\n".to_owned(), "400"),
        ("000000003\r\nabc\r\n0\r\n\r\n".to_owned(), "400"),
        ("0\r\nX-Trailer: 1\r\n\r\n".to_owned(), "400"),
        ("0\r\n\r\nGET / HTTP/1.1\r\n\r\n".to_owned(), "400"),
        (format!("{:x}\r\n", large + 1), "413"),
        (
            format!("{large:x}\r\n{}\r\n1\r\n", "a".repeat(large)),
            "413",
        ),
    ] {
        let mut stream = connect(address);
        stream.write_all(CHUNKED.as_bytes()).unwrap();
        // The answer can come before all of it is sent.
        let _ = stream.write_all(sent.as_bytes());
        assert!(
            ready(&sockets, Duration::from_millis(300)).is_none(),
            "{status}"
        );
        let mut got = [0; 12];
        stream.read_exact(&mut got).unwrap();
        assert_eq!(&got[9..], status.as_bytes(), "{:.40}", sent);
    }
    // A body that ends early is no body either.
    let mut short = connect(address);
    write!(short, "{CHUNKED}3\r\nab").unwrap();
    short.shutdown(std::net::Shutdown::Write).unwrap();
    assert!(ready(&sockets, Duration::from_millis(300)).is_none());
    let mut got = String::new();
    short.read_to_string(&mut got).unwrap();
    assert!(got.starts_with("HTTP/1.1 400"), "{got}");
}

#[test]
fn only_one_plain_encoding_is_taken_apart() {
    let (sockets, address) = serve(64, 5);
    for head in [
        "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\nContent-Length: 3\r\n\r\n",
        "POST / HTTP/1.1\r\nContent-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n",
        "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\nTransfer-Encoding: chunked\r\n\r\n",
        "POST / HTTP/1.1\r\nTransfer-Encoding: chunked, chunked\r\n\r\n",
        "POST / HTTP/1.1\r\nTransfer-Encoding: gzip, chunked\r\n\r\n",
        "POST / HTTP/1.1\r\nTransfer-Encoding: identity\r\n\r\n",
        "POST / HTTP/1.1\r\nTransfer-Encoding : chunked\r\n\r\n",
        "POST / HTTP/1.1\r\nX: a\nTransfer-Encoding: chunked\r\n\r\n",
        "POST / HTTP/1.1\r\n Transfer-Encoding: chunked\r\n\r\n",
        "POST / HTTP/1.1\r\nUpgrade: x\r\nTransfer-Encoding: chunked\r\n\r\n",
        "GET / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
    ] {
        let mut stream = connect(address);
        stream.write_all(head.as_bytes()).unwrap();
        // As it came, for the program to refuse.
        let got = ready(&sockets, Duration::from_secs(2)).unwrap();
        assert_eq!(got.head, head);
        assert_eq!(got.remainder, b"");
    }
}

#[test]
fn a_request_has_nothing_of_the_one_before_it() {
    let (sockets, address) = serve(16, 5);
    let long = format!("{:9000}", "secret");
    for body in [long.as_str(), "ab", "", &long, "c"] {
        let mut stream = connect(address);
        let head = format!("POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n", body.len());
        write!(stream, "{head}{body}").unwrap();
        let got = ready(&sockets, Duration::from_secs(2)).unwrap();
        assert_eq!(got.head, head);
        assert_eq!(got.remainder, body.as_bytes());
    }
}

/// A connection the client reads nothing of, ready to be answered.
fn asked(sockets: &Sockets, address: std::net::SocketAddr) -> (TcpStream, Ready) {
    let mut client = connect(address);
    client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    let got = ready(sockets, Duration::from_secs(2)).unwrap();
    got.stream.set_nonblocking(true).unwrap();
    (client, got)
}

fn unsent(got: Ready, body: &[u8]) -> Unsent {
    Unsent {
        again: None,
        stream: got.stream,
        claim: got.claim,
        bytes: body.to_vec(),
        rest: None,
    }
}

/// A request that a worker of a host with a clock by hand has.
fn asks((mut client, host): (TcpStream, TcpStream), sockets: &Sockets) -> (TcpStream, Ready) {
    client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    arrived(&host);
    sockets.lock().admit(host, HERE);
    let got = ready(sockets, Duration::ZERO).unwrap();
    (client, got)
}

#[test]
fn a_reply_is_sent_without_a_worker_and_keeps_its_place_until_then() {
    let sockets = Sockets::default();
    let (mut client, got) = asks(by_hand(&sockets), &sockets);
    let body = vec![b'x'; 4 << 20];
    assert!(sockets.reply(unsent(got, &body)).is_none());
    let read = std::thread::spawn(move || {
        let mut read = Vec::new();
        client.read_to_end(&mut read).map(|_| read)
    });
    // The system can take all of it at once, so this looks after each pass.
    while !sockets.lock().replies.is_empty() {
        assert_eq!(sockets.lock().ips[&HERE], 1);
        sockets.lock().tick(true);
    }
    assert!(sockets.lock().ips.is_empty());
    assert!(read.join().unwrap().unwrap() == body);
}

#[test]
fn a_client_that_reads_nothing_gives_way_when_there_is_no_room() {
    let sockets = Sockets::default();
    let (mut first, got) = asks(by_hand(&sockets), &sockets);
    let (_second, other) = asks(pair(), &sockets);
    sockets.lock().limits.share = 6 << 20;
    let body = vec![b'x'; 4 << 20];
    // No pass sends any of it: the system could take all for a client.
    assert!(sockets.reply(unsent(got, &body)).is_none());
    let back = sockets.reply(unsent(other, &body));
    sockets.lock().clock.advance(BEHIND);
    let back = sockets.reply(back.unwrap());
    sockets.lock().clock.advance(Duration::from_millis(1));
    assert!(sockets.reply(back.unwrap()).is_none());
    assert_eq!(sockets.lock().replies.len(), 1);
    assert_eq!(sockets.lock().ips.values().sum::<usize>(), 1);
    // The first is the one that is cut.
    assert_eq!(first.read(&mut [0]).unwrap(), 0);
}

#[test]
fn bad_or_oversize_heads_are_dropped() {
    let (sockets, address) = serve(16, 5);
    let mut text = connect(address);
    text.write_all(b"GET /\xff HTTP/1.1\r\n\r\n").unwrap();
    let mut reply = String::new();
    text.read_to_string(&mut reply).unwrap();
    assert!(reply.starts_with("HTTP/1.1 400"));

    let mut big = connect(address);
    let _ = big.write_all(&vec![b'a'; MAX_HEAD_BYTES + 100]);
    let mut reply = String::new();
    let _ = big.read_to_string(&mut reply);
    assert!(reply.is_empty() || reply.starts_with("HTTP/1.1 431"));

    // A peer that leaves mid-head frees its place.
    let mut gone = connect(address);
    gone.write_all(b"GET").unwrap();
    drop(gone);
    assert!(ready(&sockets, Duration::from_millis(300)).is_none());
    assert!(sockets.lock().heads.is_empty());
    assert!(sockets.lock().ips.is_empty());
}

#[test]
fn a_connection_keeps_its_place_while_a_worker_has_it() {
    let (sockets, address) = serve(1, 5);
    let mut first = connect(address);
    first.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    let got = ready(&sockets, Duration::from_secs(2)).unwrap();
    let mut second = connect(address);
    second.write_all(b"GET /b HTTP/1.1\r\n\r\n").unwrap();
    assert!(ready(&sockets, Duration::from_millis(200)).is_none());
    drop(got);
    let got = ready(&sockets, Duration::from_secs(2)).unwrap();
    assert!(got.head.contains("/b"));
}

#[test]
fn the_host_sends_a_whole_file() {
    let path = std::env::temp_dir().join(format!("ks-rest-{}", std::process::id()));
    let data: Vec<u8> = (0..3_000_001u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&path, &data).unwrap();
    let file = std::fs::File::open(&path).unwrap();
    let seen = crate::files::stamp(&file.metadata().unwrap());
    let (sockets, address) = serve(16, 5);
    let (mut client, got) = asked(&sockets, address);
    let mut reply = unsent(got, b"head");
    reply.rest = Some(crate::files::Rest::new(file, seen));
    assert!(sockets.reply(reply).is_none());
    let mut read = Vec::new();
    client.read_to_end(&mut read).unwrap();
    assert!(read == [b"head", &data[..]].concat());
    std::fs::remove_file(path).unwrap();
}

/// A request that ends `short` bytes before its body does.
fn post(address: std::net::SocketAddr, size: usize, short: usize) -> TcpStream {
    let mut client = connect(address);
    write!(client, "POST / HTTP/1.1\r\nContent-Length: {size}\r\n\r\n").unwrap();
    client.write_all(&vec![b'a'; size - short]).unwrap();
    client
}

#[test]
fn a_whole_request_does_not_wait_for_unfinished_ones() {
    let (sockets, address) = serve(16, 5);
    sockets.lock().limits.share = 200_000;
    // Each is told whether it was turned away. More of each is there than fits.
    let hold = |_| {
        std::thread::spawn(move || {
            let mut client = connect(address);
            let mut request = b"POST / HTTP/1.1\r\nContent-Length: 300000\r\n\r\n".to_vec();
            request.resize(request.len() + 299_999, b'a');
            let _ = client.write_all(&request);
            let mut reply = String::new();
            let _ = client.read_to_string(&mut reply);
            reply.starts_with("HTTP/1.1 408")
        })
    };
    let held: Vec<_> = (0..6).map(hold).collect();
    std::thread::sleep(Duration::from_millis(200));
    let started = Instant::now();
    let _whole = post(address, 150_000, 0);
    let got = ready(&sockets, Duration::from_secs(3)).unwrap();
    assert_eq!(got.remainder.len(), 150_000);
    // One turn of a stalled one may pass first, not the turn of each.
    assert!(started.elapsed() < Duration::from_millis(700));
    drop(got);
    // What they sent before buys them no time.
    assert!(held.into_iter().any(|client| client.join().unwrap()));
}

/// The table of a host whose clock the test moves, and both ends of a
/// connection that it has begun to read.
fn by_hand(sockets: &Sockets) -> (TcpStream, TcpStream) {
    let mut table = sockets.lock();
    table.clock = Clock::manual();
    table.delimiter = b"\r\n\r\n".to_vec();
    pair()
}

fn pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = connect(listener.local_addr().unwrap());
    let host = listener.accept().unwrap().0;
    host.set_nonblocking(true).unwrap();
    (client, host)
}

const HERE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
const THERE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 1));

/// Lets `by` pass as it does for a host that is not held up.
fn pass(sockets: &Sockets, by: Duration) {
    for _ in 0..by.as_millis().div_ceil(20) {
        sockets.lock().clock.advance(Duration::from_millis(20));
        sockets.lock().tick(true);
    }
}

fn arrived(stream: &TcpStream) {
    let mut one = [0];
    stream.set_nonblocking(false).unwrap();
    assert_eq!(stream.peek(&mut one).unwrap(), 1);
    stream.set_nonblocking(true).unwrap();
}

fn waits(head: &str) -> Ready {
    Ready {
        keep: None,
        stream: pair().1,
        head: head.into(),
        remainder: Vec::new(),
        claim: None,
        unread: false,
        body: None,
        seen: None,
        ip: HERE,
        since: Duration::ZERO,
    }
}

#[test]
fn whole_requests_count_until_a_worker_has_them() {
    let (sockets, address) = serve(64, 5);
    sockets.lock().limits.share = 100_000;
    let request = format!("GET / HTTP/1.1\r\nA: {}\r\n\r\n", "a".repeat(40_000));
    let clients: Vec<_> = (0..10)
        .map(|_| {
            let mut client = connect(address);
            let request = request.clone();
            std::thread::spawn(move || client.write_all(request.as_bytes()).map(|()| client))
        })
        .collect();
    std::thread::sleep(Duration::from_millis(500));
    {
        let table = sockets.lock();
        assert!(table.received() >= table.ready.len() * request.len());
        // One more can pass on the way in.
        assert!(
            (1..=4).contains(&table.ready.len()),
            "{}",
            table.ready.len()
        );
    }
    // All of them have their turn.
    for _ in 0..clients.len() {
        let got = ready(&sockets, Duration::from_secs(3)).expect("a whole request");
        assert_eq!(got.head.len(), request.len());
    }
    for client in clients {
        client.join().unwrap().unwrap();
    }
}

#[test]
fn a_new_connection_waits_when_whole_ones_fill_the_room() {
    let sockets = Sockets::default();
    let (_client, host) = by_hand(&sockets);
    let mut table = sockets.lock();
    table.limits.share = 29;
    table
        .ready
        .push_back(waits("GET / HTTP/1.1\r\nHost: abc\r\n\r\n"));
    assert!(table.received() >= 29);
    table.admit(host, THERE);
    assert_eq!((table.heads.len(), table.parked.len()), (0, 1));
    table.ready.clear();
    table.tick(true);
    assert_eq!((table.heads.len(), table.parked.len()), (1, 0));
}

#[test]
fn the_last_place_is_given_once() {
    let sockets = Sockets::default();
    let (_client, host) = by_hand(&sockets);
    let mut table = sockets.lock();
    for _ in 1..MAX_HEADS {
        // Some systems allow a process no more than 256 descriptors.
        let Ok(stream) = host.try_clone() else {
            return;
        };
        table.ready.push_back(Ready {
            keep: None,
            stream,
            head: String::new(),
            remainder: Vec::new(),
            claim: None,
            unread: false,
            body: None,
            seen: None,
            ip: HERE,
            since: Duration::ZERO,
        });
    }
    let now = table.now;
    table
        .parked
        .push_back((host.try_clone().unwrap(), HERE, now));
    assert!(!table.closed());
    // The host fills it between a look and the next connection.
    table.limits.per_ip = Some(MAX_HEADS);
    table.unpark();
    table.admit(host, THERE);
    assert_eq!(table.heads.len() + table.ready.len(), MAX_HEADS);
    assert_eq!(table.parked.len(), 1);
}

#[test]
fn what_comes_after_the_deadline_is_too_late() {
    let sockets = Sockets::default();
    let (mut client, host) = by_hand(&sockets);
    let look = host.try_clone().unwrap();
    sockets.lock().admit(host, HERE);
    let limit = sockets.lock().limits.head;
    pass(&sockets, limit - Duration::from_millis(40));
    assert_eq!(sockets.lock().heads.len(), 1);
    // The next pass finds it, and is past the limit.
    sockets.lock().clock.advance(Duration::from_millis(50));
    client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    arrived(&look);
    sockets.lock().tick(true);
    let table = sockets.lock();
    assert!(table.heads.is_empty() && table.ready.is_empty());
    assert!(table.ips.is_empty());
}

#[test]
fn a_body_that_always_has_more_ends_at_its_deadline() {
    let sockets = Sockets::default();
    let (mut client, host) = by_hand(&sockets);
    let look = host.try_clone().unwrap();
    client
        .write_all(b"POST / HTTP/1.1\r\nContent-Length: 900000\r\n\r\n")
        .unwrap();
    arrived(&look);
    sockets.lock().admit(host, HERE);
    let begun = sockets.lock().now;
    while !sockets.lock().heads.is_empty() {
        assert!(sockets.lock().now - begun < DEFAULT_HEAD + Duration::from_secs(1));
        client.write_all(&[b'a'; 100]).unwrap();
        arrived(&look);
        pass(&sockets, Duration::from_millis(20));
    }
    assert!(sockets.lock().ready.is_empty());
}

#[test]
fn a_parked_connection_past_its_time_is_not_let_in() {
    let sockets = Sockets::default();
    let (_client, host) = by_hand(&sockets);
    let mut table = sockets.lock();
    table.parked.push_back((host, HERE, Duration::ZERO));
    table
        .clock
        .advance(table.limits.head + Duration::from_millis(1));
    table.tick(true);
    assert!(table.parked.is_empty() && table.heads.is_empty());
}

#[test]
fn a_pause_of_the_host_is_not_the_clients_time() {
    let sockets = Sockets::default();
    let (mut client, host) = by_hand(&sockets);
    let look = host.try_clone().unwrap();
    sockets.lock().admit(host, HERE);
    client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    arrived(&look);
    let mut table = sockets.lock();
    table.clock.advance(table.limits.head * 2);
    table.tick(true);
    assert_eq!(table.ready.len(), 1);
}

#[test]
fn a_head_has_a_strict_limit() {
    for (over, whole) in [(0, 1), (1, 0)] {
        let (sockets, address) = serve(16, 5);
        let mut client = connect(address);
        let start = b"GET / HTTP/1.1\r\nA: ";
        let mut request = start.to_vec();
        request.resize(MAX_HEAD_BYTES - 4 + over, b'a');
        request.extend(b"\r\n\r\n");
        client.write_all(&request).unwrap();
        let got = ready(&sockets, Duration::from_millis(500));
        assert_eq!(got.iter().count(), whole);
    }
}

#[test]
fn a_file_reply_keeps_room_for_its_next_part() {
    let sockets = Sockets::default();
    let (_client, host) = by_hand(&sockets);
    let mut table = sockets.lock();
    table.limits.share = CHUNK;
    let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
    let seen = crate::files::stamp(&file.metadata().unwrap());
    table.replies.push(Reply {
        again: None,
        stream: host,
        ip: None,
        bytes: Vec::new(),
        sent: 0,
        rest: Some(crate::files::Rest::new(file, seen)),
        since: Duration::ZERO,
        until: DEFAULT_HEAD,
        progress: Duration::ZERO,
        taken: 0,
    });
    assert!(!table.make_room(1));
    // Nor while its file is being read.
    table.replies.clear();
    assert!(table.make_room(1));
    // With all the memory it has, which can be more than one part.
    table.reading = Some(CHUNK);
    assert!(!table.make_room(1));
    table.limits.share = 3 * CHUNK;
    assert!(table.make_room(CHUNK));
    table.reading = Some(3 * CHUNK);
    assert!(!table.make_room(CHUNK));
}

#[test]
fn a_whole_request_waits_for_a_worker_only_so_long() {
    let sockets = Sockets::default();
    let (mut client, host) = by_hand(&sockets);
    client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    arrived(&host);
    // Every worker is busy: none asks for it.
    sockets.lock().admit(host, HERE);
    pass(&sockets, QUEUED - Duration::from_millis(100));
    assert_eq!(sockets.lock().ready.len(), 1);
    assert_eq!(sockets.lock().ips[&HERE], 1);
    pass(&sockets, Duration::from_millis(200));
    {
        let table = sockets.lock();
        assert!(table.ready.is_empty() && table.ips.is_empty());
        assert_eq!(table.received(), 0);
    }
    let mut reply = String::new();
    client.read_to_string(&mut reply).unwrap();
    assert!(reply.starts_with("HTTP/1.1 503"));
    assert!(reply.contains("\r\nRetry-After: "));
    // Its place is given back once.
    pass(&sockets, Duration::from_secs(3));
    assert!(sockets.lock().ips.is_empty());
}

#[test]
fn waiting_and_running_are_counted_apart() {
    let sockets = Sockets::default();
    let mut clients = Vec::new();
    let (first, host) = by_hand(&sockets);
    clients.push((first, host));
    clients.push(pair());
    for (client, host) in &mut clients {
        client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
        arrived(host);
        let copy = host.try_clone().unwrap();
        sockets.lock().admit(copy, HERE);
    }
    // The first waits two seconds, and then keeps its worker for longer than
    // the second may wait.
    pass(&sockets, Duration::from_secs(2));
    let got = ready(&sockets, Duration::ZERO).unwrap();
    assert_eq!(sockets.lock().load.active, 1);
    pass(&sockets, QUEUED + Duration::from_secs(1));
    let load = sockets.lock().load;
    assert_eq!((load.late, load.busy, load.active), (1, 1, 1));
    assert_eq!(load.ran, Duration::ZERO);
    assert!(load.waited > QUEUED && load.waited < QUEUED + Duration::from_secs(1));
    drop(got);
    assert!(sockets.lock().ips.is_empty());
    drop(RUNS.take());
    let mut table = sockets.lock();
    let now = table.now;
    let report = table.load.report(now).unwrap();
    assert_eq!(report.ran, QUEUED + Duration::from_secs(1));
    assert_eq!(report.waited, load.waited);
    // Not again until there is something new, and not for each.
    assert_eq!(table.load.report(now), None);
    table.load.late = 1;
    assert_eq!(table.load.report(now), None);
    assert!(table.load.report(now + QUEUED).is_some());
}

#[test]
fn many_unread_replies_cost_a_worker_little() {
    let sockets = Sockets::default();
    let (_client, host) = by_hand(&sockets);
    let mut table = sockets.lock();
    table.limits.share = 10_000;
    let step = Duration::from_millis(5);
    let begun = table.now;
    // As the worker does it, one after the other.
    for _ in 0..20 {
        while !table.make_room(10_000) {
            table.clock.advance(step);
            table.refresh();
        }
        let now = table.now;
        table.replies.push(Reply {
            again: None,
            stream: host.try_clone().unwrap(),
            ip: None,
            bytes: vec![0; 10_000],
            sent: 0,
            rest: None,
            since: now,
            until: now + DEFAULT_HEAD,
            progress: now,
            taken: 0,
        });
    }
    // The first shortage has the usual second.
    assert!(table.now - begun < BEHIND * 4);
    assert!(table.now - begun > BEHIND);
    table.clock.advance(BEHIND * 2);
    table.refresh();
    // Later on it is a new one.
    let now = table.now;
    (table.replies[0].since, table.replies[0].progress) = (now, now);
    assert!(!table.make_room(1));
    table.clock.advance(TURN * 2);
    table.refresh();
    assert!(!table.make_room(1));
}

#[cfg(unix)]
#[test]
fn slow_storage_holds_up_no_other_client() {
    let path = std::env::temp_dir().join(format!("ks-slow-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let made = std::process::Command::new("mkfifo").arg(&path).status();
    assert!(made.unwrap().success());
    // It has nothing to read until the test writes.
    let mut open = std::fs::File::options();
    let mut pipe = open.read(true).write(true).open(&path).unwrap();
    let mut seen = crate::files::stamp(&pipe.metadata().unwrap());
    seen.0 = 3 * CHUNK as u64;
    let (sockets, address) = serve(16, 5);
    let (mut slow, got) = asked(&sockets, address);
    let mut reply = unsent(got, b"head");
    reply.rest = Some(crate::files::Rest::new(pipe.try_clone().unwrap(), seen));
    assert!(sockets.reply(reply).is_none());
    let mut head = [0; 4];
    slow.read_exact(&mut head).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let started = Instant::now();
    for _ in 0..5 {
        drop(asked(&sockets, address));
    }
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(sockets.lock().reading, Some(CHUNK));
    pipe.write_all(&vec![b'x'; 2 * CHUNK]).unwrap();
    slow.read_exact(&mut vec![0; 2 * CHUNK]).unwrap();
    pipe.write_all(&vec![b'x'; CHUNK]).unwrap();
    // The size changed, so the end is cut and the place is free again.
    slow.read_to_end(&mut Vec::new()).unwrap();
    std::fs::remove_file(path).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(sockets.lock().reading, None);
    assert!(sockets.lock().replies.is_empty());
}

#[test]
fn a_client_does_not_pay_for_time_the_host_did_not_read() {
    let sockets = Sockets::default();
    drop(by_hand(&sockets));
    sockets.lock().limits.share = 100_000;
    let size = 300_000;
    let clients: Vec<_> = (0..12)
        .map(|_| {
            let (mut client, host) = pair();
            let send = std::thread::spawn(move || {
                write!(client, "POST / HTTP/1.1\r\nContent-Length: {size}\r\n\r\n")?;
                client.write_all(&vec![b'a'; size]).map(|()| client)
            });
            arrived(&host);
            sockets.lock().admit(host, HERE);
            send
        })
        .collect();
    for _ in 0..clients.len() {
        // The clock stands still, so it does not matter how fast they send.
        while sockets.lock().ready.is_empty() {
            sockets.lock().tick(true);
        }
        let got = ready(&sockets, Duration::ZERO).unwrap();
        assert_eq!(got.remainder.len(), size);
        // Workers are slow: in all most wait longer than a silent client may.
        for _ in 0..25 {
            let mut table = sockets.lock();
            // Each has sent as much as there was room for.
            let more = table.heads.iter().filter(|head| head.left() > 0);
            more.for_each(|head| arrived(&head.stream));
            table.clock.advance(Duration::from_millis(20));
            table.tick(true);
        }
    }
    for client in clients {
        client.join().unwrap().unwrap();
    }
}

/// A client that was late for once: it had its turn and lost it, with `left`
/// bytes to go.
fn late_once(sockets: &Sockets, left: usize) -> (TcpStream, TcpStream) {
    let (mut client, host) = by_hand(sockets);
    let look = host.try_clone().unwrap();
    sockets.lock().limits.share = 100_000;
    let size = 120_000 + left;
    write!(client, "POST / HTTP/1.1\r\nContent-Length: {size}\r\n\r\n").unwrap();
    arrived(&look);
    sockets.lock().admit(host, HERE);
    for part in 1..=12 {
        client.write_all(&[b'a'; 10_000]).unwrap();
        while sockets.lock().heads[0].bytes.len() < part * 10_000 {
            sockets.lock().tick(true);
        }
    }
    pass(sockets, TURN + Duration::from_millis(20));
    assert!(sockets.lock().heads[0].pace.passed);
    (client, look)
}

/// All workers have enough to do for `by`, so the host reads nobody.
fn busy_workers(sockets: &Sockets, by: Duration) {
    let mut whole = waits(&"a".repeat(100_000));
    whole.since = sockets.lock().now;
    sockets.lock().ready.push_back(whole);
    pass(sockets, by);
    sockets.lock().ready.clear();
}

/// A distant client is late each time that its answer takes longer than a turn.
#[test]
fn a_client_that_was_late_once_does_not_pay_for_the_workers() {
    // It has more to send, or no more than is here.
    for (left, there) in [(300_000, GOES_ON), (10, 10)] {
        let sockets = Sockets::default();
        let (mut client, look) = late_once(&sockets, left);
        client.write_all(&vec![b'a'; there]).unwrap();
        arrived(&look);
        busy_workers(&sockets, BEHIND * 3);
        assert_eq!(sockets.lock().heads.len(), 1);
        let rest = vec![b'a'; left - there];
        let send = std::thread::spawn(move || client.write_all(&rest).map(|()| client));
        while sockets.lock().ready.is_empty() {
            assert_eq!(sockets.lock().heads.len(), 1);
            sockets.lock().tick(true);
        }
        assert_eq!(sockets.lock().ready[0].remainder.len(), 120_000 + left);
        send.join().unwrap().unwrap();
    }
}

/// The host can have read a part of what ends the head.
#[test]
fn a_head_that_was_late_once_does_not_pay_for_the_workers() {
    for there in 1..=5 {
        let sockets = Sockets::default();
        let (mut client, host) = by_hand(&sockets);
        let look = host.try_clone().unwrap();
        sockets.lock().limits.share = 1000;
        let text = format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(2000));
        let (read, more) = text.split_at(text.len() - there);
        client.write_all(read.as_bytes()).unwrap();
        arrived(&look);
        sockets.lock().admit(host, HERE);
        while sockets.lock().heads[0].bytes.len() < read.len() {
            sockets.lock().tick(true);
        }
        sockets.lock().heads[0].first = true;
        pass(&sockets, TURN + Duration::from_millis(20));
        assert!(sockets.lock().heads[0].pace.passed);
        client.write_all(more.as_bytes()).unwrap();
        arrived(&look);
        busy_workers(&sockets, BEHIND * 3);
        assert_eq!(sockets.lock().heads.len(), 1);
        sockets.lock().tick(true);
        assert_eq!(sockets.lock().ready.len(), 1);
    }
}

/// A distant client's bytes come in pieces, and a system may show the first only.
#[test]
fn a_client_goes_on_whatever_pieces_its_bytes_come_in() {
    let sockets = Sockets::default();
    let (mut client, look) = late_once(&sockets, 300_000);
    client.set_nodelay(true).unwrap();
    for _ in 0..5 {
        client.write_all(&[b'a'; 1200]).unwrap();
    }
    while look.ahead(&mut [0; GOES_ON]) < GOES_ON {
        std::thread::yield_now();
    }
    busy_workers(&sockets, BEHIND * 3);
    assert_eq!(sockets.lock().heads.len(), 1);
}

#[test]
fn a_client_that_sends_next_to_nothing_pays_for_its_wait() {
    // Too little to say that it goes on, and enough while there is no room.
    for (there, full) in [(GOES_ON - 1, false), (GOES_ON, true)] {
        let sockets = Sockets::default();
        let (mut client, look) = late_once(&sockets, 300_000);
        // `GOES_ON` is smaller on Windows, where it does not make up for a turn.
        client
            .write_all(&vec![b'a'; if full { 4 * 1024 } else { there }])
            .unwrap();
        arrived(&look);
        if full {
            // It made up for most of it, and then others filled the room for turns.
            let mut table = sockets.lock();
            while table.heads[0].pace.behind(table.now) > TURN {
                table.tick(true);
            }
            let most = table.most();
            table.heads[0].bytes.reserve_exact(most);
            client.write_all(&vec![b'a'; there]).unwrap();
            arrived(&look);
        }
        busy_workers(&sockets, BEHIND + TURN);
        assert!(sockets.lock().heads.is_empty());
        assert!(sockets.lock().ips.is_empty());
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 408"));
    }
}

/// Between two passes nobody knows yet whose time it is.
#[test]
fn a_slow_pass_costs_a_client_nothing_when_there_is_no_room() {
    let sockets = Sockets::default();
    let (mut client, host) = by_hand(&sockets);
    let look = host.try_clone().unwrap();
    sockets.lock().limits.share = 1000;
    write!(client, "POST / HTTP/1.1\r\nContent-Length: 90000\r\n\r\n").unwrap();
    client.write_all(&[b'a'; 2000]).unwrap();
    arrived(&look);
    sockets.lock().admit(host, HERE);
    while sockets.lock().heads[0].bytes.len() < 2000 {
        sockets.lock().tick(true);
    }
    // It is a little late itself, and then has more than there is room for.
    pass(&sockets, Duration::from_millis(60));
    client.write_all(&[b'a'; 2000]).unwrap();
    arrived(&look);
    let most = sockets.lock().most();
    sockets.lock().heads[0].bytes.reserve_exact(most);
    for _ in 0..20 {
        sockets.lock().clock.advance(PASS);
        sockets.lock().tick(true);
        assert_eq!(sockets.lock().heads.len(), 1);
    }
}

/// Workers look at the clock too, and the host is still the one that is late.
#[test]
fn a_pause_that_workers_see_ends_no_turn() {
    let sockets = Sockets::default();
    let (mut client, host) = by_hand(&sockets);
    let look = host.try_clone().unwrap();
    sockets.lock().limits.share = 1000;
    write!(client, "POST / HTTP/1.1\r\nContent-Length: 90000\r\n\r\n").unwrap();
    client.write_all(&[b'a'; 2000]).unwrap();
    arrived(&look);
    sockets.lock().admit(host, HERE);
    while sockets.lock().heads[0].bytes.len() < 2000 {
        sockets.lock().tick(true);
    }
    client.write_all(&[b'a'; 2000]).unwrap();
    arrived(&look);
    sockets.lock().heads[0].first = true;
    for _ in 0..3 {
        sockets
            .lock()
            .clock
            .advance(PASS + Duration::from_millis(50));
        assert!(ready(&sockets, Duration::ZERO).is_none());
    }
    sockets.lock().tick(true);
    let table = sockets.lock();
    assert!(table.heads[0].first && !table.heads[0].pace.passed);
    assert_eq!(table.heads[0].bytes.len(), 4000);
}

#[test]
fn a_pause_of_the_host_cuts_no_reply() {
    let sockets = Sockets::default();
    let (mut client, host) = by_hand(&sockets);
    let mut table = sockets.lock();
    let now = table.now;
    table.replies.push(Reply {
        again: None,
        stream: host,
        ip: None,
        bytes: b"all of it".to_vec(),
        sent: 0,
        rest: None,
        since: now,
        until: now + DEFAULT_HEAD,
        progress: now,
        taken: 0,
    });
    table.clock.advance(DEFAULT_HEAD * 3);
    table.tick(true);
    table.tick(true);
    assert!(table.replies.is_empty());
    let mut reply = Vec::new();
    client.read_to_end(&mut reply).unwrap();
    assert_eq!(reply, b"all of it");
}

/// Short of memory a worker waits for others to end. With no other there is
/// nothing to wait for.
#[test]
fn the_only_worker_does_not_wait_for_memory() {
    let time = Duration::from_millis(400);
    let (sockets, address) = serve(16, 5);
    crate::memory::SHORT.set(true);
    let ask = || {
        let mut client = TcpStream::connect(address).unwrap();
        client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
        // The host has it whole, so what follows is the wait for memory alone.
        while sockets.lock().ready.is_empty() {
            std::thread::sleep(Duration::from_millis(1));
        }
        client
    };
    let _first = ask();
    let begun = Instant::now();
    let running = sockets.next(time, true);
    assert!(running.is_some());
    assert!(begun.elapsed() < time);
    let _second = ask();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            crate::memory::SHORT.set(true);
            let begun = Instant::now();
            assert!(sockets.next(time, true).is_some());
            assert!(begun.elapsed() >= time);
        });
    });
    crate::memory::SHORT.set(false);
}

/// Three replies that wait for their file, each with a place of its client.
fn three_due(sockets: &Sockets) -> Vec<TcpStream> {
    let mut clients = Vec::new();
    let mut table = sockets.lock();
    table.limits.share = 3 * CHUNK;
    let path = std::env::current_exe().unwrap();
    for i in 0..3 {
        let (client, host) = pair();
        clients.push(client);
        let file = std::fs::File::open(&path).unwrap();
        let seen = crate::files::stamp(&file.metadata().unwrap());
        *table.ips.entry(HERE).or_default() += 1;
        let now = table.now;
        table.due.push_back(Reply {
            again: None,
            stream: host,
            ip: Some(HERE),
            bytes: Vec::new(),
            sent: 0,
            rest: Some(crate::files::Rest::new(file, seen)),
            since: now,
            until: now + Duration::from_secs(10 + i),
            progress: now,
            taken: 0,
        });
    }
    clients
}

#[test]
fn a_reply_that_waits_for_storage_gives_way_and_ends_in_time() {
    let sockets = Sockets::default();
    let (_client, _host) = by_hand(&sockets);
    let _clients = three_due(&sockets);
    assert!(!sockets.lock().make_room(CHUNK));
    pass(&sockets, BEHIND + Duration::from_millis(100));
    // One is enough for the room that is needed.
    assert!(sockets.lock().make_room(CHUNK));
    assert_eq!(sockets.lock().due.len(), 2);
    assert_eq!(sockets.lock().ips[&HERE], 2);
    // Nobody needs the room of the others. They have their time.
    pass(&sockets, Duration::from_secs(8));
    assert_eq!(sockets.lock().due.len(), 2);
    pass(&sockets, Duration::from_secs(4));
    assert!(sockets.lock().due.is_empty());
    assert!(sockets.lock().ips.is_empty());
}

#[test]
fn a_reply_whose_file_nobody_reads_gives_its_place_back() {
    let sockets = Sockets::default();
    let (_client, _host) = by_hand(&sockets);
    let _clients = three_due(&sockets);
    let mut table = sockets.lock();
    table.replies = std::mem::take(&mut table.due).into();
    // The thread is gone.
    table.files = Some(std::sync::mpsc::channel().0);
    table.write_replies();
    assert!(table.replies.is_empty() && table.due.is_empty());
    assert!(table.ips.is_empty());
}

#[test]
fn a_pause_of_the_host_is_not_a_wait_for_a_worker() {
    let sockets = Sockets::default();
    let (mut client, host) = by_hand(&sockets);
    client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    arrived(&host);
    sockets.lock().admit(host, HERE);
    // The worker is the first to look again.
    sockets.lock().clock.advance(QUEUED * 2);
    assert!(ready(&sockets, Duration::ZERO).is_some());
}

#[test]
fn a_host_at_rest_does_not_stretch_a_wait() {
    let sockets = Sockets::default();
    let (mut client, host) = by_hand(&sockets);
    client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    arrived(&host);
    sockets.lock().admit(host, HERE);
    // Sleeps take a little longer than asked.
    let step = POLL_EMPTY + Duration::from_millis(20);
    let mut took = Duration::ZERO;
    while !sockets.lock().ready.is_empty() {
        sockets.lock().clock.advance(step);
        sockets.lock().tick(false);
        took += step;
    }
    assert!(took < QUEUED + step * 2, "{took:?}");
}

#[test]
fn a_worker_that_ends_is_not_busy() {
    let (sockets, address) = serve(16, 5);
    let mut client = connect(address);
    client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            assert!(ready(&sockets, Duration::from_secs(2)).is_some());
            assert_eq!(sockets.lock().load.active, 1);
        });
        worker.join().unwrap();
    });
    // The end of a scope does not wait for what the thread still had.
    let started = Instant::now();
    while sockets.lock().load.active > 0 {
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn large(size: usize) -> Vec<u8> {
    let mut body = b"--x7\r\na: 1\r\n\r\n".to_vec();
    body.resize(size - 10, b'z');
    body.extend_from_slice(b"\r\n--x7--\r\n");
    body
}

fn upload(got: Ready, size: usize) -> Upload {
    let folder = std::env::temp_dir().canonicalize().unwrap();
    Upload {
        stream: got.stream,
        head: got.head,
        claim: got.claim,
        seen: got.seen,
        incoming: crate::bodies::Incoming {
            file: crate::bodies::nameless(&folder).unwrap(),
            size: size as u64,
            boundary: "x7".into(),
            begun: got.remainder,
        },
    }
}

#[test]
fn a_large_body_takes_no_worker_and_its_request_comes_again() {
    let (sockets, address) = serve(16, 5);
    let size = 3 * crate::values::MAX_BYTES;
    let mut client = connect(address);
    let body = large(size);
    write!(client, "POST /x HTTP/1.1\r\nContent-Length: {size}\r\n\r\n").unwrap();
    client.write_all(&body[..1000]).unwrap();
    let got = ready(&sockets, Duration::from_secs(2)).expect("the head alone");
    assert!(got.unread && got.body.is_none());
    assert!(sockets.receive(upload(got, size)).unwrap().is_none());
    // It keeps its place meanwhile, and others are served.
    let mut other = connect(address);
    other.write_all(b"GET /y HTTP/1.1\r\n\r\n").unwrap();
    let between = ready(&sockets, Duration::from_secs(2)).expect("another request");
    assert!(between.head.starts_with("GET /y") && !between.unread);
    drop(between);
    client.write_all(&body[1000..]).unwrap();
    let got = ready(&sockets, Duration::from_secs(10)).expect("the whole request");
    assert!(got.head.starts_with("POST /x") && !got.unread && got.remainder.is_empty());
    let mut whole = crate::bodies::Body::from(got.body.unwrap());
    let parts = whole.parts("x7").unwrap().unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].size as usize, size - 14 - 10);
    drop(got.claim);
    assert!(sockets.lock().ips.is_empty());
}

/// Its file is on the disk until the request ends, not until it is read.
#[test]
fn a_large_body_keeps_its_place_until_its_request_ends() {
    let (sockets, address) = serve(64, 5);
    let size = 2 * crate::values::MAX_BYTES;
    let mut clients: Vec<_> = (0..MAX_UPLOADS)
        .map(|_| {
            let client = post(address, size, size);
            let got = ready(&sockets, Duration::from_secs(2)).expect("the head alone");
            assert!(sockets.receive(upload(got, size)).unwrap().is_none());
            client
        })
        .collect();
    for client in &mut clients {
        client.write_all(&large(size)).unwrap();
    }
    // All are there. One waits for a worker, the others have one.
    let mut running: Vec<_> = (1..clients.len())
        .map(|_| {
            let got = ready(&sockets, Duration::from_secs(10)).expect("a whole request");
            crate::bodies::Body::from(got.body.unwrap())
        })
        .collect();
    while sockets.lock().ready.is_empty() {
        std::thread::sleep(Duration::from_millis(5));
    }
    for _ in 0..2 {
        assert!(sockets.lock().ready[0].body.is_some());
        let _client = post(address, size, size);
        while sockets.lock().ready.len() == 1 {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut got = sockets.lock().ready.pop_back().unwrap();
        got.claim = Some(Claim {
            inner: Arc::clone(&sockets.0),
            ip: got.ip,
        });
        let back = sockets.receive(upload(got, size)).unwrap();
        // The second time a request has ended.
        assert_eq!(back.is_some(), running.len() == MAX_UPLOADS - 1);
        running.pop();
    }
}

/// Others can still send a file while one address keeps all that it may.
#[test]
fn one_address_has_half_of_the_places_for_large_bodies() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let size = 2 * crate::values::MAX_BYTES;
    // Behind a proxy here, or one the operator speaks of, all have one address.
    for (loopback, per_ip, most) in [
        (false, None, MAX_UPLOADS / 2),
        (true, None, MAX_UPLOADS),
        (false, Some(64), MAX_UPLOADS),
    ] {
        let sockets = Sockets::default();
        sockets.configure(None, None, per_ip);
        sockets.lock().loopback = loopback;
        let ask = |ip| {
            let client = connect(address);
            let claim = Claim {
                inner: Arc::clone(&sockets.0),
                ip,
            };
            *sockets.lock().ips.entry(ip).or_default() += 1;
            let mut got = waits("POST /x HTTP/1.1\r\n\r\n");
            got.stream = listener.accept().unwrap().0;
            got.claim = Some(claim);
            (client, sockets.receive(upload(got, size)).unwrap())
        };
        let mut clients = Vec::new();
        for _ in 0..most {
            let (client, back) = ask(HERE);
            assert!(back.is_none());
            clients.push(client);
        }
        assert!(ask(HERE).1.is_some());
        assert_eq!(ask(THERE).1.is_some(), most == MAX_UPLOADS);
    }
}

#[test]
fn a_large_body_that_stops_is_answered_and_one_too_many_goes_back() {
    let (sockets, address) = serve(16, 5);
    let size = 2 * crate::values::MAX_BYTES;
    let begin = || {
        let mut client = connect(address);
        write!(client, "POST /x HTTP/1.1\r\nContent-Length: {size}\r\n\r\n").unwrap();
        let got = ready(&sockets, Duration::from_secs(2)).expect("the head alone");
        (client, sockets.receive(upload(got, size)).unwrap())
    };
    let clients: Vec<_> = (0..MAX_UPLOADS)
        .map(|_| {
            let (client, back) = begin();
            assert!(back.is_none());
            client
        })
        .collect();
    let (_last, back) = begin();
    assert!(back.is_some_and(|back| back.claim.is_some()));
    let mut clients = clients.into_iter();
    // One leaves and one falls silent.
    let gone = clients.next().unwrap();
    drop(gone);
    let mut silent = clients.next().unwrap();
    silent
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let mut reply = String::new();
    silent.read_to_string(&mut reply).unwrap();
    assert!(reply.starts_with("HTTP/1.1 408"));
    assert!(ready(&sockets, Duration::from_millis(50)).is_none());
}

/// A host with its own threads whose clock the test moves.
struct Threads {
    sockets: Sockets,
    address: std::net::SocketAddr,
}

impl Threads {
    fn new(per_ip: u64) -> Self {
        let sockets = Sockets::default();
        sockets.lock().clock = Clock::manual();
        sockets.configure(None, Some(5), Some(per_ip));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        sockets.attach(&listener, true, "\r\n\r\n").unwrap();
        // With such a clock `attach` starts none.
        let inner = Arc::clone(&sockets.0);
        std::thread::spawn(move || reactor(inner));
        Threads { sockets, address }
    }

    /// Waits for the threads. Only a host that stands still takes this long.
    fn until(&self, done: impl Fn(&Table) -> bool) {
        let started = Instant::now();
        while !done(&self.sockets.lock()) {
            assert!(started.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    /// Lets `by` pass, with a look of the host at each step.
    fn pass(&self, by: Duration) {
        for _ in 0..by.as_millis().div_ceil(20) {
            self.sockets.lock().clock.advance(Duration::from_millis(20));
            self.until(|table| table.passed == table.clock.now());
        }
    }

    /// A request that is whole at once and ends with its reply.
    fn small(&self) {
        let mut client = connect(self.address);
        client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
        let got = ready(&self.sockets, Duration::from_secs(60)).unwrap();
        crate::system::end(&got.stream).unwrap();
        drop(got);
        assert_eq!(client.read(&mut [0]).unwrap(), 0);
    }
}

/// Whatever the host has seen before: it can be asleep, and small requests
/// come and go beside the slow ones.
#[test]
fn a_slow_client_ends_at_the_same_moment_when_the_host_sleeps() {
    let step = Duration::from_millis(20);
    for before in [0, 3] {
        let host = Threads::new(16);
        let small = |count: usize| (0..count).for_each(|_| host.small());
        small(before);
        // At rest: nothing is left to look after.
        host.pass(Duration::from_secs(3));
        small(before);
        let mut silent = connect(host.address);
        let mut body = connect(host.address);
        body.write_all(b"POST / HTTP/1.1\r\nContent-Length: 6\r\n\r\nabc")
            .unwrap();
        host.until(|table| {
            table.heads.len() == 2 && table.heads.iter().any(|head| head.bytes == b"abc")
        });
        for _ in 0..5 {
            small(before);
            host.pass(Duration::from_secs(1) - step);
        }
        assert_eq!(host.sockets.lock().heads.len(), 2);
        host.pass(step * 6);
        assert!(host.sockets.lock().heads.is_empty());
        for client in [&mut silent, &mut body] {
            let mut reply = String::new();
            client.read_to_string(&mut reply).unwrap();
            assert!(reply.starts_with("HTTP/1.1 408"));
        }
        // Their places are free again.
        assert!(host.sockets.lock().ips.is_empty());
    }
}

/// The last connection of an address ends, and the next one is let in at once.
#[test]
fn a_connection_that_waits_for_its_address_is_let_in_when_the_host_sleeps() {
    let host = Threads::new(1);
    host.small();
    let mut first = connect(host.address);
    first.write_all(b"GET /a HTTP/1.1\r\n\r\n").unwrap();
    let got = ready(&host.sockets, Duration::from_secs(60)).unwrap();
    let mut second = connect(host.address);
    second.write_all(b"GET /b HTTP/1.1\r\n\r\n").unwrap();
    host.until(|table| table.parked.len() == 1);
    host.pass(Duration::from_secs(4));
    assert_eq!(host.sockets.lock().parked.len(), 1);
    drop(got);
    // The clock stands still, so it did not wait any longer.
    let got = ready(&host.sockets, Duration::from_secs(60)).unwrap();
    assert!(got.head.contains("/b"));
    drop(got);
    let mut third = connect(host.address);
    third.write_all(b"GET /c HTTP/1.1\r\n").unwrap();
    let mut late = connect(host.address);
    late.write_all(b"GET /d HTTP/1.1\r\n\r\n").unwrap();
    host.until(|table| table.parked.len() == 1);
    // The third keeps the place for as long as the fourth may wait.
    host.pass(Duration::from_millis(4980));
    assert_eq!(host.sockets.lock().parked.len(), 1);
    host.pass(Duration::from_millis(60));
    host.until(|table| table.parked.is_empty());
}

/// A request that comes in pieces is read soon, although each worker finds
/// another one to run whenever it looks.
#[test]
fn a_busy_worker_wakes_the_host_for_a_request_in_pieces() {
    let sockets = Sockets::default();
    let (mut client, stream) = by_hand(&sockets);
    client.write_all(b"GET /slow HTTP/1.1\r\n").unwrap();
    arrived(&stream);
    sockets.lock().admit(stream, HERE);
    let busy = || sockets.lock().ready.push_back(waits("GET /"));
    // This one stands in for the host. It looks when somebody wakes it.
    let sleep = || {
        let inner = Arc::clone(&sockets.0);
        let host = std::thread::spawn(move || {
            let mut table = inner.lock();
            table.tick(true);
            table.dozes = Some(table.now);
            let wait = inner.wake.wait_timeout(table, Duration::from_secs(10));
            let (mut table, late) = wait.unwrap();
            table.dozes = None;
            !late.timed_out()
        });
        while sockets.lock().dozes.is_none() {
            std::thread::yield_now();
        }
        host
    };
    let host = sleep();
    sockets.lock().clock.advance(POLL_FRESH_FOR);
    busy();
    assert!(ready(&sockets, Duration::ZERO).is_some());
    assert!(host.join().unwrap());
    // It has just looked, so the next worker lets it rest.
    let host = sleep();
    assert!(!sockets.lock().overdue());
    sockets.lock().clock.advance(POLL_MIN);
    busy();
    assert!(ready(&sockets, Duration::ZERO).is_some());
    assert!(host.join().unwrap());
}

/// The next request that a worker gets, without waiting for one.
fn taken(sockets: &Sockets) -> String {
    ready(sockets, Duration::ZERO).map_or(String::new(), |got| got.head)
}

/// A request that comes in pieces is read by a worker between two whole ones,
/// so it waits for no thread to wake. No host thread runs here.
#[test]
fn a_worker_reads_a_request_in_pieces_between_whole_ones() {
    for (first, rest) in [
        ("GET /split HTTP/1.1\r\n", "\r\n"),
        ("POST /split HTTP/1.1\r\nContent-Length: 4\r\n\r\nab", "cd"),
    ] {
        let sockets = Sockets::default();
        let (mut client, stream) = by_hand(&sockets);
        client.write_all(first.as_bytes()).unwrap();
        arrived(&stream);
        sockets.lock().admit(stream, HERE);
        sockets.lock().clock.advance(POLL_FRESH_FOR);
        client.write_all(rest.as_bytes()).unwrap();
        arrived(&sockets.lock().heads[0].stream);
        sockets.lock().ready.push_back(waits("GET /whole"));
        assert_eq!(taken(&sockets), "GET /whole");
        // Whole ones keep coming. It goes before those that come after it.
        sockets.lock().ready.push_back(waits("GET /whole"));
        assert!(taken(&sockets).contains("/split"), "{first:?}");
    }
}

/// The rest of a large body is the host's to read, not a worker's.
#[test]
fn a_worker_leaves_a_large_body_to_the_host() {
    let sockets = Sockets::default();
    let (mut client, stream) = by_hand(&sockets);
    let head = format!(
        "POST /large HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
        PIECE + 1
    );
    client.write_all(head.as_bytes()).unwrap();
    arrived(&stream);
    sockets.lock().admit(stream, HERE);
    client.write_all(b"a").unwrap();
    arrived(&sockets.lock().heads[0].stream);
    sockets.lock().clock.advance(POLL_FRESH_FOR);
    assert_eq!(taken(&sockets), "");
    assert!(sockets.lock().heads[0].bytes.is_empty());
}

/// Workers look at those that are slow once in a while, not before each request.
#[test]
fn a_worker_looks_at_a_slow_request_once_in_a_while() {
    let sockets = Sockets::default();
    let (mut client, stream) = by_hand(&sockets);
    client.write_all(b"GET /slow HTTP/1.1\r\n").unwrap();
    arrived(&stream);
    sockets.lock().admit(stream, HERE);
    sockets.lock().clock.advance(POLL_FRESH_FOR);
    assert_eq!(taken(&sockets), "");
    client.write_all(b"\r\n").unwrap();
    arrived(&sockets.lock().heads[0].stream);
    assert_eq!(taken(&sockets), "");
    sockets.lock().clock.advance(POLL_FRESH);
    assert!(taken(&sockets).contains("/slow"));
}

/// A pause of the host is nobody's fault, also when a worker is first to look.
#[test]
fn a_worker_that_looks_after_a_pause_turns_no_slow_client_away() {
    let sockets = Sockets::default();
    let (mut client, stream) = by_hand(&sockets);
    client.write_all(b"GET /paused HTTP/1.1\r\n").unwrap();
    arrived(&stream);
    sockets.lock().admit(stream, HERE);
    client.write_all(b"\r\n").unwrap();
    arrived(&sockets.lock().heads[0].stream);
    sockets.lock().clock.advance(DEFAULT_HEAD * 3);
    assert!(taken(&sockets).contains("/paused"));
}

/// A flood of clients that only connect does not cost a wait for each of them.
#[test]
fn a_silent_client_is_not_waited_for_right_after_another() {
    let sockets = Sockets::default();
    let (mut client, stream) = by_hand(&sockets);
    let (start, mut silent) = (Instant::now(), None);
    assert!(follows(&stream, start, &mut silent));
    assert!(!follows(&stream, start + HASTY / 2, &mut silent));
    assert!(follows(&stream, start + HASTY, &mut silent));
    // One that speaks ends it at once.
    client.write_all(b"GET /").unwrap();
    arrived(&stream);
    assert!(follows(&stream, start + 2 * HASTY, &mut silent));
    assert!(follows(&stream, start + 2 * HASTY, &mut silent));
}

#[test]
fn a_kept_connection_with_an_unread_request_is_not_idle() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client = connect(listener.local_addr().unwrap());
    let (server, peer) = listener.accept().unwrap();
    server.set_nonblocking(true).unwrap();
    let watch = server.try_clone().unwrap();
    let sockets = Sockets::default();
    let mut table = sockets.lock();
    let kept = Kept {
        count: 1,
        born: table.now,
        peer: peer.ip(),
    };
    table.wait_for_head(server, peer.ip(), Some(kept));
    // It arrives after the last look at the connection.
    client.write_all(b"GET").unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    while watch.peek(&mut [0]).is_err() {
        assert!(Instant::now() < until);
        std::thread::yield_now();
    }
    assert!(!table.drop_idle(Some(peer.ip())));
    // Once nothing waits to be read, it gives way.
    assert_eq!((&watch).read(&mut [0; 8]).unwrap(), 3);
    assert!(table.drop_idle(Some(peer.ip())));
}
