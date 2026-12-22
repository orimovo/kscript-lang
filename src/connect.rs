// One outbound connection to the exact numeric destination granted by the host.
use crate::{
    system::{read_text, send},
    values::{MAX_BYTES, Val},
};
use std::{
    io::ErrorKind,
    net::{IpAddr, Shutdown, SocketAddr, TcpStream},
    time::Instant,
};

pub fn grant(value: &str) -> Result<SocketAddr, &'static str> {
    let addr: SocketAddr = value.parse().map_err(|_| "KS_GRANT")?;
    let private = match addr.ip() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local(),
    };
    if !private || addr.port() == 0 || value.contains('%') {
        return Err("KS_GRANT");
    }
    Ok(addr)
}

/// Sends one Redis command that only reads, by exact name and operand count,
/// and returns the raw reply. The host writes the request itself, so no
/// operand can add a second command. Reading the reply is the library's work.
pub fn read(addr: SocketAddr, args: &Val, deadline: Instant) -> Result<Val, &'static str> {
    let Val::List(args) = args else {
        return Err("KS_TYPE");
    };
    let mut fields = Vec::new();
    for value in args.iter() {
        let Val::Str(text) = value else {
            return Err("KS_TYPE");
        };
        fields.push(&**text);
    }
    if !matches!(fields[..], ["PING"] | ["GET" | "EXISTS", _]) {
        return Err("KS_READ_ONLY");
    }
    // RESP2: a count, then each field behind its length in bytes.
    let mut data = format!("*{}\r\n", fields.len());
    for text in fields {
        data.push_str(&format!("${}\r\n{text}\r\n", text.len()));
    }
    // The server closes after QUIT, which ends the reply.
    data.push_str("*1\r\n$4\r\nQUIT\r\n");
    exchange(addr, &data, "", deadline)
}

