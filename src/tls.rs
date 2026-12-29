//! HTTPS for `kscript serve`. A front takes TLS on the address that was asked
//! for and passes each connection to the server on a loopback port of its own,
//! which it tells the address and scheme of the visitor as a proxy does. It is
//! in the developer CLI only.
use rustls::{
    ServerConfig, ServerConnection,
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// What the server behind the front is told.
pub(crate) struct Front {
    pub secret: String,
    pub public: bool,
}

/// Connections of one address at once, as the server counts them.
const EACH: usize = 16;
const HEAD: usize = 64 * 1024;
const MOST: usize = 256;
const HANDSHAKE: Duration = Duration::from_secs(10);
const IDLE: Duration = Duration::from_secs(3600);
const FLAGS: &str = "Use --https, with --tls-cert FILE and --tls-key FILE for your own certificate";

struct Asked {
    cert: Option<String>,
    key: Option<String>,
    redirect: Option<u16>,
    listen: SocketAddr,
    public: bool,
    https: bool,
}

/// Takes the flags of HTTPS out of those of `serve`. Without any, nothing
/// changes. With them the server listens on a loopback port behind the front,
/// which this returns.
pub(crate) fn start(
    flags: &mut Vec<String>,
    developing: bool,
    dotenv: crate::tls_key::Dotenv,
) -> Result<Option<Front>, String> {
    const OWN: [&str; 4] = ["--https", "--tls-cert", "--tls-key", "--redirect-http"];
    if !flags.iter().any(|flag| OWN.contains(&flag.as_str())) {
        return Ok(None);
    }
    let asked = read(flags)?;
    if !asked.https {
        return Err(FLAGS.into());
    }
    let (certs, key) = match (&asked.cert, &asked.key) {
        (Some(cert), Some(key)) => load(Path::new(cert), Path::new(key), dotenv)?,
        (None, None) if developing => development(asked.listen.ip())?,
        (None, None) => return Err("The development certificate is for development".into()),
        _ => return Err(FLAGS.into()),
    };
    #[expect(deprecated, reason = "ring builds everywhere and is small")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    // What the front sends and nobody else on this computer knows.
    let mut random = [0; 24];
    provider
        .secure_random
        .fill(&mut random)
        .map_err(|_| "No random bytes for the front")?;
    let secret: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| format!("The certificate and key do not fit: {e}"))?;
    let listener = TcpListener::bind(asked.listen)
        .map_err(|e| format!("Cannot listen on {}: {e}", asked.listen))?;
    let at = listener.local_addr().map_err(|e| e.to_string())?;
    // The server takes this port again at once.
    let inner = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|free| free.local_addr())
        .map_err(|e| e.to_string())?;
    flags.extend([
        "--port".into(),
        inner.port().to_string(),
        "--trust-proxy".into(),
        "127.0.0.1".into(),
    ]);
    if let Some(port) = asked.redirect {
        redirect(SocketAddr::new(asked.listen.ip(), port), at.port())?;
    }
    let config = Arc::new(config);
    let said: Arc<str> = format!("X-Proxy-Secret: {secret}\r\n").into();
    accept(listener, move |client| pass(client, &config, inner, &said));
    let shown = match at.ip() {
        ip if ip.is_unspecified() => SocketAddr::new(local(), at.port()),
        _ => at,
    };
    crate::runtime::report(format_args!("Serving https://{shown}/"));
    Ok(Some(Front {
        secret,
        public: asked.public,
    }))
}

fn read(flags: &mut Vec<String>) -> Result<Asked, String> {
    let mut asked = Asked {
        cert: None,
        key: None,
        redirect: None,
        listen: SocketAddr::from((Ipv4Addr::LOCALHOST, 8000)),
        public: false,
        https: false,
    };
    let mut kept = vec![];
    let (mut port_given, mut address) = (false, None);
    let mut args = std::mem::take(flags).into_iter();
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--https" => asked.https = true,
            "--tls-cert" => asked.cert = Some(value()?),
            "--tls-key" => asked.key = Some(value()?),
            "--redirect-http" => asked.redirect = Some(port(&value()?)?),
            "--port" if !port_given && address.is_none() => {
                port_given = true;
                asked.listen.set_port(port(&value()?)?);
            }
            "--listen" | "--listen-public" if !port_given && address.is_none() => {
                asked.public = flag == "--listen-public";
                address = Some(crate::system::listen_address(&flag, &value()?)?);
            }
            "--port" | "--listen" | "--listen-public" => return Err("Choose one listener".into()),
            "--trust-proxy" => {
                return Err("HTTPS here and a proxy in front do not go together".into());
            }
            _ => kept.push(flag),
        }
    }
    *flags = kept;
    asked.listen = address.unwrap_or(asked.listen);
    // `--tls-cert` alone asks for HTTPS too.
    asked.https |= asked.cert.is_some();
    Ok(asked)
}

