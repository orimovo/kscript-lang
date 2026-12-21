//! Request heads over a real listener: the host thread reads them, so a
//! connection that stalls takes no worker with it.
use super::*;
use std::net::TcpListener;

fn serve(per_ip: u64, head: u64) -> (Sockets, std::net::SocketAddr) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let sockets = Sockets::default();
    sockets.configure(None, Some(head), Some(per_ip));
    sockets.attach(&listener, true).unwrap();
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
    match sockets.next(wait) {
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
fn one_address_cannot_hold_every_pending_connection() {
    let (sockets, address) = serve(3, 5);
    let held: Vec<TcpStream> = (0..3).map(|_| connect(address)).collect();
    // Give the host thread time to take them.
    std::thread::sleep(Duration::from_millis(100));
    let mut fourth = connect(address);
    let mut reply = String::new();
    fourth.read_to_string(&mut reply).unwrap();
    assert!(reply.starts_with("HTTP/1.1 503"));
    drop(held);
    // Closed connections free their places.
    std::thread::sleep(Duration::from_millis(100));
    assert!(sockets.lock().heads.is_empty());
    assert!(sockets.lock().ips.is_empty());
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
fn a_connection_that_was_handed_to_a_worker_stops_counting_as_pending() {
    let (sockets, address) = serve(1, 5);
    let mut first = connect(address);
    first.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    let got = ready(&sockets, Duration::from_secs(2)).unwrap();
    assert!(sockets.lock().ips.is_empty());
    // The worker holds it, so the same address may open another.
    let mut second = connect(address);
    second.write_all(b"GET /b HTTP/1.1\r\n\r\n").unwrap();
    assert!(
        ready(&sockets, Duration::from_secs(2))
            .unwrap()
            .head
            .contains("/b")
    );
    drop(got);
}