pub fn exchange(
    addr: SocketAddr,
    data: &str,
    delimiter: &str,
    deadline: Instant,
) -> Result<Val, &'static str> {
    if data.len() > MAX_BYTES || delimiter.len() > 64 {
        return Err("KS_VALUE_LIMIT");
    }
    let timeout = deadline.saturating_duration_since(Instant::now());
    if timeout.is_zero() {
        return Err("KS_TIMEOUT");
    }
    let socket = TcpStream::connect_timeout(&addr, timeout).map_err(|err| {
        if err.kind() == ErrorKind::TimedOut || Instant::now() >= deadline {
            "KS_TIMEOUT"
        } else {
            "KS_IO"
        }
    })?;
    // This protocol half-closes our writer before draining the peer to EOF.
    // Avoid changing socket options while a half-closed stream is draining.
    socket.set_nonblocking(true).map_err(|_| "KS_IO")?;
    send(&socket, data.as_bytes(), deadline)?;
    socket.shutdown(Shutdown::Write).map_err(|_| "KS_IO")?;
    let end = (!delimiter.is_empty()).then_some(delimiter.as_bytes());
    read_text(socket, end, deadline).map(|(text, _)| text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
        time::Duration,
    };

    #[test]
    fn only_concrete_private_or_loopback_addresses_can_be_granted() {
        for endpoint in [
            "127.0.0.1:1",
            "10.0.0.1:6379",
            "172.31.2.1:8080",
            "192.168.1.2:65535",
            "[::1]:80",
            "[fd00::1]:6379",
        ] {
            assert_eq!(grant(endpoint), Ok(endpoint.parse().unwrap()));
        }
        for endpoint in [
            "localhost:80",
            "127.0.0.1",
            "127.0.0.1:0",
            "127.0.0.1:65536",
            "0.0.0.0:80",
            "192.0.2.3:80",
            "172.32.0.1:80",
            "169.254.1.2:6379",
            "224.1.2.3:80",
            "255.255.255.255:80",
            "[::]:80",
            "[::ffff:192.0.2.1]:80",
            "[fd00::1%1]:80",
            "[fe80::1]:80",
            "[2001:db8::1]:80",
        ] {
            assert_eq!(grant(endpoint), Err("KS_GRANT"), "{endpoint}");
        }
    }

    fn list(all: &[&str]) -> Val {
        let all = all.iter().map(|text| Val::Str((*text).into())).collect();
        Val::List(crate::gc::Shared::new(all))
    }

    // Nothing may connect, so the listener must have seen nobody.
    #[test]
    fn only_a_listed_redis_read_connects() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        for other in [
            &[][..],
            &[""],
            &["GET"],
            &["GET", "a", "b"],
            &["PING", "a"],
            &["EXISTS"],
            &["EXISTS", "a", "b"],
            &["get", "a"],
            &["GET ", "a"],
            &[" GET", "a"],
            &["GET\0", "a"],
            &["GET\r\n$1\r\na\r\n*2\r\n$3\r\nDEL", "a"],
            &["GET a"],
            &["QUIT"],
            &["SET", "a", "b"],
            &["DEL", "a"],
            &["GETDEL", "a"],
            &["GETEX", "a"],
            &["GETSET", "a", "b"],
            &["INCR", "a"],
            &["EVAL", "return 1", "0"],
            &["FLUSHALL"],
            &["MULTI"],
        ] {
            let result = read(addr, &list(other), deadline);
            assert_eq!(result, Err("KS_READ_ONLY"), "{other:?}");
        }
        let mixed = crate::gc::Shared::new(vec![Val::Str("GET".into()), Val::Null]);
        for other in [Val::Null, Val::Str("PING".into()), Val::List(mixed)] {
            assert_eq!(read(addr, &other, deadline), Err("KS_TYPE"));
        }
        let long = "x".repeat(MAX_BYTES);
        let result = read(addr, &list(&["GET", &long]), deadline);
        assert_eq!(result, Err("KS_VALUE_LIMIT"));
        let now = Instant::now();
        assert_eq!(read(addr, &list(&["PING"]), now), Err("KS_TIMEOUT"));
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    }

    #[test]
    fn a_redis_operand_stays_one_field_of_one_command() {
        let key = "é\r\n*3\r\n$3\r\nSET\r\n$1\r\na\r\n$1\r\nb\r\n";
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let peer = thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut text = String::new();
            client.read_to_string(&mut text).unwrap();
            client.write_all(b"$-1\r\n+OK\r\n").unwrap();
            text
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let reply = read(addr, &list(&["GET", key]), deadline);
        // The reply comes back as it was sent, for the library to check.
        assert_eq!(reply, Ok(Val::Str("$-1\r\n+OK\r\n".into())));
        let size = key.len();
        let sent = format!("*2\r\n$3\r\nGET\r\n${size}\r\n{key}\r\n*1\r\n$4\r\nQUIT\r\n");
        assert_eq!(peer.join().unwrap(), sent);
    }

    #[test]
    fn a_redis_read_past_its_deadline_closes_its_connection_and_is_not_sent_again() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (done, returned) = std::sync::mpsc::channel();
        let peer = thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut bytes = Vec::new();
            client.read_to_end(&mut bytes).unwrap();
            // Answer only once the caller has given up.
            returned.recv().unwrap();
            // A closed peer refuses one of the first writes with a reset.
            let refused = (0..500).any(|_| {
                thread::sleep(Duration::from_millis(1));
                client.write_all(b".").is_err()
            });
            listener.set_nonblocking(true).unwrap();
            (refused, listener.accept().unwrap_err().kind())
        });
        let deadline = Instant::now() + Duration::from_millis(100);
        let result = read(addr, &list(&["GET", "a"]), deadline);
        done.send(()).unwrap();
        assert_eq!(result, Err("KS_TIMEOUT"));
        assert_eq!(peer.join().unwrap(), (true, ErrorKind::WouldBlock));
    }

    #[test]
    fn limits_apply_before_connect_and_partial_reads_do_not_renew_the_budget() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let now = Instant::now();
        assert_eq!(exchange(addr, "x", "", now), Err("KS_TIMEOUT"));
        let too_long = "é".repeat(MAX_BYTES / 2 + 1);
        assert_eq!(exchange(addr, &too_long, "", now), Err("KS_VALUE_LIMIT"));
        listener.set_nonblocking(true).unwrap();
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);

        // Keep writing partial frames for longer than the caller's deadline.
        listener.set_nonblocking(false).unwrap();
        let peer = thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut bytes = Vec::new();
            client.read_to_end(&mut bytes).unwrap();
            assert_eq!(bytes, b"hello");
            for _ in 0..50 {
                if client.write_all(b".").is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        });
        let deadline = Instant::now() + Duration::from_millis(150);
        assert_eq!(exchange(addr, "hello", "\n", deadline), Err("KS_TIMEOUT"));
        peer.join().unwrap();
    }
}
