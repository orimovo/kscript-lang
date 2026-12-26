//! Answers a request of a test with the project's own program. It runs in a
//! thread of its own, as a worker of `kscript serve` does, and is handed one
//! end of a private connection for each request. Nothing listens.
use crate::json::json;
use crate::{
    Result, codes, compiler, diagnostic, modules,
    runtime::Output,
    system,
    test_runner::{PRINTED, end},
    values::Val,
};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, TryRecvError, channel},
    thread,
    time::{Duration, Instant},
};

/// The one call. It gives the package that makes it no right.
pub(crate) const CALL: &str = "hostTestRequest";
/// Apart from kscript/test, which documentation examples may use too.
pub(crate) const PACKAGE: &str = "kscript/test-app";

const HEAD: usize = 64 * 1024;
const BODY: usize = 1024 * 1024;
/// The most requests of a case that its report keeps.
const ASKED: usize = 100;
/// The most of the first line of a request that it keeps.
const LINE: usize = 1024;
/// How long an answer may stay open after the program that wrote it ended.
const OPEN: Duration = Duration::from_millis(500);

/// What the tests of one file may ask, and what became of it.
struct Offer {
    /// A library has no program of its own.
    root: Option<PathBuf>,
    grants: Vec<String>,
    locked: bool,
    app: Option<App>,
    asked: Vec<Value>,
    broken: Option<Value>,
}

/// The project's program, compiled once.
struct App {
    ask: Option<Sender<TcpStream>>,
    ended: Receiver<Ended>,
    thread: Option<thread::JoinHandle<()>>,
}

/// One run of it.
struct Ended {
    output: String,
    failure: Option<Value>,
    /// It never took the request, so no answer stands for the failure.
    broken: bool,
}

thread_local! {
    static OFFER: RefCell<Option<Offer>> = const { RefCell::new(None) };
}

/// Lets the tests of one file ask the program of the project at `root`.
pub(crate) fn offer(root: Option<&Path>, grants: &[String], locked: bool) {
    OFFER.set(Some(Offer {
        root: root.map(Path::to_owned),
        grants: grants.to_vec(),
        locked,
        app: None,
        asked: Vec::new(),
        broken: None,
    }));
}

/// Ends that program, and with it any service it started.
pub(crate) fn withdraw() {
    OFFER.set(None);
}

/// The requests of a case that printed or failed, and why the program could
/// not be asked at all.
pub(crate) fn told() -> (Vec<Value>, Option<Value>) {
    OFFER.with_borrow_mut(|offer| {
        offer.as_mut().map_or_else(Default::default, |offer| {
            (std::mem::take(&mut offer.asked), offer.broken.take())
        })
    })
}

/// `hostTestRequest(text)`: the head and the body of the answer.
pub(crate) fn answer(request: &str) -> std::result::Result<Val, String> {
    OFFER.with_borrow_mut(|offer| {
        let offer = offer.as_mut().ok_or("KS_TEST_ONLY")?;
        offer.ask(request).map_err(|error| {
            let code = code_of(&error).to_owned();
            offer.broken = Some(error);
            code
        })
    })
}

impl Offer {
    fn ask(&mut self, request: &str) -> Result<Val> {
        let io = |_| diagnostic("KS_IO", "Cannot reach the program of the project");
        let (near, far) = pair().map_err(io)?;
        if self.app.is_none() {
            let root = self.root.clone().ok_or_else(missing)?;
            self.app = Some(App::start(root, self.grants.clone(), self.locked).map_err(io)?);
        }
        let app = self.app.as_ref().unwrap();
        let sent = app.ask.as_ref().is_some_and(|ask| ask.send(far).is_ok());
        let (answer, ended) = if sent {
            app.exchange(near, request)
        } else {
            (None, app.ended.recv().ok())
        };
        let ended = ended.unwrap_or_else(|| Ended {
            output: String::new(),
            failure: Some(missing()),
            broken: true,
        });
        if ended.broken {
            // The next one starts it again.
            self.app = None;
            return Err(ended.failure.unwrap_or_else(missing));
        }
        if !ended.output.is_empty() || ended.failure.is_some() {
            let line = request.lines().next().unwrap_or_default();
            let mut line = json!({"request":&line[..line.floor_char_boundary(LINE)]});
            if !ended.output.is_empty() {
                line["output"] = json!(ended.output);
            }
            if let Some(mut failure) = ended.failure {
                codes::enrich(&mut failure);
                line["diagnostic"] = failure;
            }
            self.asked.push(line);
            self.bound();
        }
        let answer = answer.ok_or_else(|| {
            let message = "The answer is larger than a test can hold";
            diagnostic("KS_VALUE_LIMIT", message)
        })?;
        parts(answer)
    }

    /// A case may ask very often. The last requests stay, and those that failed
    /// longest. Together they keep as much output as a case does of its own.
    fn bound(&mut self) {
        if self.asked.len() > ASKED {
            let printed = |line: &Value| line["diagnostic"].is_null();
            let first = self.asked.iter().position(printed).unwrap_or(0);
            self.asked.remove(first);
        }
        let mut left = PRINTED;
        for line in self.asked.iter_mut().rev() {
            let Some(output) = line["output"].as_str() else {
                continue;
            };
            let kept = end(output, left);
            left -= kept.len();
            if kept.len() < output.len() {
                line["output"] = json!(kept);
                line["outputTruncated"] = json!(true);
            }
        }
    }
}

