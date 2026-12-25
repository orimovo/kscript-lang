//! `kscript mcp --http`: the same server for a client that cannot start a
//! program. Only a program of this computer that knows the token gets in, and
//! never a web page: any `Origin` is refused, and so is a foreign `Host`.
use super::{ROUNDS, Server, Step, internal, sandbox};
use crate::{Result, catalogue::Catalogue, diagnostic, stdio};
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    process::ExitCode,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const PATH: &str = "/mcp";
const MAX_HEAD: usize = 16 * 1024;
const MAX_BODY: usize = stdio::REQUEST_BYTES;
const MAX_CONNECTIONS: usize = 8;
const TIMEOUT: Duration = Duration::from_secs(5);
const PART: usize = 8 * 1024;
/// How long a refused client may still send, so that it can read why.
const LINGER: Duration = Duration::from_millis(500);
/// A client without the header speaks 2025-03-26, by the rules of MCP.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// The compiled library belongs to one thread, so it gets its work in turn.
struct Job {
    request: Option<Value>,
    answers: Vec<Value>,
    done: mpsc::Sender<Turn>,
}

enum Turn {
    Reply(Value),
    Work(Vec<Value>, Vec<Value>),
}

struct Gate {
    hosts: [String; 2],
    token: String,
    project: bool,
    catalogue: &'static Catalogue,
}

struct Refusal(&'static str, Option<Value>);

impl From<&'static str> for Refusal {
    fn from(status: &'static str) -> Self {
        Self(status, None)
    }
}

pub(super) fn serve(
    server: &Server,
    catalogue: &'static Catalogue,
    project: bool,
    port: u16,
) -> Result<ExitCode> {
    let unavailable = || {
        let mut error = diagnostic("KS_MCP_IO", "The port is unavailable");
        error["help"] = json!("Pick a free port with --port N, or stop the program that has it.");
        error
    };
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|_| unavailable())?;
    let port = listener.local_addr().map_err(|_| unavailable())?.port();
    let token = sandbox::hex(&sandbox::random()?);
    eprintln!("http://127.0.0.1:{port}{PATH}\nAuthorization: Bearer {token}");
    let gate: &'static Gate = Box::leak(Box::new(Gate {
        hosts: [format!("127.0.0.1:{port}"), format!("localhost:{port}")],
        token,
        project,
        catalogue,
    }));
    let (jobs, work) = mpsc::channel::<Job>();
    thread::spawn(move || accept(&listener, gate, &jobs));
    for mut job in work {
        let request = job.request.map(stdio::from_json).transpose();
        // Text that no value can hold is as malformed as broken JSON.
        let request = request.unwrap_or(None);
        let step = server.step(request.as_ref(), &mut job.answers);
        let turn = match server.settle(request.as_ref(), step) {
            Step::Work(asks) => Turn::Work(asks, job.answers),
            Step::Done(reply) => Turn::Reply(stdio::to_json(&reply).unwrap_or(Value::Null)),
        };
        // The client can be gone.
        let _ = job.done.send(turn);
    }
    Ok(ExitCode::SUCCESS)
}

/// Gives its place back however the connection ends.
struct Place;
static OPEN: AtomicUsize = AtomicUsize::new(0);

impl Drop for Place {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, Ordering::AcqRel);
    }
}

fn accept(listener: &TcpListener, gate: &'static Gate, jobs: &mpsc::Sender<Job>) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            // Such as no free file handle. Do not spin on it.
            thread::sleep(Duration::from_millis(20));
            continue;
        };
        let before = OPEN.fetch_add(1, Ordering::AcqRel);
        let place = Place;
        if before >= MAX_CONNECTIONS {
            continue;
        }
        let jobs = jobs.clone();
        let _ = thread::Builder::new().spawn(move || {
            let _place = place;
            let _ = connection(stream, gate, &jobs);
        });
    }
}