fn port(text: &str) -> Result<u16, String> {
    text.parse().map_err(|_| "Give a port as a number".into())
}

type Pair = (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>);

fn load(cert: &Path, key: &Path, dotenv: crate::tls_key::Dotenv) -> Result<Pair, String> {
    let certs = CertificateDer::pem_file_iter(cert)
        .and_then(|all| all.collect::<Result<Vec<_>, _>>())
        .map_err(|_| "--tls-cert is not a PEM certificate that can be read")?;
    Ok((certs, crate::tls_key::read(key, dotenv)?))
}

/// The address of this computer in its network. No packet is sent.
fn local() -> IpAddr {
    UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|socket| {
            socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
            socket.local_addr()
        })
        .map_or(IpAddr::V4(Ipv4Addr::LOCALHOST), |at| at.ip())
}

/// A certificate of its own for this computer, kept so that a browser that was
/// told to trust it goes on doing so.
fn development(listen: IpAddr) -> Result<Pair, String> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .ok_or("No home folder for the development certificate")?;
    let folder = PathBuf::from(home).join(".kscript").join("tls");
    let mut names = vec!["localhost".to_owned(), "127.0.0.1".into(), "::1".into()];
    let other = if listen.is_unspecified() {
        local()
    } else {
        listen
    };
    if !other.is_loopback() {
        names.push(other.to_string());
    }
    // One for each address of this computer that it names.
    let file = names
        .get(3)
        .map_or("localhost".into(), |n| n.replace(':', "-"));
    let cert = folder.join(format!("dev-{file}.pem"));
    let key = cert.with_extension("key");
    // A year, well inside what a certificate here lasts.
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    std::fs::set_permissions(&folder, std::os::unix::fs::PermissionsExt::from_mode(0o700))
        .map_err(|e| e.to_string())?;
    let fresh = |path: &Path| {
        let age = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        age.is_some_and(|at| at.elapsed().is_ok_and(|age| age.as_secs() < 365 * 86400))
    };
    if !fresh(&cert) || !key.is_file() {
        let fail = |e: rcgen::Error| e.to_string();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let year = 1970 + (now.as_secs() / 31_556_952) as i32;
        let mut params = rcgen::CertificateParams::new(names).map_err(fail)?;
        params.not_before = rcgen::date_time_ymd(year, 1, 1);
        params.not_after = rcgen::date_time_ymd(year + 2, 1, 1);
        let pair = rcgen::KeyPair::generate().map_err(fail)?;
        let made = params.self_signed(&pair).map_err(fail)?;
        std::fs::write(&cert, made.pem()).map_err(|e| e.to_string())?;
        private(&key, &pair.serialize_pem()).map_err(|e| e.to_string())?;
    }
    crate::runtime::report(format_args!(
        "A browser warns about this development certificate until you trust {}",
        cert.display()
    ));
    // Made above, without a password.
    load(&cert, &key, &|_| Ok(()))
}

/// Writes a file that only its owner reads.
fn private(path: &Path, text: &str) -> io::Result<()> {
    let _ = std::fs::remove_file(path);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(text.as_bytes())
}

