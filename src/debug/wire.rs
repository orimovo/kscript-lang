//! Both directions of the protocol, each on a thread of its own. The program
//! runs on neither, so an editor is heard while it runs and a reply never
//! touches what it keeps.
use crate::{embedded::Handler, lsp, stdio};
use crate::json::json;
use serde_json::Value;
use std::{
    collections::VecDeque,
    io::{self, BufRead, ErrorKind::InvalidData, Write},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{Receiver, Sender, SyncSender, TrySendError, channel, sync_channel},
    },
    time::{Duration, Instant},
};

/// How long a program that was told to end may take before the process does.
const GRACE: Duration = Duration::from_secs(2);
/// More requests than this at once is no editor.
const QUEUE: usize = 1024;

pub(super) struct Request {
    pub id: i64,
    pub command: String,
    pub args: Value,
}

impl Request {
    pub fn ends(&self) -> bool {
        matches!(self.command.as_str(), "disconnect" | "terminate")
    }
}

#[derive(Default)]
struct State {
    queue: VecDeque<Request>,
    /// Whether what ended the input was a fault.
    closed: Option<bool>,
    running: bool,
}

/// What the reader hears, for the thread that runs the program.
#[derive(Default)]
pub(super) struct Heard {
    state: Mutex<State>,
    changed: Condvar,
    /// Something is in the queue.
    news: AtomicBool,
    /// The program has to end.
    end: AtomicBool,
}

impl Heard {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn ending(&self) -> bool {
        self.end.load(Relaxed)
    }

    pub fn news(&self) -> bool {
        self.news.load(Relaxed) && self.news.swap(false, Relaxed)
    }

    fn finish(&self) {
        self.end.store(true, Relaxed);
        #[cfg(feature = "host")]
        crate::system::stop();
    }

    /// The next request, or nothing once the editor is gone.
    pub fn wait(&self) -> io::Result<Option<Request>> {
        let empty = |s: &mut State| s.queue.is_empty() && s.closed.is_none();
        let mut state = self
            .changed
            .wait_while(self.lock(), empty)
            .unwrap_or_else(PoisonError::into_inner);
        match (state.queue.pop_front(), state.closed) {
            (Some(request), _) => Ok(Some(request)),
            (None, Some(true)) => Err(InvalidData.into()),
            _ => Ok(None),
        }
    }

    /// What came while the program runs. A request to end it waits for that.
    pub fn take(&self) -> Option<Request> {
        let mut state = self.lock();
        let ready = state.queue.front().is_some_and(|first| !first.ends());
        ready.then(|| state.queue.pop_front()).flatten()
    }

    /// Puts a request back that ends the program, to be answered after that.
    pub fn back(&self, request: Request) {
        let mut state = self.lock();
        state.queue.push_front(request);
    }

    /// The program runs from here on, or it does not.
    pub fn running(&self, on: bool) {
        let mut state = self.lock();
        state.running = on;
        self.news.store(on && !state.queue.is_empty(), Relaxed);
        if on && (state.closed.is_some() || state.queue.iter().any(Request::ends)) {
            self.finish();
        }
        self.changed.notify_all();
    }

    /// Hands over a request. False when there will be no other.
    fn give(&self, request: Option<Request>, broken: bool, wire: &Wire) -> bool {
        let mut state = self.lock();
        let id = request.as_ref().map(|r| (r.id, r.command.clone()));
        let more = request.is_some() && state.queue.len() < QUEUE;
        let ends = !more || request.as_ref().is_some_and(Request::ends);
        match request.filter(|_| more) {
            Some(request) => state.queue.push_back(request),
            None => state.closed = Some(broken || id.is_some()),
        }
        self.news.store(true, Relaxed);
        self.changed.notify_all();
        if ends {
            let _ = wire.left.set(Instant::now());
        }
        if !(ends && state.running) {
            return more;
        }
        self.finish();
        // Most programs end at their next instruction. One that waits for the
        // system can take longer, and the editor does not wait for it.
        let runs = |s: &mut State| s.running;
        let (state, _) = self
            .changed
            .wait_timeout_while(state, GRACE, runs)
            .unwrap_or_else(PoisonError::into_inner);
        if state.running {
            drop(state);
            if let Some((id, command)) = id {
                wire.send(Some(id), &command, Value::Null, None, Value::Null);
            }
            wire.flush();
            std::process::exit(if broken { 3 } else { 0 });
        }
        more
    }
}

fn request(bytes: &[u8]) -> io::Result<Request> {
    let mut msg: Value = serde_json::from_slice(bytes)?;
    let id = msg["seq"].as_i64().ok_or(InvalidData)?;
    let command = msg["command"].as_str().ok_or(InvalidData)?;
    if msg["type"] != "request" || id <= 0 || command.is_empty() || command.len() > 128 {
        return Err(InvalidData.into());
    }
    Ok(Request {
        id,
        command: command.into(),
        args: msg
            .get_mut("arguments")
            .map(Value::take)
            .unwrap_or_default(),
    })
}

/// Starts to listen to the editor.
pub(super) fn listen(
    mut input: impl BufRead + Send + 'static,
    wire: Wire,
) -> io::Result<Arc<Heard>> {
    let heard = Arc::new(Heard::default());
    let shared = Arc::clone(&heard);
    let listen = move || {
        loop {
            let (request, broken) = match lsp::frame(&mut input)
                .and_then(|frame| frame.map(|bytes| request(&bytes)).transpose())
            {
                Ok(request) => (request, false),
                Err(_) => (None, true),
            };
            if !shared.give(request, broken, &wire) {
                return;
            }
        }
    };
    std::thread::Builder::new()
        .name("kscript-debug-in".into())
        .spawn(listen)?;
    Ok(heard)
}

