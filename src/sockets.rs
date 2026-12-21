// Server WebSocket sockets (plan step 22). The host owns each upgraded
// connection. No worker waits on an idle socket: a reader thread frames the
// input and queues events, and a worker runs the entry once per event.
//
// Everything here is untrusted input handled as data: headers are checked
// before an upgrade, frames before a message, and every buffer is bounded.
use crate::{gc::Shared, values::Val};
use std::{
    collections::{BTreeMap, VecDeque},
    hash::{BuildHasher, RandomState},
    io::{self, Read, Write},
    net::TcpStream,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

type Checked<T> = Result<T, &'static str>;
const LIMIT: &str = "KS_VALUE_LIMIT";
const ARGUMENT: &str = "KS_ARGUMENT";

/// Open sockets in one host.
pub const MAX_SOCKETS: usize = 256;
/// The ceiling an app may set for one message.
pub const MAX_MESSAGE: usize = 1 << 20;
/// The size used when the app sets none.
pub const DEFAULT_MESSAGE: usize = 64 * 1024;
// Messages waiting for a worker, per socket. Beyond it the host stops reading
// that socket, so TCP flow control pushes back on the peer.
const MAX_PENDING: usize = 8;
// Received bytes waiting for a worker, across all sockets.
const MAX_QUEUED: usize = 32 << 20;
// Unsent bytes, per socket and in total.
const MAX_OUT: usize = 2 << 20;
const MAX_OUT_TOTAL: usize = 32 << 20;
// A peer that does not read for this long loses its socket.
#[cfg(not(test))]
const SLOW_READER: Duration = Duration::from_secs(10);
#[cfg(test)]
const SLOW_READER: Duration = Duration::from_millis(300);
// The wait for a peer's close frame after ours.
#[cfg(not(test))]
const CLOSE_WAIT: Duration = Duration::from_secs(2);
#[cfg(test)]
const CLOSE_WAIT: Duration = Duration::from_millis(300);
// A frame that starts and does not finish.
#[cfg(not(test))]
const STALLED: Duration = Duration::from_secs(30);
#[cfg(test)]
const STALLED: Duration = Duration::from_millis(300);
const MAX_LABELS: usize = 8;
const MAX_TAG: usize = 128;
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

const NORMAL: u16 = 1000;
const PROTOCOL: u16 = 1002;
const UNSUPPORTED: u16 = 1003;
const ABNORMAL: u16 = 1006;
const BAD_DATA: u16 = 1007;
const POLICY: u16 = 1008;
const TOO_BIG: u16 = 1009;

#[derive(Clone, Default)]
pub struct Sockets(Arc<Inner>);

#[derive(Default)]
struct Inner {
    table: Mutex<Table>,
    ready: Condvar,
}

#[derive(Default)]
struct Table {
    sockets: BTreeMap<u64, Sock>,
    names: BTreeMap<String, u64>,
    counter: u64,
    cursor: u64,
    queued: usize,
    out_total: usize,
    reactor: bool,
}

enum Event {
    Message(String),
    Close { code: u16, peer: bool },
}

#[derive(PartialEq)]
enum State {
    Open,
    Closing(Instant),
    Dead,
}

struct Sock {
    stream: TcpStream,
    max: usize,
    input: Vec<u8>,
    fragments: Vec<u8>,
    fragmenting: bool,
    out: VecDeque<u8>,
    progress: Instant,
    started: Option<Instant>,
    name: Option<String>,
    labels: Vec<String>,
    pending: VecDeque<Event>,
    queued: usize,
    busy: bool,
    state: State,
    // The peer's close frame arrived, so ours is the last frame.
    peer_closed: bool,
    // A close event is queued or delivered.
    reported: bool,
}

// A decoded frame, or the close code for a violation.
enum Parsed {
    Need,
    Frame {
        fin: bool,
        opcode: u8,
        payload: Vec<u8>,
        used: usize,
    },
    Fail(u16),
}

/// Reads one client frame from `input`. A header that breaks a rule fails
/// before any payload is buffered, so an oversize length costs nothing.
fn parse(input: &[u8], max: usize) -> Parsed {
    let [b0, b1, rest @ ..] = input else {
        return Parsed::Need;
    };
    let opcode = b0 & 0x0f;
    if b0 & 0x70 != 0 || !matches!(opcode, 0..=2 | 8..=10) || b1 & 0x80 == 0 {
        return Parsed::Fail(PROTOCOL);
    }
    let fin = b0 & 0x80 != 0;
    let (length, used) = match b1 & 0x7f {
        n @ 0..=125 => (u64::from(n), 2),
        126 => {
            let Some(bytes) = rest.first_chunk::<2>() else {
                return Parsed::Need;
            };
            let n = u64::from(u16::from_be_bytes(*bytes));
            if n < 126 {
                return Parsed::Fail(PROTOCOL);
            }
            (n, 4)
        }
        _ => {
            let Some(bytes) = rest.first_chunk::<8>() else {
                return Parsed::Need;
            };
            let n = u64::from_be_bytes(*bytes);
            if n < 65536 || n >> 63 != 0 {
                return Parsed::Fail(PROTOCOL);
            }
            (n, 10)
        }
    };
    let control = opcode >= 8;
    if control && (!fin || length > 125) {
        return Parsed::Fail(PROTOCOL);
    }
    if !control && length > max as u64 {
        return Parsed::Fail(TOO_BIG);
    }
    let length = length as usize;
    let Some(body) = input.get(used..used + 4 + length) else {
        return Parsed::Need;
    };
    let (key, data) = body.split_at(4);
    let payload = data
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ key[i % 4])
        .collect();
    Parsed::Frame {
        fin,
        opcode,
        payload,
        used: used + 4 + length,
    }
}