/// Each connection on a thread of its own, at most [`MOST`] at once and
/// [`EACH`] of one address. Only this computer's own are not counted.
fn accept(listener: TcpListener, each: impl Fn(TcpStream) + Send + Sync + 'static) {
    let each = Arc::new(each);
    let open = Arc::new(Mutex::new((0_usize, BTreeMap::<IpAddr, usize>::new())));
    thread::spawn(move || {
        loop {
            let client = crate::process::accept_next(&listener);
            let Ok((client, peer)) = client.and_then(|(client, _)| {
                let peer = client.peer_addr()?.ip();
                Ok((client, crate::proxy::network(peer)))
            }) else {
                thread::sleep(Duration::from_millis(50));
                continue;
            };
            // The /64 of `::1` is `::`.
            let here = peer.is_loopback() || peer == IpAddr::V6(Ipv6Addr::UNSPECIFIED);
            {
                let mut open = locked(&open);
                let held = open.1.get(&peer).copied().unwrap_or(0);
                if open.0 >= MOST || !here && held >= EACH {
                    continue;
                }
                open.0 += 1;
                *open.1.entry(peer).or_default() += 1;
            }
            let (each, open) = (each.clone(), open.clone());
            thread::spawn(move || {
                each(client);
                let mut open = locked(&open);
                open.0 -= 1;
                if let Some(held) = open.1.get_mut(&peer) {
                    *held -= 1;
                    if *held == 0 {
                        open.1.remove(&peer);
                    }
                }
            });
        }
    });
}

fn locked<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Gives the next read what is left until `end`, so that a client which sends
/// a byte at a time gets no longer than one that sends all at once.
fn within(client: &TcpStream, end: Option<Instant>) -> io::Result<()> {
    let Some(end) = end else { return Ok(()) };
    let left = end.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    client.set_read_timeout(Some(left))
}

fn flush(tls: &mut ServerConnection, mut to: &TcpStream) -> io::Result<()> {
    while tls.wants_write() {
        tls.write_tls(&mut to)?;
    }
    Ok(())
}

/// What the client sent, decrypted. Nothing means that it has finished.
fn receive(
    tls: &Mutex<ServerConnection>,
    mut client: &TcpStream,
    end: Option<Instant>,
) -> io::Result<Vec<u8>> {
    let mut raw = [0; 16 * 1024];
    loop {
        within(client, end)?;
        let read = client.read(&mut raw)?;
        if read == 0 {
            return Ok(vec![]);
        }
        let mut plain = vec![];
        let mut given = &raw[..read];
        let mut tls = locked(tls);
        while !given.is_empty() {
            tls.read_tls(&mut given)?;
            let state = tls.process_new_packets().map_err(io::Error::other)?;
            let start = plain.len();
            plain.resize(start + state.plaintext_bytes_to_read(), 0);
            tls.reader().read_exact(&mut plain[start..])?;
        }
        flush(&mut tls, client)?;
        if !plain.is_empty() {
            return Ok(plain);
        }
    }
}

/// The head of the request as the server is to see it: without what a client
/// says of who it is, and with what the front knows.
fn head(head: &[u8], visitor: IpAddr, secret: &str) -> Option<Vec<u8>> {
    // A line feed of its own could hide a line from this reading.
    let bare = head.iter().enumerate().any(|(at, &byte)| {
        byte == b'\n' && (at == 0 || head[at - 1] != b'\r')
            || byte == b'\r' && head.get(at + 1) != Some(&b'\n')
    });
    if bare {
        return None;
    }
    let mut out = Vec::with_capacity(head.len() + 80);
    for (at, line) in head.split_inclusive(|&b| b == b'\n').enumerate() {
        let name = line.split(|&b| b == b':').next().unwrap_or_default();
        let name = name.to_ascii_lowercase();
        let name = name.trim_ascii();
        let own =
            name.starts_with(b"x-forwarded-") || name == b"forwarded" || name == b"x-proxy-secret";
        if at > 0 && own {
            continue;
        }
        out.extend_from_slice(line);
        if at == 0 {
            let said = format!("X-Forwarded-For: {visitor}\r\nX-Forwarded-Proto: https\r\n");
            out.extend_from_slice(said.as_bytes());
            out.extend_from_slice(secret.as_bytes());
        }
    }
    Some(out)
}

fn pass(client: TcpStream, config: &Arc<ServerConfig>, inner: SocketAddr, secret: &str) {
    let _ = serve(&client, config, inner, secret);
    let _ = client.shutdown(Shutdown::Both);
}

