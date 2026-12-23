//! Small message limits, and what a closing socket still does.
use super::{client::Host, *};
use std::net::Ipv4Addr;

#[test]
fn control_frames_fit_under_the_smallest_message_limit() {
    let host = Host::new();
    let mut client = host.open(&[("maxMessage", Val::Int(1))]).unwrap();
    let payload = [7u8; 125];
    client.send_raw(&masked(true, 9, &payload));
    assert_eq!(client.frame(), Some((10, payload.to_vec())));
    let mut close = NORMAL.to_be_bytes().to_vec();
    close.resize(125, b'a');
    client.send_raw(&masked(true, 8, &close));
    assert_eq!(client.expect_close(), NORMAL);
}

#[test]
fn an_app_close_drops_the_messages_no_worker_has() {
    for how in ["close", "closeAll", "replace"] {
        let host = Host::new();
        let named = [
            ("binary", Val::Bool(true)),
            ("name", Val::Str("one".into())),
            (
                "labels",
                Val::List(Shared::new(vec![Val::Str("all".into())])),
            ),
        ];
        let mut client = host.open(&named).unwrap();
        client.send_text("first");
        client.send_binary(b"second");
        assert!(host.sockets.lock().queued > 0, "{how}");
        let request = match how {
            "close" => vec![("socket", Val::Int(client.id as i64))],
            "closeAll" => vec![("label", Val::Str("all".into()))],
            _ => Vec::new(),
        };
        if how == "replace" {
            let mut pairs = named.to_vec();
            pairs.push(("replace", Val::Bool(true)));
            host.open(&pairs).unwrap();
        } else {
            host.sockets.act(how, &options(&request)).unwrap();
        }
        assert_eq!(host.sockets.lock().queued, 0, "{how}");
        let code = if how == "replace" { POLICY } else { NORMAL };
        assert_eq!(host.events(), [format!("close:{code}")], "{how}");
    }
}

#[test]
fn a_peer_close_keeps_the_messages_before_it() {
    let host = Host::new();
    let mut client = host.open(&[]).unwrap();
    client.send_text("first");
    client.send_close(NORMAL);
    assert_eq!(
        host.events(),
        ["message:first".to_owned(), format!("close:{NORMAL}")]
    );
}

/// The system takes one byte on every pass, so the socket never counts as slow.
#[derive(Default)]
struct Sips(bool, Arc<std::sync::atomic::AtomicBool>);
impl Transport for Sips {
    fn pull(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::WouldBlock.into())
    }
    fn push(&mut self, _: &[u8]) -> io::Result<usize> {
        self.0 = !self.0;
        if self.0 {
            Ok(1)
        } else {
            Err(io::ErrorKind::WouldBlock.into())
        }
    }
    fn close(&mut self) {
        self.1.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[test]
fn a_closing_socket_with_unsent_bytes_is_dropped_in_time() {
    let host = Host::new();
    let link = Sips::default();
    let closed = Arc::clone(&link.1);
    let result = host
        .sockets
        .register(
            Box::new(link),
            Ipv4Addr::LOCALHOST.into(),
            Vec::new(),
            &request(""),
            &options(&[]),
        )
        .unwrap();
    let id = handle(&result).unwrap();
    let text = Val::Str("a".repeat(4096).into());
    let send = [("socket", Val::Int(id)), ("text", text)];
    host.sockets.act("send", &options(&send)).unwrap();
    let close = [("socket", Val::Int(id))];
    host.sockets.act("close", &options(&close)).unwrap();
    let gone = || closed.load(std::sync::atomic::Ordering::Relaxed);
    let mut waited = Duration::ZERO;
    while !gone() && waited <= CLOSE_LIMIT {
        host.advance(PASS);
        waited += PASS;
        assert!(gone() || waited <= CLOSE_LIMIT, "still open");
    }
    assert!(gone() && waited >= CLOSE_LIMIT);
    assert_eq!(host.sockets.lock().out_total, 0);
}
