//! A deterministic socket test client (plan step 23). It talks to the real
//! host: the same handshake, frame rules, limits and timers, with an in-memory
//! pipe for the connection and a clock the test moves by hand. Nothing here
//! waits, so a five minute idle timeout takes no time at all.
use super::*;
use std::net::Ipv4Addr;

#[derive(Default)]
struct Pipe {
    to_server: VecDeque<u8>,
    to_client: VecDeque<u8>,
    server_closed: bool,
    client_gone: bool,
}

struct Memory(Arc<Mutex<Pipe>>);

impl Transport for Memory {
    fn pull(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut pipe = self.0.lock().unwrap();
        if pipe.to_server.is_empty() {
            return if pipe.client_gone {
                Ok(0)
            } else {
                Err(io::ErrorKind::WouldBlock.into())
            };
        }
        let n = buf.len().min(pipe.to_server.len());
        for slot in &mut buf[..n] {
            *slot = pipe.to_server.pop_front().unwrap();
        }
        Ok(n)
    }

    fn push(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut pipe = self.0.lock().unwrap();
        if pipe.server_closed || pipe.client_gone {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        pipe.to_client.extend(buf);
        Ok(buf.len())
    }

    fn close(&mut self) {
        self.0.lock().unwrap().server_closed = true;
    }

    fn ahead(&self, buf: &mut [u8]) -> usize {
        let pipe = self.0.lock().unwrap();
        let there = buf.iter_mut().zip(&pipe.to_server);
        there.map(|(slot, byte)| *slot = *byte).count()
    }
}

/// The host under test, with its own clock.
pub struct Host {
    pub sockets: Sockets,
}

impl Host {
    pub fn new() -> Host {
        let sockets = Sockets::default();
        {
            let mut table = sockets.0.table.lock().unwrap();
            table.clock = Clock::manual();
        }
        Host { sockets }
    }

    /// Moves the clock forward and lets the host act on it, once.
    pub fn advance(&self, by: Duration) {
        self.sockets.lock().clock.advance(by);
        self.pump();
    }

    /// One pass over every socket, as the host thread does.
    pub fn pump(&self) {
        self.sockets.lock().tick(true);
    }

    /// Takes every event an app would see, in order, and ends each as a
    /// finished request. Each is `kind:detail`.
    pub fn events(&self) -> Vec<String> {
        self.pump();
        let mut seen = Vec::new();
        while let Some((id, Val::Map(m))) = self.sockets.event() {
            let get = |k: &str| match m.get(k) {
                Some(Val::Str(s)) => s.to_string(),
                Some(Val::Int(n)) => n.to_string(),
                _ => String::new(),
            };
            seen.push(match get("kind").as_str() {
                "message" => format!("message:{}", get("data")),
                "timer" => format!("timer:{}", get("key")),
                "close" => format!("close:{}", get("code")),
                other => other.to_owned(),
            });
            self.sockets.release(id);
        }
        seen
    }