fn serve(
    client: &TcpStream,
    config: &Arc<ServerConfig>,
    inner: SocketAddr,
    secret: &str,
) -> io::Result<()> {
    // One time for the handshake and the whole head.
    let deadline = Some(Instant::now() + HANDSHAKE);
    client.set_write_timeout(Some(HANDSHAKE))?;
    let visitor = client.peer_addr()?.ip().to_canonical();
    let tls = Arc::new(Mutex::new(
        ServerConnection::new(config.clone()).map_err(io::Error::other)?,
    ));
    let mut got = vec![];
    let end = loop {
        if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        let more = receive(&tls, client, deadline)?;
        if more.is_empty() || got.len() + more.len() > HEAD {
            return Ok(());
        }
        got.extend(more);
    };
    let Some(mut sent) = head(&got[..end], visitor, secret) else {
        return Ok(());
    };
    sent.extend_from_slice(&got[end..]);
    let server = TcpStream::connect(inner)?;
    (&server).write_all(&sent)?;
    client.set_read_timeout(Some(IDLE))?;
    let (up, from, state) = (server.try_clone()?, client.try_clone()?, tls.clone());
    thread::spawn(move || {
        while let Ok(more) = receive(&state, &from, None) {
            if more.is_empty() || (&up).write_all(&more).is_err() {
                break;
            }
        }
        let _ = up.shutdown(Shutdown::Write);
    });
    let mut piece = [0; 16 * 1024];
    loop {
        let read = (&server).read(&mut piece)?;
        let mut tls = locked(&tls);
        if read == 0 {
            tls.send_close_notify();
            return flush(&mut tls, client);
        }
        let mut given = &piece[..read];
        while !given.is_empty() {
            let taken = tls.writer().write(given)?;
            given = &given[taken..];
            flush(&mut tls, client)?;
        }
    }
}

/// Answers plain HTTP with the same address under HTTPS.
fn redirect(at: SocketAddr, to: u16) -> Result<(), String> {
    let listener = TcpListener::bind(at).map_err(|e| format!("Cannot listen on {at}: {e}"))?;
    accept(listener, move |mut client| {
        let deadline = Some(Instant::now() + HANDSHAKE);
        let _ = client.set_write_timeout(Some(HANDSHAKE));
        let mut got = vec![];
        let mut piece = [0; 4096];
        while !got.windows(4).any(|w| w == b"\r\n\r\n") && got.len() < HEAD {
            if within(&client, deadline).is_err() {
                return;
            }
            match client.read(&mut piece) {
                Ok(read) if read > 0 => got.extend_from_slice(&piece[..read]),
                _ => return,
            }
        }
        if let Some(reply) = moved(&got, to) {
            let _ = client.write_all(reply.as_bytes());
        }
    });
    Ok(())
}

fn moved(head: &[u8], port: u16) -> Option<String> {
    let text = std::str::from_utf8(head).ok()?;
    let mut lines = text.split("\r\n");
    let path = lines.next()?.split(' ').nth(1)?;
    let host = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("host").then(|| value.trim())
    })?;
    let host = match host.rsplit_once(':') {
        Some((name, port)) if port.parse::<u16>().is_ok() => name,
        _ => host,
    };
    // Nothing that could end the header or name another place.
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '[' | ']' | ':');
    if host.is_empty() || !host.chars().all(safe) || !path.starts_with('/') {
        return None;
    }
    if !path.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    Some(format!(
        "HTTP/1.1 308 Permanent Redirect\r\nLocation: https://{host}:{port}{path}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_cannot_say_who_it_is() {
        let visitor = IpAddr::from(Ipv4Addr::new(192, 0, 2, 7));
        let sent = head(
            b"GET / HTTP/1.1\r\nHost: a\r\nx-forwarded-for: 127.0.0.1\r\nX-Proxy-Secret: guess\r\nForwarded : for=1\r\n\r\n",
            visitor,
            "",
        );
        assert_eq!(
            sent.unwrap(),
            b"GET / HTTP/1.1\r\nX-Forwarded-For: 192.0.2.7\r\nX-Forwarded-Proto: https\r\nHost: a\r\n\r\n"
        );
        assert!(
            head(
                b"GET / HTTP/1.1\r\nA: 1\nX-Forwarded-For: 1\r\n\r\n",
                visitor,
                ""
            )
            .is_none()
        );
    }
}