fn connection(mut stream: TcpStream, gate: &Gate, jobs: &mpsc::Sender<Job>) -> io::Result<()> {
    let until = Instant::now() + TIMEOUT;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let (status, body) = match request(&mut stream, gate, until)? {
        Ok(request) => {
            let broken = request.is_none();
            match reply(request, gate, jobs) {
                Value::Null => ("202 Accepted", None),
                reply if broken => ("400 Bad Request", Some(reply)),
                reply => ("200 OK", Some(reply)),
            }
        }
        Err(Refusal(status, body)) => (status, body),
    };
    respond(&mut stream, status, body)?;
    // Closing with unread input resets the connection, and the client loses the reply.
    stream.shutdown(Shutdown::Write)?;
    let until = Instant::now() + LINGER;
    let mut rest = [0; 8192];
    while let Some(left) = until
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
    {
        stream.set_read_timeout(Some(left))?;
        if stream.read(&mut rest)? == 0 {
            break;
        }
    }
    Ok(())
}

fn respond(stream: &mut impl Write, status: &str, body: Option<Value>) -> io::Result<()> {
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n",
        body.len()
    );
    if !body.is_empty() {
        head += "Content-Type: application/json\r\n";
    }
    if status.starts_with("401") {
        head += "WWW-Authenticate: Bearer\r\n";
    }
    if status.starts_with("405") {
        head += "Allow: POST\r\n";
    }
    // A client that reads slowly would keep its place for as long as it likes.
    let until = Instant::now() + TIMEOUT;
    for part in format!("{head}\r\n{body}").as_bytes().chunks(PART) {
        if Instant::now() >= until {
            return Err(io::ErrorKind::TimedOut.into());
        }
        stream.write_all(part)?;
    }
    stream.flush()
}

fn reply(request: Option<Value>, gate: &Gate, jobs: &mpsc::Sender<Job>) -> Value {
    let mut answers = Vec::new();
    let until = sandbox::until();
    for _ in 0..ROUNDS {
        let (done, turn) = mpsc::channel();
        let job = Job {
            request: request.clone(),
            answers,
            done,
        };
        let turn = jobs.send(job).ok().and_then(|()| turn.recv().ok());
        match turn {
            Some(Turn::Reply(reply)) => return reply,
            Some(Turn::Work(asks, so_far)) => {
                answers = so_far;
                sandbox::perform(gate.catalogue, gate.project, asks, until, &mut answers);
            }
            None => break,
        }
    }
    let request = request.and_then(|r| stdio::from_json(r).ok());
    stdio::to_json(&internal(request.as_ref())).unwrap_or(Value::Null)
}

type Asked<T> = std::result::Result<T, Refusal>;

/// The message, or `None` when it is no JSON. The outer error closes the connection.
fn request(
    stream: &mut TcpStream,
    gate: &Gate,
    until: Instant,
) -> io::Result<Asked<Option<Value>>> {
    let mut data = Vec::new();
    let mut chunk = [0; 8192];
    let mut more = |data: &mut Vec<u8>| {
        let left = until.checked_duration_since(Instant::now());
        let left = left.filter(|d| !d.is_zero());
        let left = left.ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))?;
        stream.set_read_timeout(Some(left))?;
        match stream.read(&mut chunk)? {
            0 => Err(io::Error::from(io::ErrorKind::UnexpectedEof)),
            n => {
                data.extend_from_slice(&chunk[..n]);
                Ok(())
            }
        }
    };
    let end = loop {
        let end = data.windows(4).position(|w| w == b"\r\n\r\n");
        if end.unwrap_or(data.len()) > MAX_HEAD {
            return Ok(Err("431 Request Header Fields Too Large".into()));
        }
        if let Some(end) = end {
            break end;
        }
        more(&mut data)?;
    };
    let length = match head(&data[..end], gate) {
        Ok(length) => length,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let mut body = data.split_off(end + 4);
    while body.len() < length {
        more(&mut body)?;
    }
    if body.len() > length {
        return Ok(Err("400 Bad Request".into()));
    }
    let message = serde_json::from_slice::<Value>(&body).ok();
    Ok(Ok(message.filter(|m| stdio::from_json(m.clone()).is_ok())))
}