impl App {
    fn start(root: PathBuf, grants: Vec<String>, locked: bool) -> std::io::Result<Self> {
        let (ask, asked) = channel();
        let (told, ended) = channel();
        let kept = crate::log::kept::share();
        let thread = thread::Builder::new()
            .stack_size(crate::runtime::STACK)
            .spawn(move || {
                crate::log::kept::follow(kept);
                serve(&root, &grants, locked, &asked, &told);
            })?;
        Ok(Self {
            ask: Some(ask),
            ended,
            thread: Some(thread),
        })
    }

    /// Writes the request and reads until the program closes. None when the
    /// answer is too large. What it left unread is no fault of the client.
    fn exchange(&self, near: TcpStream, request: &str) -> (Option<Vec<u8>>, Option<Ended>) {
        let mut answer = Some(Vec::new());
        let mut ended = None;
        thread::scope(|scope| {
            scope.spawn(|| (&near).write_all(request.as_bytes()));
            let _ = near.set_read_timeout(Some(Duration::from_millis(20)));
            let mut since = None;
            let mut chunk = [0; 16 * 1024];
            loop {
                match (&near).read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        let bytes = answer.as_mut().unwrap();
                        bytes.extend_from_slice(&chunk[..n]);
                        if bytes.len() > HEAD + BODY {
                            answer = None;
                            break;
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                        ) =>
                    {
                        if since.is_none() {
                            match self.ended.try_recv() {
                                Ok(found) => ended = Some(found),
                                Err(TryRecvError::Empty) => continue,
                                Err(TryRecvError::Disconnected) => {}
                            }
                        }
                        // It can end with the connection open, after an upgrade.
                        if since.get_or_insert_with(Instant::now).elapsed() > OPEN {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            // Ends the writer too when nobody reads the rest of the request.
            let _ = near.shutdown(std::net::Shutdown::Both);
        });
        drop(near);
        (answer, ended.or_else(|| self.ended.recv().ok()))
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // Without another request its loop ends.
        self.ask = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Both ends of a connection of this process with itself.
fn pair() -> std::io::Result<(TcpStream, TcpStream)> {
    let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let near = TcpStream::connect(door.local_addr()?)?;
    let own = near.local_addr()?;
    // Another process of this machine can only knock while the door is there.
    for _ in 0..16 {
        let (far, peer) = door.accept()?;
        if peer == own {
            return Ok((near, far));
        }
    }
    Err(ErrorKind::ConnectionRefused.into())
}

fn parts(mut head: Vec<u8>) -> Result<Val> {
    const END: &[u8] = b"\r\n\r\n";
    let end = head.windows(END.len()).position(|part| part == END);
    let body = match end {
        Some(end) => head.split_off(end + END.len()),
        None => std::mem::take(&mut head),
    };
    let large = || {
        diagnostic(
            "KS_VALUE_LIMIT",
            "The answer is larger than a test can hold",
        )
    };
    if head.len() > HEAD || body.len() > BODY {
        return Err(large());
    }
    let head = String::from_utf8(head)
        .map_err(|_| diagnostic("KS_UTF8", "The head of the answer is not text"))?;
    Ok(Val::Map(crate::gc::Shared::new(
        crate::values::Entries::from([
            ("head".into(), Val::Str(head.into())),
            ("body".into(), Val::Bytes(body.into())),
        ]),
    )))
}

fn code_of(error: &Value) -> &str {
    error["code"].as_str().unwrap_or("KS_IO")
}

fn missing() -> Value {
    diagnostic(
        "KS_TEST_APP",
        "The project has no program that waits for a request",
    )
}

/// As `kscript serve` loads it for development.
fn load(root: &Path, locked: bool) -> Result<compiler::Compiled> {
    modules::environment::mode(modules::environment::Mode::Test);
    let file = crate::entry::resolve(root, false)?.ok_or_else(missing)?;
    let graph = modules::load(Path::new(&file), true)?;
    modules::lock_auto(&graph, locked)?;
    let mut code = compiler::compile(&graph)?;
    code.program.arm_reads();
    code.program.lend();
    Ok(code)
}

fn serve(
    root: &Path,
    grants: &[String],
    locked: bool,
    asked: &Receiver<TcpStream>,
    told: &Sender<Ended>,
) {
    let last = Cell::new(None);
    let run = || {
        let code = load(root, locked)?;
        if !crate::receives(&code.program) {
            return Err(missing());
        }
        let next = || {
            // The run before this one is over, whatever it left open.
            if let Some(ended) = last.take() {
                let _ = told.send(ended);
            }
            asked.recv().ok()
        };
        let execute = || {
            let mut output = Output::held();
            let result = code.program.run_to(
                &mut output,
                #[cfg(feature = "debug")]
                None,
            );
            let failure = result.err().map(|fault| code.diagnostic(fault));
            last.set(Some(Ended {
                output: output.text,
                failure: failure.clone(),
                broken: false,
            }));
            failure.map_or(Ok(()), Err)
        };
        system::asked(grants, next, execute, code_of)
            .map_err(|code| diagnostic(&code, "Cannot start the program of the project"))?
    };
    // Its loop ends without a request, or when a run did not take one.
    let failure = run().err();
    let output = last.take().map(|ended| ended.output).unwrap_or_default();
    let _ = told.send(Ended {
        output,
        failure: Some(failure.unwrap_or_else(missing)),
        broken: true,
    });
}