/// One unmasked server frame.
fn frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80 | opcode];
    match payload.len() {
        n @ 0..=125 => out.push(n as u8),
        n @ 126..=65535 => {
            out.push(126);
            out.extend((n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend((n as u64).to_be_bytes());
        }
    }
    out.extend(payload);
    out
}

fn valid_close_code(code: u16) -> bool {
    matches!(code, 1000..=1003 | 1007..=1011 | 3000..=4999)
}

/// Codes an app may close with.
fn app_close_code(code: i64) -> Checked<u16> {
    match code {
        1000 | 1008 | 1009 | 4000..=4999 => Ok(code as u16),
        _ => Err(ARGUMENT),
    }
}

fn tag(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_TAG
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-' | b'/'))
}

impl Sock {
    fn queue(&mut self, bytes: Vec<u8>, total: &mut usize) {
        if self.out.is_empty() {
            self.progress = Instant::now();
        }
        *total += bytes.len();
        self.out.extend(bytes);
    }

    fn report(&mut self, code: u16, peer: bool) {
        if !self.reported {
            self.reported = true;
            self.pending.push_back(Event::Close { code, peer });
        }
    }
}

impl Table {
    fn begin_close(&mut self, id: u64, code: u16, peer: bool) {
        let Some(sock) = self.sockets.get_mut(&id) else {
            return;
        };
        if sock.state != State::Open {
            return;
        }
        let bytes = frame(8, &code.to_be_bytes());
        let mut total = self.out_total;
        sock.queue(bytes, &mut total);
        self.out_total = total;
        sock.state = State::Closing(Instant::now());
        sock.report(code, peer);
        if let Some(name) = sock.name.take()
            && self.names.get(&name) == Some(&id)
        {
            self.names.remove(&name);
        }
    }

    fn kill(&mut self, id: u64, code: u16) {
        let Some(sock) = self.sockets.get_mut(&id) else {
            return;
        };
        self.out_total = self.out_total.saturating_sub(sock.out.len());
        sock.out.clear();
        sock.state = State::Dead;
        sock.report(code, false);
        let _ = sock.stream.shutdown(std::net::Shutdown::Both);
        if let Some(name) = sock.name.take()
            && self.names.get(&name) == Some(&id)
        {
            self.names.remove(&name);
        }
    }

    fn tick(&mut self) -> bool {
        let mut active = false;
        let ids: Vec<u64> = self.sockets.keys().copied().collect();
        let now = Instant::now();
        for id in ids {
            active |= self.service(id, now);
        }
        // A socket is gone once its close event is delivered.
        let gone: Vec<u64> = self
            .sockets
            .iter()
            .filter(|(_, s)| {
                s.state == State::Dead && s.reported && s.pending.is_empty() && !s.busy
            })
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            self.sockets.remove(&id);
        }
        active
    }

    fn service(&mut self, id: u64, now: Instant) -> bool {
        let Some(sock) = self.sockets.get_mut(&id) else {
            return false;
        };
        if sock.state == State::Dead {
            return false;
        }
        // Write first, so a close frame leaves before the socket is dropped.
        let before = sock.out.len();
        let mut failed = false;
        while !sock.out.is_empty() {
            match sock.stream.write(sock.out.as_slices().0) {
                Ok(0) => {
                    failed = true;
                    break;
                }
                Ok(n) => {
                    sock.out.drain(..n);
                    sock.progress = now;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    failed = true;
                    break;
                }
            }
        }
        let sent = before - sock.out.len();
        let mut active = sent > 0;
        self.out_total = self.out_total.saturating_sub(sent);
        if failed {
            self.kill(id, ABNORMAL);
            return true;
        }
        if !sock.out.is_empty() && now.duration_since(sock.progress) > SLOW_READER {
            self.kill(id, POLICY);
            return true;
        }
        if let State::Closing(since) = sock.state
            && sock.out.is_empty()
            && (sock.peer_closed || now.duration_since(since) > CLOSE_WAIT)
        {
            self.kill(id, NORMAL);
            return true;
        }
        if sock
            .started
            .is_some_and(|t| now.duration_since(t) > STALLED)
        {
            sock.peer_closed = true;
            sock.input.clear();
            sock.started = None;
            self.begin_close(id, PROTOCOL, false);
            return true;
        }
        for _ in 0..16 {
            let Some(sock) = self.sockets.get_mut(&id) else {
                break;
            };
            let room = sock.max + 16;
            // Read only while the worker side has room.
            if sock.state == State::Dead
                || sock.input.len() >= room
                || sock.pending.len() >= MAX_PENDING
                || self.queued >= MAX_QUEUED
                || sock.peer_closed
            {
                break;
            }
            let mut buf = [0u8; 16 * 1024];
            let size = buf.len().min(room - sock.input.len());
            match sock.stream.read(&mut buf[..size]) {
                Ok(0) => {
                    self.kill(id, ABNORMAL);
                    return true;
                }
                Ok(n) => {
                    sock.input.extend_from_slice(&buf[..n]);
                    active = true;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    self.kill(id, ABNORMAL);
                    return true;
                }
            }
            self.decode(id);
        }
        active | self.decode(id)
    }

    /// Turns buffered bytes into events and replies.
    fn decode(&mut self, id: u64) -> bool {
        let mut active = false;
        loop {
            let Some(sock) = self.sockets.get_mut(&id) else {
                return active;
            };
            if sock.state == State::Dead
                || sock.peer_closed
                || sock.pending.len() >= MAX_PENDING
                || self.queued >= MAX_QUEUED
            {
                break;
            }
            match parse(&sock.input, sock.max) {
                Parsed::Need => {
                    // A partial frame must finish in time.
                    if sock.input.is_empty() {
                        sock.started = None;
                    } else if sock.started.is_none() {
                        sock.started = Some(Instant::now());
                    }
                    break;
                }
                Parsed::Fail(code) => {
                    sock.input.clear();
                    sock.started = None;
                    sock.peer_closed = true;
                    self.begin_close(id, code, false);
                    return true;
                }
                Parsed::Frame {
                    fin,
                    opcode,
                    payload,
                    used,
                } => {
                    sock.input.drain(..used);
                    sock.started = None;
                    active = true;
                    self.handle(id, fin, opcode, payload);
                }
            }
        }
        active
    }

    fn handle(&mut self, id: u64, fin: bool, opcode: u8, payload: Vec<u8>) {
        let Some(sock) = self.sockets.get_mut(&id) else {
            return;
        };
        let closing = sock.state != State::Open;
        match opcode {
            9 => {
                if !closing && sock.out.len() < MAX_OUT && self.out_total < MAX_OUT_TOTAL {
                    let bytes = frame(10, &payload);
                    let mut total = self.out_total;
                    sock.queue(bytes, &mut total);
                    self.out_total = total;
                }
            }
            10 => {}
            8 => {
                let code = match payload.len() {
                    0 => Ok(1005),
                    1 => Err(PROTOCOL),
                    _ => {
                        let code = u16::from_be_bytes([payload[0], payload[1]]);
                        if !valid_close_code(code) {
                            Err(PROTOCOL)
                        } else if std::str::from_utf8(&payload[2..]).is_err() {
                            Err(BAD_DATA)
                        } else {
                            Ok(code)
                        }
                    }
                };
                sock.peer_closed = true;
                sock.input.clear();
                if closing {
                    return;
                }
                match code {
                    // Echo the peer's code, and report it.
                    Ok(code) => {
                        self.begin_close(id, if code == 1005 { NORMAL } else { code }, true)
                    }
                    Err(code) => self.begin_close(id, code, false),
                }
            }
            _ if closing => {}
            2 => {
                sock.input.clear();
                sock.peer_closed = true;
                self.begin_close(id, UNSUPPORTED, false);
            }
            1 | 0 => {
                if (opcode == 0) != sock.fragmenting
                    || sock.fragments.len() + payload.len() > sock.max
                {
                    let code = if (opcode == 0) != sock.fragmenting {
                        PROTOCOL
                    } else {
                        TOO_BIG
                    };
                    sock.input.clear();
                    sock.peer_closed = true;
                    self.begin_close(id, code, false);
                    return;
                }
                sock.fragments.extend_from_slice(&payload);
                sock.fragmenting = !fin;
                if !fin {
                    return;
                }
                let bytes = std::mem::take(&mut sock.fragments);
                match String::from_utf8(bytes) {
                    Ok(text) => {
                        sock.queued += text.len();
                        self.queued += text.len();
                        sock.pending.push_back(Event::Message(text));
                    }
                    Err(_) => {
                        sock.input.clear();
                        sock.peer_closed = true;
                        self.begin_close(id, BAD_DATA, false);
                    }
                }
            }
            _ => {}
        }
    }
}

