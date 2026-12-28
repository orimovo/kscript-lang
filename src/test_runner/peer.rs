//! A WebSocket client for a case, to the site that the case started with
//! `test.server` and to nothing else: it takes a path, never an address, and
//! follows no redirect.
use crate::{gc::Shared, values::Val};
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::{Duration, Instant},
};

/// The most that one message or one handshake may hold.
const MOST: usize = 1 << 20;
/// The most connections of one case.
const MANY: usize = 64;
/// How long a case waits for what it was not given a time for.
const WAIT: u64 = 5000;

/// Whether it ends a message, its opcode and its payload.
type Frame = (bool, u8, Vec<u8>);

/// When a wait of at most `wait` ends: never later than the case itself.
#[derive(Clone, Copy)]
struct Until {
    at: Instant,
    /// The case is over then, not just this wait.
    case: bool,
}

impl Until {
    fn new(wait: Duration, case: Option<Instant>) -> Self {
        let own = Instant::now() + wait;
        match case {
            Some(end) if end <= own => Self {
                at: end,
                case: true,
            },
            _ => Self {
                at: own,
                case: false,
            },
        }
    }

    fn left(self) -> Duration {
        self.at.saturating_duration_since(Instant::now())
    }

    /// What it means that nothing came in time.
    fn missed(self, otherwise: &'static str) -> &'static str {
        match self.case && self.left().is_zero() {
            true => "KS_TIMEOUT",
            false => otherwise,
        }
    }
}

pub(super) struct Peer {
    stream: TcpStream,
    /// What arrived and is not yet read as frames.
    input: Vec<u8>,
}

fn map<const N: usize>(entries: [(&str, Val); N]) -> Val {
    let entries = entries.map(|(key, value)| (key.to_owned(), value));
    Val::Map(Shared::new(crate::values::entries(entries)))
}

/// One line of a request: nothing in it can start another.
fn line(text: &str) -> Result<&str, &'static str> {
    match text.chars().any(char::is_control) {
        true => Err("KS_ARGUMENT"),
        false => Ok(text),
    }
}

impl Peer {
    /// Connects and upgrades. A refusal gives its status.
    fn open(
        site: SocketAddr,
        path: &str,
        headers: &[Val],
        case: Option<Instant>,
    ) -> Result<Result<Self, i64>, &'static str> {
        let path = line(path)?;
        if !path.starts_with('/') || path.contains(' ') {
            return Err("KS_ARGUMENT");
        }
        let mut request = format!(
            "GET {path} HTTP/1.1\r\nHost: {site}\r\nUpgrade: websocket\r\n\
             Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n"
        );
        for header in headers {
            let Val::Str(header) = header else {
                return Err("KS_TYPE");
            };
            request.push_str(line(header)?);
            request.push_str("\r\n");
        }
        request.push_str("\r\n");
        // One wait for connecting and the answer together.
        let until = Until::new(Duration::from_millis(WAIT), case);
        if until.left().is_zero() {
            return Err(until.missed("KS_IO"));
        }
        let stream =
            TcpStream::connect_timeout(&site, until.left()).map_err(|_| until.missed("KS_IO"))?;
        let mut peer = Self {
            stream,
            input: Vec::new(),
        };
        peer.write(request.as_bytes(), until)?;
        let end = loop {
            if let Some(at) = peer.input.windows(4).position(|four| four == b"\r\n\r\n") {
                break at + 4;
            }
            if !peer.more(until)? {
                return Err(until.missed("KS_IO"));
            }
        };
        let head = String::from_utf8_lossy(&peer.input[..end]).into_owned();
        let status = head.split(' ').nth(1).and_then(|word| word.parse().ok());
        let status: i64 = status.ok_or("KS_IO")?;
        if status != 101 {
            return Ok(Err(status));
        }
        peer.input.drain(..end);
        Ok(Ok(peer))
    }

    fn write(&mut self, bytes: &[u8], until: Until) -> Result<(), &'static str> {
        if until.left().is_zero() {
            return Err(until.missed("KS_IO"));
        }
        let _ = self.stream.set_write_timeout(Some(until.left()));
        self.stream
            .write_all(bytes)
            .map_err(|_| until.missed("KS_IO"))
    }

    /// Reads what there is. False when the time is up or the site closed.
    fn more(&mut self, until: Until) -> Result<bool, &'static str> {
        let left = until.left();
        if left.is_zero() {
            return Ok(false);
        }
        let _ = self.stream.set_read_timeout(Some(left));
        let mut part = [0; 4096];
        match self.stream.read(&mut part) {
            Ok(0) | Err(_) => Ok(false),
            Ok(count) => {
                if self.input.len() + count > 2 * MOST {
                    return Err("KS_VALUE_LIMIT");
                }
                self.input.extend_from_slice(&part[..count]);
                Ok(true)
            }
        }
    }

    /// A frame of a client is masked. A mask of zeros is one.
    fn send(&mut self, opcode: u8, payload: &[u8], until: Until) -> Result<(), &'static str> {
        let mut frame = vec![0x80 | opcode];
        match payload.len() {
            n @ 0..126 => frame.push(0x80 | n as u8),
            n @ 126..=0xffff => {
                frame.push(0x80 | 126);
                frame.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                frame.push(0x80 | 127);
                frame.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        frame.extend_from_slice(&[0; 4]);
        frame.extend_from_slice(payload);
        self.write(&frame, until)
    }

    /// The next whole frame that is here.
    fn frame(&mut self) -> Result<Option<Frame>, &'static str> {
        let [first, second, rest @ ..] = &self.input[..] else {
            return Ok(None);
        };
        let (head, length) = match second & 0x7f {
            126 => match rest {
                [a, b, ..] => (4, u64::from(u16::from_be_bytes([*a, *b]))),
                _ => return Ok(None),
            },
            127 => match rest.first_chunk::<8>() {
                Some(eight) => (10, u64::from_be_bytes(*eight)),
                None => return Ok(None),
            },
            n => (2, u64::from(n)),
        };
        let length = usize::try_from(length).map_err(|_| "KS_VALUE_LIMIT")?;
        if length > MOST {
            return Err("KS_VALUE_LIMIT");
        }
        let (last, opcode) = (first & 0x80 != 0, first & 0x0f);
        if self.input.len() < head + length {
            return Ok(None);
        }
        let payload = self.input[head..head + length].to_vec();
        self.input.drain(..head + length);
        Ok(Some((last, opcode, payload)))
    }

    /// The next message or close of the site, or null when none came in time.
    fn receive(&mut self, until: Until) -> Result<Val, &'static str> {
        let mut message = Vec::new();
        let mut kind = 0;
        loop {
            let Some((last, opcode, payload)) = self.frame()? else {
                if !self.more(until)? {
                    if until.case && until.left().is_zero() {
                        return Err("KS_TIMEOUT");
                    }
                    return Ok(Val::Null);
                }
                continue;
            };
            match opcode {
                9 => self.send(10, &payload, until)?,
                10 => {}
                8 => {
                    let code = payload.first_chunk::<2>();
                    let code = code.map_or(1005, |two| u16::from_be_bytes(*two));
                    let reason = String::from_utf8_lossy(payload.get(2..).unwrap_or_default());
                    let reason = Val::Str(reason.as_ref().into());
                    // Answered, so the site can end the connection.
                    let _ = self.send(8, payload.get(..2).unwrap_or_default(), until);
                    return Ok(map([("close", Val::Int(code.into())), ("reason", reason)]));
                }
                _ => {
                    if opcode != 0 {
                        kind = opcode;
                    }
                    if message.len() + payload.len() > MOST {
                        return Err("KS_VALUE_LIMIT");
                    }
                    message.extend_from_slice(&payload);
                    if last {
                        return Ok(match kind {
                            2 => map([("bytes", Val::Bytes(message.into()))]),
                            _ => {
                                let text = String::from_utf8(message).map_err(|_| "KS_UTF8")?;
                                map([("text", Val::Str(text.into()))])
                            }
                        });
                    }
                }
            }
        }
    }
}