    pub fn open(&self, options: &[(&'static str, Val)]) -> Result<Client, i64> {
        self.open_from(Ipv4Addr::LOCALHOST.into(), "", options)
    }

    /// Connects from `ip` with any extra header lines.
    pub fn open_from(
        &self,
        ip: IpAddr,
        headers: &str,
        options: &[(&'static str, Val)],
    ) -> Result<Client, i64> {
        let pipe = Arc::new(Mutex::new(Pipe::default()));
        let result = self
            .sockets
            .register(
                Box::new(Memory(Arc::clone(&pipe))),
                ip,
                Vec::new(),
                &request(headers),
                &super::options(options),
            )
            .unwrap();
        if let Some(code) = status(&result) {
            return Err(code);
        }
        let id = handle(&result).unwrap() as u64;
        // The upgrading request is over.
        self.sockets.release(id);
        self.pump();
        let mut client = Client {
            host: Sockets(Arc::clone(&self.sockets.0)),
            pipe,
            id,
            buffer: Vec::new(),
        };
        let reply = client.take_head();
        assert!(reply.starts_with("HTTP/1.1 101"), "{reply}");
        Ok(client)
    }

    pub fn set_timer(
        &self,
        client: &Client,
        key: &str,
        after: i64,
        every: Option<i64>,
    ) -> Checked<Val> {
        let mut pairs = vec![
            ("op", Val::Str("timer".into())),
            ("socket", Val::Int(client.id as i64)),
            ("key", Val::Str(key.into())),
            ("after", Val::Int(after)),
        ];
        if let Some(every) = every {
            pairs.push(("every", Val::Int(every)));
        }
        self.sockets.act("timer", &super::options(&pairs))
    }

    pub fn cancel_timer(&self, client: &Client, key: &str) -> bool {
        let found = self
            .sockets
            .act(
                "cancelTimer",
                &super::options(&[
                    ("socket", Val::Int(client.id as i64)),
                    ("key", Val::Str(key.into())),
                ]),
            )
            .unwrap();
        found == Val::Bool(true)
    }

    pub fn timers(&self, client: &Client) -> usize {
        self.sockets
            .lock()
            .sockets
            .get(&client.id)
            .map_or(0, |s| s.timers.len())
    }
}

/// The peer's end of one connection.
pub struct Client {
    host: Sockets,
    pipe: Arc<Mutex<Pipe>>,
    pub id: u64,
    buffer: Vec<u8>,
}

impl Client {
    fn drain(&mut self) {
        self.host.lock().tick(true);
        let mut pipe = self.pipe.lock().unwrap();
        self.buffer.extend(pipe.to_client.drain(..));
    }

    fn take_head(&mut self) -> String {
        self.drain();
        let end = self
            .buffer
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("a response head")
            + 4;
        String::from_utf8(self.buffer.drain(..end).collect()).unwrap()
    }

    fn write(&mut self, bytes: &[u8]) {
        self.pipe.lock().unwrap().to_server.extend(bytes);
        self.host.lock().tick(true);
    }

    pub fn send_text(&mut self, text: &str) {
        self.write(&masked(true, 1, text.as_bytes()));
    }

    pub fn send_binary(&mut self, bytes: &[u8]) {
        self.write(&masked(true, 2, bytes));
    }

    pub fn send_ping(&mut self) {
        self.write(&masked(true, 9, b""));
    }

    pub fn send_close(&mut self, code: u16) {
        self.write(&masked(true, 8, &code.to_be_bytes()));
    }

    /// Bytes as they are, for a malformed or partial frame.
    pub fn send_raw(&mut self, bytes: &[u8]) {
        self.write(bytes);
    }

    /// The peer drops the connection with no close frame.
    pub fn disconnect(&mut self) {
        self.pipe.lock().unwrap().client_gone = true;
        self.host.lock().tick(true);
    }

    /// The next frame from the server, if one has been sent.
    pub fn frame(&mut self) -> Option<(u8, Vec<u8>)> {
        self.drain();
        let [b0, b1, rest @ ..] = self.buffer.as_slice() else {
            return None;
        };
        let (length, used) = match b1 & 0x7f {
            126 => (
                u16::from_be_bytes([*rest.first()?, *rest.get(1)?]) as usize,
                4,
            ),
            127 => return None,
            n => (n as usize, 2),
        };
        if self.buffer.len() < used + length {
            return None;
        }
        let opcode = b0 & 0x0f;
        let payload = self.buffer[used..used + length].to_vec();
        self.buffer.drain(..used + length);
        Some((opcode, payload))
    }

    pub fn expect_text(&mut self) -> String {
        let (opcode, payload) = self.frame().expect("a text frame");
        assert_eq!(opcode, 1);
        String::from_utf8(payload).unwrap()
    }

    pub fn expect_binary(&mut self) -> Vec<u8> {
        let (opcode, payload) = self.frame().expect("a binary frame");
        assert_eq!(opcode, 2);
        payload
    }

    pub fn expect_close(&mut self) -> u16 {
        let (opcode, payload) = self.frame().expect("a close frame");
        assert_eq!(opcode, 8);
        u16::from_be_bytes([payload[0], payload[1]])
    }

    pub fn expect_quiet(&mut self) {
        assert!(self.frame().is_none(), "no frame expected");
    }

    /// The server has dropped the connection.
    pub fn is_closed(&self) -> bool {
        self.pipe.lock().unwrap().server_closed
    }
}
