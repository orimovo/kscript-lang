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