/// `{op: "open" | "send" | "receive" | "close", ...}` on the sockets of a case.
pub(super) fn call(
    request: &crate::values::Entries,
    site: impl FnOnce() -> Option<SocketAddr>,
    peers: &mut Vec<Peer>,
) -> Result<Val, &'static str> {
    let case = crate::system::case_end();
    let soon = || Until::new(Duration::from_millis(WAIT), case);
    let Some(Val::Str(op)) = request.get("op") else {
        return Err("KS_ARGUMENT");
    };
    if &**op == "open" {
        let Some(Val::Str(path)) = request.get("path") else {
            return Err("KS_ARGUMENT");
        };
        let headers = match request.get("headers") {
            Some(Val::List(headers)) => headers.to_vec(),
            None | Some(Val::Null) => Vec::new(),
            Some(_) => return Err("KS_TYPE"),
        };
        if peers.len() >= MANY {
            return Err("KS_VALUE_LIMIT");
        }
        let site = site().ok_or("KS_TEST_PROCESS")?;
        return Ok(match Peer::open(site, path, &headers, case)? {
            Ok(peer) => {
                peers.push(peer);
                map([("socket", Val::Int(peers.len() as i64))])
            }
            Err(status) => map([("status", Val::Int(status))]),
        });
    }
    let peer = match request.get("socket") {
        Some(Val::Int(id)) => usize::try_from(*id - 1).ok(),
        _ => None,
    };
    let peer = peer.and_then(|at| peers.get_mut(at)).ok_or("KS_ARGUMENT")?;
    match &**op {
        "send" => match (request.get("text"), request.get("bytes")) {
            (Some(Val::Str(text)), None) => peer.send(1, text.as_bytes(), soon())?,
            (None, Some(Val::Bytes(bytes))) => peer.send(2, bytes, soon())?,
            _ => return Err("KS_ARGUMENT"),
        },
        "receive" => {
            let within = match request.get("within") {
                Some(Val::Duration(ms)) => u64::try_from(*ms).map_err(|_| "KS_ARGUMENT")?,
                None | Some(Val::Null) => WAIT,
                Some(_) => return Err("KS_TYPE"),
            };
            let within = Duration::from_millis(within.min(60_000));
            return peer.receive(Until::new(within, case));
        }
        "close" => {
            let code = match request.get("code") {
                Some(Val::Int(code)) => u16::try_from(*code).map_err(|_| "KS_ARGUMENT")?,
                _ => 1000,
            };
            peer.send(8, &code.to_be_bytes(), soon())?;
        }
        _ => return Err("KS_ARGUMENT"),
    }
    Ok(Val::Bool(true))
}
