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
        "Transfer-Encoding: chunked",
        "Expect: 100-continue\r\nContent-Length: 6",
    ] {
        let mut stream = connect(address);
        write!(stream, "POST / HTTP/1.1\r\n{head}\r\n\r\n").unwrap();
        let got = ready(&sockets, Duration::from_secs(2)).expect(head);
        assert_eq!(got.remainder, b"");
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
        stream: got.stream,
        claim: got.claim,
        bytes: body.to_vec(),
        rest: None,
    }
}

#[test]
fn a_reply_is_sent_without_a_worker_and_keeps_its_place_until_then() {
    let (sockets, address) = serve(16, 5);
    let (mut client, got) = asked(&sockets, address);
    let body = vec![b'x'; 4 << 20];
    assert!(sockets.reply(unsent(got, &body)).is_none());
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(sockets.lock().ips.len(), 1);
    let mut read = Vec::new();
    client.read_to_end(&mut read).unwrap();
    assert!(read == body);
    std::thread::sleep(Duration::from_millis(100));
    assert!(sockets.lock().ips.is_empty());
    assert!(sockets.lock().replies.is_empty());
}

#[test]
fn a_client_that_reads_nothing_gives_way_when_there_is_no_room() {
    let (sockets, address) = serve(16, 5);
    sockets.lock().limits.share = 6 << 20;
    let (_first, got) = asked(&sockets, address);
    let body = vec![b'x'; 4 << 20];
    let started = Instant::now();
    assert!(sockets.reply(unsent(got, &body)).is_none());
    let (_second, got) = asked(&sockets, address);
    let mut back = sockets.reply(unsent(got, &body));
    assert!(back.is_some());
    while let Some(unsent) = back {
        assert!(started.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(20));
        back = sockets.reply(unsent);
    }
    assert!(started.elapsed() > Duration::from_millis(500));
    assert_eq!(sockets.lock().replies.len(), 1);
    assert_eq!(sockets.lock().ips.values().sum::<usize>(), 1);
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

#[test]
fn a_client_does_not_pay_for_time_the_host_did_not_read() {
    let (sockets, address) = serve(16, 5);
    sockets.lock().limits.share = 100_000;
    let clients: Vec<_> = (0..12)
        .map(|_| std::thread::spawn(move || post(address, 300_000, 0)))
        .collect();
    // Workers are slow, so most wait far longer than a silent client may.
    for _ in 0..clients.len() {
        let got = ready(&sockets, Duration::from_secs(3)).expect("a whole request");
        assert_eq!(got.remainder.len(), 300_000);
        std::thread::sleep(Duration::from_millis(500));
    }
    for client in clients {
        client.join().unwrap();
    }
}