/// Checks everything before the body, and answers how long that is.
fn head(head: &[u8], gate: &Gate) -> Asked<usize> {
    const BAD: &str = "400 Bad Request";
    let text = std::str::from_utf8(head).map_err(|_| BAD)?;
    let mut lines = text.split("\r\n");
    // A bare line feed ends a line for some readers, and could hide an `Origin`.
    if lines.clone().any(|line| line.contains(['\r', '\n', '\0'])) {
        return Err(BAD.into());
    }
    let mut parts = lines.next().ok_or(BAD)?.split(' ');
    let (Some(method), Some(target), Some("HTTP/1.1" | "HTTP/1.0"), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(BAD.into());
    };
    let mut headers = std::collections::BTreeMap::new();
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(BAD)?;
        // `Host : x`, or a line that goes on, can be read in two ways.
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(BAD.into());
        }
        let name = name.to_ascii_lowercase();
        let once = matches!(
            name.as_str(),
            "host"
                | "origin"
                | "authorization"
                | "content-type"
                | "content-length"
                | "transfer-encoding"
                | "mcp-protocol-version"
        );
        if headers.insert(name, value.trim()).is_some() && once {
            return Err(BAD.into());
        }
    }
    let header = |name: &str| headers.get(name).copied();
    if !header("host").is_some_and(|h| gate.hosts.iter().any(|g| g == h))
        || header("origin").is_some()
    {
        return Err("403 Forbidden".into());
    }
    if target != PATH {
        return Err("404 Not Found".into());
    }
    let token = header("authorization").and_then(|v| v.split_once(' '));
    if !token.is_some_and(|(kind, value)| {
        kind.eq_ignore_ascii_case("bearer") && same(value.trim().as_bytes(), gate.token.as_bytes())
    }) {
        return Err("401 Unauthorized".into());
    }
    if method != "POST" {
        return Err("405 Method Not Allowed".into());
    }
    let kind = header("content-type").unwrap_or_default();
    let kind = kind.split(';').next().unwrap_or_default().trim();
    if !kind.eq_ignore_ascii_case("application/json") {
        return Err("415 Unsupported Media Type".into());
    }
    if header("mcp-protocol-version").is_some_and(|v| !VERSIONS.contains(&v)) {
        return Err(Refusal(
            BAD,
            Some(json!({"jsonrpc":"2.0","id":null,"error":
                {"code":-32600,"message":"Unsupported protocol version","data":{"supported":VERSIONS}}})),
        ));
    }
    if header("transfer-encoding").is_some() {
        return Err("411 Length Required".into());
    }
    let length = header("content-length").ok_or("411 Length Required")?;
    if length.is_empty() || !length.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BAD.into());
    }
    match length.parse::<usize>() {
        Ok(n) if n <= MAX_BODY => Ok(n),
        _ => Err("413 Content Too Large".into()),
    }
}

/// Takes as long for a wrong token as for the right one.
fn same(given: &[u8], token: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    let pairs = Sha256::digest(given).into_iter().zip(Sha256::digest(token));
    let mut differs = 0;
    for (a, b) in pairs {
        differs |= std::hint::black_box(a ^ b);
    }
    differs == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Slow(usize);

    impl Write for Slow {
        fn write(&mut self, part: &[u8]) -> io::Result<usize> {
            thread::sleep(Duration::from_millis(100));
            self.0 += part.len();
            Ok(part.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_slow_reader_does_not_keep_its_place() {
        let mut stream = Slow(0);
        let body = "x".repeat(1024 * 1024);
        let start = Instant::now();
        assert!(respond(&mut stream, "200 OK", Some(json!(body))).is_err());
        assert!(start.elapsed() < 2 * TIMEOUT && stream.0 < body.len());
        let mut stream = Slow(0);
        assert!(respond(&mut stream, "200 OK", Some(json!(1))).is_ok());
    }
}