enum Note {
    Message {
        id: Option<i64>,
        command: String,
        data: Value,
        failure: Option<String>,
        /// Written over what the library makes of `data`.
        body: Value,
    },
    Flush(Sender<()>),
}

/// The way to the editor.
#[derive(Clone)]
pub(super) struct Wire {
    notes: SyncSender<Note>,
    /// When the editor asked for the end or was gone.
    left: Arc<OnceLock<Instant>>,
}

impl Wire {
    /// The library writes the envelope. It is compiled on the thread that
    /// uses it, and a fault in it is told at once.
    pub fn open(mut output: impl Write + Send + 'static) -> io::Result<Self> {
        let (sender, notes) = sync_channel(256);
        let (told, ready) = channel();
        let write = move || {
            let handler = match protocol() {
                Ok(handler) => handler,
                Err(error) => return drop(told.send(Err(error))),
            };
            let _ = told.send(Ok(()));
            write(&handler, &mut output, &notes);
        };
        std::thread::Builder::new()
            .name("kscript-debug-out".into())
            .stack_size(crate::runtime::STACK)
            .spawn(write)?;
        ready.recv().map_err(io::Error::other)??;
        Ok(Self {
            notes: sender,
            left: Arc::default(),
        })
    }

    /// Waits for room, so a slow editor slows the program down. An editor that
    /// left may never read again, and then nothing waits for it.
    fn post(&self, mut note: Note) -> bool {
        loop {
            note = match self.notes.try_send(note) {
                Ok(()) => return true,
                Err(TrySendError::Disconnected(_)) => return false,
                Err(TrySendError::Full(note)) => note,
            };
            if self.left.get().is_some_and(|at| at.elapsed() >= GRACE) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn send(
        &self,
        id: Option<i64>,
        command: &str,
        data: Value,
        failure: Option<String>,
        body: Value,
    ) {
        // Without a reader the program goes on until the input ends too.
        self.post(Note::Message {
            id,
            command: command.into(),
            data,
            failure,
            body,
        });
    }

    pub fn reply(&self, req: &Request, data: Value) {
        self.send(Some(req.id), &req.command, data, None, Value::Null);
    }

    /// A reply whose body the library does not know.
    pub fn answer(&self, req: &Request, data: Value, body: Value) {
        self.send(Some(req.id), &req.command, data, None, body);
    }

    /// `reason` is a code or a constant. A person reads `shown`.
    pub fn fail(&self, req: &Request, reason: &str, shown: Option<&str>) {
        let body = shown.map_or(Value::Null, |text| {
            json!({"error":{"id":1,"format":"{text}","variables":{"text":text},
                "showUser":req.command == "launch"}})
        });
        self.send(
            Some(req.id),
            &req.command,
            Value::Null,
            Some(reason.into()),
            body,
        );
    }

    pub fn event(&self, name: &str, data: Value, body: Value) {
        self.send(None, name, data, None, body);
    }

    // Keep room for JSON escaping even for a full megabyte of control characters.
    pub fn output(&self, category: &str, mut text: &str, body: &Value) {
        // The other thread frees it, so it is not the program's memory.
        crate::memory::aside(|| {
            while !text.is_empty() {
                let (piece, rest) = text.split_at(text.floor_char_boundary(64 * 1024));
                let data = json!({"category":category, "text":piece});
                self.event("output", data, body.clone());
                text = rest;
            }
        });
    }

    /// Waits a moment until all of it is written.
    pub fn flush(&self) {
        let (done, written) = channel();
        if self.post(Note::Flush(done)) {
            let _ = written.recv_timeout(Duration::from_secs(1));
        }
    }
}

fn protocol() -> io::Result<Handler> {
    let libraries =
        crate::catalogue::Catalogue::load().map_err(|e| io::Error::other(e.to_string()))?;
    let source = libraries
        .package("kscript/debug")
        .map_err(|e| io::Error::other(e.to_string()))?
        .1;
    Handler::compile(source, "reply").map_err(io::Error::other)
}

fn write(handler: &Handler, output: &mut impl Write, notes: &Receiver<Note>) {
    let mut seq = 0;
    let mut open = true;
    // Also when nobody reads: the program must not wait for that.
    for note in notes {
        match note {
            Note::Flush(done) => drop(done.send(())),
            Note::Message {
                id,
                command,
                data,
                failure,
                body,
            } if open => {
                seq += 1;
                open = envelope(
                    handler,
                    [json!(seq), json!(id), json!(command), data, json!(failure)],
                    body,
                )
                .and_then(|message| lsp::write_frame(output, message))
                .is_ok();
            }
            Note::Message { .. } => {}
        }
    }
}

fn envelope(handler: &Handler, args: [Value; 5], body: Value) -> io::Result<Value> {
    let args = args
        .into_iter()
        .map(stdio::from_json)
        .collect::<Result<Vec<_>, _>>()
        .map_err(io::Error::other)?;
    let mut message = handler
        .call(args)
        .and_then(|value| stdio::to_json(&value))
        .map_err(io::Error::other)?;
    if let Value::Object(fields) = body {
        for (key, value) in fields {
            message["body"][key] = value;
        }
    }
    Ok(message)
}
