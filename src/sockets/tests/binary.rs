//! Binary messages (plan step 26): off unless asked, and every limit counts
//! raw bytes.
use super::{client::Host, *};

fn all_values() -> Vec<u8> {
    (0..32 * 1024).map(|i| (i % 256) as u8).collect()
}

fn binary(max: i64) -> Vec<(&'static str, Val)> {
    vec![("binary", Val::Bool(true)), ("maxMessage", Val::Int(max))]
}

fn send(host: &Host, id: u64, pairs: &[(&'static str, Val)]) -> Checked<Val> {
    let mut all = vec![("socket", Val::Int(id as i64))];
    all.extend_from_slice(pairs);
    host.sockets.act("send", &options(&all))
}

fn next_message(host: &Host) -> (String, Val) {
    host.pump();
    let (id, Val::Map(event)) = host.sockets.event().expect("an event") else {
        panic!("not a map")
    };
    host.sockets.release(id);
    let field = if event.contains_key("bytes") {
        assert!(!event.contains_key("data"));
        "bytes"
    } else {
        "data"
    };
    (field.to_owned(), event[field].clone())
}

#[test]
fn every_byte_value_arrives_and_leaves_unchanged() {
    let host = Host::new();
    let mut client = host.open(&binary(32 * 1024)).unwrap();
    let body = all_values();
    client.send_binary(&body);
    let (field, value) = next_message(&host);
    assert_eq!(field, "bytes");
    assert_eq!(value, Val::Bytes(body.as_slice().into()));
    assert_eq!(
        send(&host, client.id, &[("bytes", value)]),
        Ok(Val::Bool(true))
    );
    assert_eq!(client.expect_binary(), body);
    // Text still works on the same socket.
    client.send_text("hi");
    assert_eq!(next_message(&host), ("data".into(), Val::Str("hi".into())));
}

#[test]
fn a_socket_that_did_not_ask_closes_1003_and_takes_no_bytes() {
    let host = Host::new();
    let mut client = host.open(&[]).unwrap();
    let data = Val::Bytes([0u8, 255].as_slice().into());
    assert_eq!(send(&host, client.id, &[("bytes", data)]), Err(ARGUMENT));
    client.expect_quiet();
    client.send_binary(b"x");
    assert_eq!(client.expect_close(), UNSUPPORTED);
    assert_eq!(host.events(), [format!("close:{UNSUPPORTED}")]);
}

#[test]
fn the_message_limit_counts_raw_bytes_across_fragments() {
    let host = Host::new();
    let mut client = host.open(&binary(100)).unwrap();
    client.send_raw(&masked(false, 2, &[0xff; 60]));
    client.send_raw(&masked(true, 9, b""));
    client.send_raw(&masked(true, 0, &[0x00; 40]));
    let (field, value) = next_message(&host);
    let mut want = vec![0xff; 60];
    want.extend([0; 40]);
    assert_eq!((field.as_str(), value), ("bytes", Val::Bytes(want.into())));
    assert_eq!(client.frame().map(|f| f.0), Some(10));

    client.send_raw(&masked(false, 2, &[1; 60]));
    client.send_raw(&masked(true, 0, &[1; 41]));
    assert_eq!(client.expect_close(), TOO_BIG);

    let mut client = host.open(&binary(100)).unwrap();
    client.send_binary(&[1; 101]);
    assert_eq!(client.expect_close(), TOO_BIG);
}

#[test]
fn a_new_message_inside_a_fragmented_one_is_a_protocol_error() {
    let host = Host::new();
    for (first, second) in [(2, 2), (2, 1), (1, 2)] {
        let mut client = host.open(&binary(100)).unwrap();
        client.send_raw(&masked(false, first, b"a"));
        client.send_raw(&masked(true, second, b"b"));
        assert_eq!(client.expect_close(), PROTOCOL);
        host.events();
    }
}

#[test]
fn queued_binary_messages_are_bounded_and_released() {
    let host = Host::new();
    let mut client = host.open(&binary(1024)).unwrap();
    for _ in 0..MAX_PENDING + 4 {
        client.send_binary(&[7; 1024]);
    }
    assert_eq!(host.sockets.lock().queued, MAX_PENDING * 1024);
    // A failed upgrading request drops them and gives the space back.
    host.sockets.fail(client.id);
    assert_eq!(host.sockets.lock().queued, 0);
}

#[test]
fn the_send_queue_counts_bytes() {
    let host = Host::new();
    let client = host.open(&binary(1024)).unwrap();
    let full = Val::Bytes(vec![0; MAX_MESSAGE].into());
    let over = Val::Bytes(vec![0; MAX_MESSAGE + 1].into());
    assert_eq!(send(&host, client.id, &[("bytes", over)]), Err(LIMIT));
    let pair = [("bytes", full)];
    assert_eq!(send(&host, client.id, &pair), Ok(Val::Bool(true)));
    // Two full messages and their headers pass the 2 MiB socket limit.
    assert_eq!(send(&host, client.id, &pair), Err(LIMIT));
}

#[test]
fn send_takes_exactly_one_payload_of_the_right_type() {
    let host = Host::new();
    let client = host.open(&binary(100)).unwrap();
    let bytes = Val::Bytes(b"a".as_slice().into());
    let text = Val::Str("a".into());
    let both = [("text", text.clone()), ("bytes", bytes.clone())];
    assert_eq!(send(&host, client.id, &both), Err(ARGUMENT));
    assert_eq!(send(&host, client.id, &[("text", bytes)]), Err("KS_TYPE"));
    assert_eq!(send(&host, client.id, &[("bytes", text)]), Err("KS_TYPE"));
    assert_eq!(send(&host, client.id, &[]), Err("KS_TYPE"));
    let bad = host.sockets.register(
        Box::new(NoDelivery),
        std::net::Ipv4Addr::LOCALHOST.into(),
        Vec::new(),
        &request(""),
        &options(&[("binary", Val::Int(1))]),
    );
    assert_eq!(bad, Err("KS_TYPE"));
}

struct NoDelivery;
impl Transport for NoDelivery {
    fn pull(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::WouldBlock.into())
    }
    fn push(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }
    fn close(&mut self) {}
}