// Standard base64, for the handshake only.
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The 16 bytes behind a canonical Sec-WebSocket-Key.
fn key_bytes(key: &str) -> Option<[u8; 16]> {
    if key.len() != 24 || !key.ends_with("==") {
        return None;
    }
    let mut bits = 0u32;
    let mut count = 0;
    let mut out = Vec::new();
    for b in key[..22].bytes() {
        let value = ALPHABET.iter().position(|&a| a == b)? as u32;
        bits = bits << 6 | value;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    // The last character carries four spare bits that must be zero.
    if bits != 0 {
        return None;
    }
    out.try_into().ok()
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend(((data.len() as u64) * 8).to_be_bytes());
    for block in message.chunks(64) {
        let mut w = [0u32; 80];
        for (i, word) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (slot, value) in h.iter_mut().zip([a, b, c, d, e]) {
            *slot = slot.wrapping_add(value);
        }
    }
    let mut out = [0u8; 20];
    for (chunk, word) in out.chunks_mut(4).zip(h) {
        chunk.copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// The handshake fields of one upgrade request.
struct Handshake {
    key: String,
    origin: Option<String>,
}

/// Checks a request head for a WebSocket upgrade. Anything unexpected is a
/// refusal with no side effect, never a guess: this is the whole of "no valid
/// headers, no upgrade".
fn handshake(head: &str) -> Option<Handshake> {
    let (head, tail) = head.split_once("\r\n\r\n")?;
    if !tail.is_empty() || head.len() > 64 * 1024 {
        return None;
    }
    // A bare CR, LF or NUL inside a line could hide a second header.
    if head.contains('\0') || head.replace("\r\n", "").contains(['\r', '\n']) {
        return None;
    }
    let mut lines = head.split("\r\n");
    let mut line = lines.next()?.split(' ');
    let (method, target, version) = (line.next()?, line.next()?, line.next()?);
    if method != "GET" || !target.starts_with('/') || version != "HTTP/1.1" || line.next().is_some()
    {
        return None;
    }
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for field in lines {
        let (name, value) = field.split_once(':')?;
        let name = name.to_ascii_lowercase();
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
            || seen
                .insert(name, value.trim_matches([' ', '\t']).to_owned())
                .is_some()
        {
            return None;
        }
    }
    // A body or a second framing rule could smuggle a request.
    if seen.contains_key("transfer-encoding")
        || seen.get("content-length").is_some_and(|v| v != "0")
        || !seen.contains_key("host")
    {
        return None;
    }
    let tokens = |name: &str| -> Vec<String> {
        seen.get(name)
            .map(|v| {
                v.split(',')
                    .map(|t| t.trim().to_ascii_lowercase())
                    .collect()
            })
            .unwrap_or_default()
    };
    if tokens("upgrade") != ["websocket"]
        || !tokens("connection").iter().any(|t| t == "upgrade")
        || seen.get("sec-websocket-version").map(String::as_str) != Some("13")
    {
        return None;
    }
    let key = seen.get("sec-websocket-key")?;
    key_bytes(key)?;
    Some(Handshake {
        key: key.clone(),
        origin: seen.get("origin").cloned(),
    })
}

fn accept_key(key: &str) -> String {
    base64(&sha1(format!("{key}{GUID}").as_bytes()))
}

/// Why an upgrade did not happen, as an HTTP status for the caller.
const BAD_REQUEST: i64 = 400;
const FORBIDDEN: i64 = 403;
const CONFLICT: i64 = 409;
const UNAVAILABLE: i64 = 503;

pub fn http(head: Val) -> Val {
    map([("kind", Val::Str("http".into())), ("head", head)])
}

fn map(pairs: impl IntoIterator<Item = (&'static str, Val)>) -> Val {
    Val::Map(Shared::new(
        pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
    ))
}

fn text<'a>(options: &'a BTreeMap<String, Val>, name: &str) -> Checked<Option<&'a str>> {
    match options.get(name) {
        None | Some(Val::Null) => Ok(None),
        Some(Val::Str(s)) => Ok(Some(s)),
        Some(_) => Err("KS_TYPE"),
    }
}

fn number(options: &BTreeMap<String, Val>, name: &str) -> Checked<Option<i64>> {
    match options.get(name) {
        None | Some(Val::Null) => Ok(None),
        Some(Val::Int(n)) => Ok(Some(*n)),
        Some(_) => Err("KS_TYPE"),
    }
}

fn strings(options: &BTreeMap<String, Val>, name: &str, limit: usize) -> Checked<Vec<String>> {
    match options.get(name) {
        None | Some(Val::Null) => Ok(Vec::new()),
        Some(Val::List(items)) => {
            if items.len() > limit {
                return Err(LIMIT);
            }
            items
                .iter()
                .map(|v| match v {
                    Val::Str(s) => Ok(s.to_string()),
                    _ => Err("KS_TYPE"),
                })
                .collect()
        }
        Some(_) => Err("KS_TYPE"),
    }
}

impl Sockets {
    fn lock(&self) -> MutexGuard<'_, Table> {
        self.0.table.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The next event for a socket with no event running. Marks the socket
    /// busy until `release`, so one socket's events run in order.
    pub fn event(&self) -> Option<(u64, Val)> {
        let mut table = self.lock();
        let start = table.cursor;
        let ids: Vec<u64> = table
            .sockets
            .range(start..)
            .chain(table.sockets.range(..start))
            .filter(|(_, s)| !s.busy && !s.pending.is_empty())
            .map(|(id, _)| *id)
            .take(1)
            .collect();
        let id = *ids.first()?;
        table.cursor = id.wrapping_add(1);
        let sock = table.sockets.get_mut(&id)?;
        sock.busy = true;
        let event = sock.pending.pop_front()?;
        let handle = Val::Int(id as i64);
        let value = match event {
            Event::Message(data) => {
                sock.queued -= data.len();
                let size = data.len();
                let value = map([
                    ("kind", Val::Str("message".into())),
                    ("socket", handle),
                    ("data", Val::Str(data.into())),
                ]);
                table.queued = table.queued.saturating_sub(size);
                value
            }
            Event::Close { code, peer } => map([
                ("kind", Val::Str("close".into())),
                ("socket", handle),
                ("code", Val::Int(i64::from(code))),
                ("peer", Val::Bool(peer)),
            ]),
        };
        Some((id, value))
    }

    /// The upgrading request failed: close with 1011 and deliver nothing
    /// that arrived meanwhile.
    pub fn fail(&self, id: u64) {
        let mut guard = self.lock();
        let table = &mut *guard;
        let Some(sock) = table.sockets.get_mut(&id) else {
            return;
        };
        sock.input.clear();
        sock.peer_closed = true;
        for event in sock.pending.drain(..) {
            if let Event::Message(text) = event {
                table.queued = table.queued.saturating_sub(text.len());
            }
        }
        sock.queued = 0;
        table.begin_close(id, 1011, false);
    }

    /// Lets the socket's next event run.
    pub fn release(&self, id: u64) {
        let mut table = self.lock();
        if let Some(sock) = table.sockets.get_mut(&id) {
            sock.busy = false;
        }
        drop(table);
        self.0.ready.notify_all();
    }

    /// Waits for the reader thread to queue something.
    pub fn wait(&self, time: Duration) {
        let table = self.lock();
        let _ = self.0.ready.wait_timeout(table, time);
    }

    /// Checks the head again and registers the socket. A refusal is a status
    /// for the caller to send over HTTP, and takes nothing from the table.
    pub fn upgrade(
        &self,
        stream: &TcpStream,
        remainder: Vec<u8>,
        head: &str,
        options: &BTreeMap<String, Val>,
    ) -> Checked<Val> {
        let refuse = |status: i64| Ok(map([("socket", Val::Null), ("status", Val::Int(status))]));
        let max = match number(options, "maxMessage")? {
            None => DEFAULT_MESSAGE,
            Some(n) if (1..=MAX_MESSAGE as i64).contains(&n) => n as usize,
            Some(_) => return Err(LIMIT),
        };
        let name = text(options, "name")?.map(str::to_owned);
        if name.as_deref().is_some_and(|n| !tag(n)) {
            return Err(ARGUMENT);
        }
        let replace = matches!(options.get("replace"), Some(Val::Bool(true)));
        let labels = strings(options, "labels", MAX_LABELS)?;
        if labels.iter().any(|l| !tag(l)) {
            return Err(ARGUMENT);
        }
        let origins = strings(options, "origins", 64)?;
        let Some(shake) = handshake(head) else {
            return refuse(BAD_REQUEST);
        };
        // A browser request carries Origin and is refused unless listed.
        if let Some(origin) = &shake.origin
            && !origins.contains(origin)
        {
            return refuse(FORBIDDEN);
        }
        let mut table = self.lock();
        if table.sockets.len() >= MAX_SOCKETS {
            return refuse(UNAVAILABLE);
        }
        let taken = name.as_ref().and_then(|n| table.names.get(n).copied());
        if taken.is_some() && !replace {
            return refuse(CONFLICT);
        }
        let copy = stream.try_clone().map_err(|_| "KS_IO")?;
        copy.set_nonblocking(true).map_err(|_| "KS_IO")?;
        let _ = copy.set_nodelay(true);
        if !table.reactor {
            let inner = Arc::clone(&self.0);
            thread::Builder::new()
                .name("kscript-sockets".into())
                .spawn(move || reactor(inner))
                .map_err(|_| "KS_RESOURCE_LIMIT")?;
            table.reactor = true;
        }
        if let Some(old) = taken {
            table.begin_close(old, POLICY, false);
            if let Some(name) = &name {
                table.names.remove(name);
            }
        }
        // Unguessable handles: a stale or forged integer reaches nothing.
        let hasher = RandomState::new();
        let id = loop {
            table.counter += 1;
            let id = hasher.hash_one(table.counter) >> 2;
            if id != 0 && !table.sockets.contains_key(&id) {
                break id;
            }
        };
        let response = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
            accept_key(&shake.key)
        );
        let mut sock = Sock {
            stream: copy,
            max,
            input: remainder,
            fragments: Vec::new(),
            fragmenting: false,
            out: VecDeque::new(),
            progress: Instant::now(),
            started: None,
            name: name.clone(),
            labels,
            pending: VecDeque::new(),
            queued: 0,
            busy: true,
            state: State::Open,
            peer_closed: false,
            reported: false,
        };
        let mut total = table.out_total;
        sock.queue(response.into_bytes(), &mut total);
        table.out_total = total;
        if let Some(name) = name {
            table.names.insert(name, id);
        }
        table.sockets.insert(id, sock);
        Ok(map([("socket", Val::Int(id as i64))]))
    }

    /// `send`, `close` and `closeAll`. The reach is one handle, one claimed
    /// name or a label for closing. There is no broadcast.
    pub fn command(&self, op: &str, options: &BTreeMap<String, Val>) -> Checked<Val> {
        Ok(match self.act(op, options)? {
            Val::Bool(ok) => map([("ok", Val::Bool(ok))]),
            Val::Int(count) => map([("count", Val::Int(count))]),
            other => other,
        })
    }

    fn act(&self, op: &str, options: &BTreeMap<String, Val>) -> Checked<Val> {
        if !matches!(op, "send" | "close" | "closeAll") {
            return Err(ARGUMENT);
        }
        let mut table = self.lock();
        if op == "closeAll" {
            let label = text(options, "label")?.ok_or(ARGUMENT)?;
            let code = app_close_code(number(options, "code")?.unwrap_or(1000))?;
            let ids: Vec<u64> = table
                .sockets
                .iter()
                .filter(|(_, s)| s.state == State::Open && s.labels.iter().any(|l| l == label))
                .map(|(id, _)| *id)
                .collect();
            for id in &ids {
                table.begin_close(*id, code, false);
            }
            return Ok(Val::Int(ids.len() as i64));
        }
        let id = match (number(options, "socket")?, text(options, "name")?) {
            (Some(id), None) => u64::try_from(id).map_err(|_| ARGUMENT)?,
            (None, Some(name)) => match table.names.get(name) {
                Some(id) => *id,
                None => return Ok(Val::Bool(false)),
            },
            _ => return Err(ARGUMENT),
        };
        let open = table
            .sockets
            .get(&id)
            .is_some_and(|s| s.state == State::Open);
        if !open {
            return Ok(Val::Bool(false));
        }
        match op {
            "send" => {
                let Some(Val::Str(data)) = options.get("text") else {
                    return Err("KS_TYPE");
                };
                if data.len() > MAX_MESSAGE {
                    return Err(LIMIT);
                }
                let bytes = frame(1, data.as_bytes());
                let used = table.out_total;
                let sock = table.sockets.get_mut(&id).unwrap();
                if sock.out.len() + bytes.len() > MAX_OUT || used + bytes.len() > MAX_OUT_TOTAL {
                    return Err(LIMIT);
                }
                let mut total = used;
                sock.queue(bytes, &mut total);
                table.out_total = total;
                drop(table);
                self.0.ready.notify_all();
                Ok(Val::Bool(true))
            }
            "close" => {
                let code = app_close_code(number(options, "code")?.unwrap_or(1000))?;
                table.begin_close(id, code, false);
                Ok(Val::Bool(true))
            }
            _ => Err(ARGUMENT),
        }
    }
}

// Runs while any host holds the sockets. Idle with no sockets is a slow poll.
fn reactor(inner: Arc<Inner>) {
    loop {
        if Arc::strong_count(&inner) == 1 {
            break;
        }
        let (active, empty) = {
            let mut table = inner.table.lock().unwrap_or_else(|e| e.into_inner());
            let active = table.tick();
            (active, table.sockets.is_empty())
        };
        if active {
            inner.ready.notify_all();
            continue;
        }
        // An event may have become ready without new input.
        inner.ready.notify_all();
        thread::sleep(Duration::from_millis(if empty { 20 } else { 2 }));
    }
    let mut table = inner.table.lock().unwrap_or_else(|e| e.into_inner());
    table.reactor = false;
}

#[cfg(test)]
mod tests;
