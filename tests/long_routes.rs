//! `->timeout(30s)`: a route that may take longer than five seconds, the worker
//! it never takes from other requests, and the visitor who leaves.
#![cfg(feature = "host")]
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const ROUTES: &str = r#"
export interface State { path: string, want: string }
export fn block(want: string): State => {path: "", want: want}
export fn get(self: State, path: string): State => {path: path, want: self.want}
export fn modifyTimeout(self: State, time: duration): State => self
export fn matches(self: State): bool => self.path == self.want
export fn handle(self: State, value: string): string => value
export fn finish(self: State): string => "miss"
"#;

const WEB: &str = r#"
export fn next(): map => hostSocket({op: "next"})
export fn reply(text: string): bool => hostSend(text, "")
export fn nap(args: list<string>): map => hostProcess(args, 1m)
export fn note(text: string): bool => hostPrintError(text)
"#;

const MAIN: &str = r#"import "kscript/routes" as routes
import "acme/web" as web

fn nap(ms: string): string {
    web.nap([ms])
    return "slept " + ms
}
fn long(): string => nap("8000")
fn endless(): string => nap("50000")
fn usual(): string => nap("8000")
fn probe(): string => "probe"
fn quick(): string => "quick"
// More steps than the usual time pays for.
fn busy(): string {
    var n = 0
    for i in 0..12000000 { n = (n + i) % 7 }
    return "busy"
}

let event = web.next()
let path = event->get("head", "")->split(" ")[1]
let answer = routes(path) {
    get("/long", long)->timeout(30s)
    get("/endless", endless)->timeout(1m)
    get("/probe", probe)->timeout(30s)
    get("/after", probe)->timeout(30s)
    get("/usual", usual)
    get("/quick", quick)
    get("/busy", busy)->timeout(30s)
    get("/spent", busy)
}
let size = answer->utf8Bytes().length
web.reply("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n" + answer)
if path == "/after" {
    web.nap(["1500"])
    web.note("went on")
}
"#;

const APP: &str = r#"{"schemaVersion":1,"dependencies":{
    "acme/web":{"path":"web","host":["listen","exec"]},
    "kscript/routes":{"path":"routes"}}}"#;

// A package with a block library of its own.
const SLOW: &str = r#"import "./blocks.kscript" as blocks
fn nothing(): string => "x"
export fn lift(): string {
    return blocks("/x") {
        get("/x", nothing)->timeout(15m)
    }
}
"#;

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-long-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("web")).unwrap();
        let project = Self(root);
        project.write(
            "web/kscript.json",
            &json!({"schemaVersion":1,"kind":"library","name":"acme/web","version":"1.0.0",
                "exports":{".":"index.kscript"},"dependencies":{}})
            .to_string(),
        );
        project.write("web/index.kscript", WEB);
        project.write("kscript.json", APP);
        fs::create_dir_all(project.0.join("routes")).unwrap();
        project.write(
            "routes/kscript.json",
            &json!({"schemaVersion":1,"kind":"library","name":"kscript/routes","version":"1.0.0",
                "exports":{".":"index.kscript"},"dependencies":{}})
            .to_string(),
        );
        project.write("routes/index.kscript", ROUTES);
        project.write("main.kscript", MAIN);
        project.write(
            "sleep.rs",
            "fn main() { let ms = std::env::args().nth(1).map_or(0, |a| a.parse().unwrap()); \
             std::thread::sleep(std::time::Duration::from_millis(ms)); }",
        );
        let build = Command::new("rustc")
            .current_dir(&project.0)
            .args(["--edition=2024", "sleep.rs", "-o"])
            .arg(project.helper())
            .output()
            .unwrap();
        assert!(build.status.success(), "{build:?}");
        // A new executable can start slowly. Do not spend a limit on that.
        assert!(Command::new(project.helper()).status().unwrap().success());
        project.cli(&["lock", "main.kscript"]);
        project
    }
    fn helper(&self) -> PathBuf {
        self.0
            .join(format!("sleeper{}", std::env::consts::EXE_SUFFIX))
    }
    fn write(&self, file: &str, text: &str) {
        fs::write(self.0.join(file), text).unwrap();
    }
    fn command(&self, program: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args);
        command
    }
    fn cli(&self, args: &[&str]) -> Value {
        let kscript = Path::new(env!("CARGO_BIN_EXE_kscript"));
        let output = self.command(kscript, args).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
    }
    // The server and what it said as it started.
    fn serve(&self, program: &Path, args: &[&str], more: &[&str]) -> Server {
        let helper = self.helper();
        let mut command = self.command(program, args);
        command
            .args(["--listen", "127.0.0.1:0", "--exec"])
            .arg(&helper)
            .args(more)
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let _ = sender.send(line);
            }
        });
        let mut said = vec![];
        let address = loop {
            let line = lines.recv_timeout(Duration::from_secs(60)).unwrap();
            said.push(line.clone());
            if let Some(address) = line.strip_prefix("LISTENING ") {
                break address.parse().unwrap();
            }
        };
        while let Ok(line) = lines.recv_timeout(Duration::from_millis(500)) {
            said.push(line);
        }
        Server {
            child,
            address,
            said,
            lines,
        }
    }
    fn run(&self, more: &[&str]) -> Server {
        let kscript = Path::new(env!("CARGO_BIN_EXE_kscript"));
        self.serve(kscript, &["serve", "main.kscript"], more)
    }
}

struct Server {
    child: Child,
    address: SocketAddr,
    said: Vec<String>,
    lines: mpsc::Receiver<String>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if thread::panicking() {
            eprintln!("server said: {:?}", self.said);
        }
    }
}

impl Server {
    // Whether the start names this many workers.
    fn workers(&self, count: usize) -> bool {
        let field = format!(" workers={count}");
        self.said.iter().any(|line| line.ends_with(&field))
    }
    fn ask(&self, path: &str) -> TcpStream {
        let mut stream = TcpStream::connect(self.address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(40)))
            .unwrap();
        write!(stream, "GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
        stream
    }
    fn get(&self, path: &str) -> String {
        answer(self.ask(path))
    }
}

fn answer(mut stream: TcpStream) -> String {
    let mut text = String::new();
    let _ = stream.read_to_string(&mut text);
    text
}

fn busy(answer: &str) -> bool {
    answer.starts_with("HTTP/1.1 503 ") && answer.contains("\r\nRetry-After: ")
}

// Long enough for the request before to be at work.
fn settle() {
    thread::sleep(Duration::from_millis(700));
}

fn one_long_request_leaves_the_rest_served(server: &Server) {
    assert!(server.workers(2), "{:?}", server.said);
    let started = Instant::now();
    let first = server.ask("/long");
    settle();
    // The second long one would take the last worker.
    let second = server.get("/long");
    assert!(busy(&second), "{second}");
    let quick = server.get("/quick");
    assert!(quick.ends_with("quick"), "{quick}");
    assert!(started.elapsed() < Duration::from_secs(6));
    let first = answer(first);
    assert!(first.ends_with("slept 8000"), "{first}");
    assert!(started.elapsed() > Duration::from_secs(7));
    freed(server);
}

#[test]
fn a_longer_time_limit_has_more_steps() {
    let project = Project::new("steps");
    let server = project.run(&[]);
    let spent = server.get("/spent");
    assert!(spent.starts_with("HTTP/1.1 500"), "{spent}");
    let paid = server.get("/busy");
    assert!(paid.ends_with("busy"), "{paid}");
}

#[test]
fn a_long_route_runs_past_five_seconds_and_never_takes_the_last_worker() {
    let project = Project::new("serve");
    let server = project.run(&[]);
    one_long_request_leaves_the_rest_served(&server);
    // A route that asks for nothing keeps its five seconds.
    let usual = server.get("/usual");
    assert!(usual.starts_with("HTTP/1.1 500 "), "{usual}");
}

#[test]
fn a_built_program_keeps_the_same_rules() {
    let project = Project::new("built");
    let exe = format!("long{}", std::env::consts::EXE_SUFFIX);
    let mode = if cfg!(feature = "fast-build") {
        "--fast"
    } else {
        "--native"
    };
    project.cli(&["build", "main.kscript", "--out", &exe, mode, "--locked"]);
    let server = project.serve(&project.0.join(exe), &["--serve"], &[]);
    one_long_request_leaves_the_rest_served(&server);
}

#[test]
fn two_long_requests_and_a_short_one_with_three_workers() {
    let project = Project::new("three");
    let server = project.run(&["--workers", "3"]);
    assert!(server.workers(3), "{:?}", server.said);
    let long = [server.ask("/long"), server.ask("/long")];
    settle();
    let third = server.get("/probe");
    assert!(busy(&third), "{third}");
    let quick = server.get("/quick");
    assert!(quick.ends_with("quick"), "{quick}");
    for request in long {
        let text = answer(request);
        assert!(text.ends_with("slept 8000"), "{text}");
    }
}

#[test]
fn work_after_the_answer_goes_on_when_the_visitor_closes() {
    let project = Project::new("after");
    let server = project.run(&[]);
    let text = server.get("/after");
    assert!(text.ends_with("probe"), "{text}");
    let next = server.lines.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(next.contains("went on"), "{next}");
}

#[test]
fn a_visitor_who_left_frees_the_worker() {
    let project = Project::new("left");
    let server = project.run(&[]);
    let gone = server.ask("/endless");
    settle();
    assert!(busy(&server.get("/probe")));
    drop(gone);
    freed(&server);
}

// A long request holds its place until its worker is done, which can be after
// the client has the answer. So the next one asks again while it hears 503.
fn once_free(mut request: impl FnMut() -> String) -> String {
    let asked = Instant::now();
    loop {
        let text = request();
        if !busy(&text) {
            return text;
        }
        assert!(asked.elapsed() < Duration::from_secs(5), "{text}");
        thread::sleep(Duration::from_millis(100));
    }
}

// A request for `/sort` that is at its sort. A long request holds its place
// until its worker is done, so one that follows another is told the server is
// busy and, as with `once_free`, is asked again.
fn sorting(server: &Server) -> TcpStream {
    let first_asked = Instant::now();
    loop {
        let stream = server.ask("/sort");
        stream.set_nonblocking(true).unwrap();
        let asked = Instant::now();
        let mut said = vec![];
        loop {
            if let Ok(line) = server.lines.recv_timeout(Duration::from_millis(50)) {
                if line.contains("sorting") {
                    return stream;
                }
                said.push(line);
            }
            // Nothing is answered while it sorts, so an answer is a refusal.
            if stream.peek(&mut [0]).is_ok() {
                break;
            }
            assert!(asked.elapsed() < Duration::from_secs(30), "{said:?}");
        }
        stream.set_nonblocking(false).unwrap();
        let text = answer(stream);
        assert!(busy(&text), "{text} {said:?}");
        assert!(first_asked.elapsed() < Duration::from_secs(5), "{text}");
        thread::sleep(Duration::from_millis(100));
    }
}

// The place of a long request is free again.
fn freed(server: &Server) {
    let next = once_free(|| server.get("/probe"));
    assert!(next.ends_with("probe"), "{next}");
}

#[test]
fn a_visitor_who_sent_more_and_left_frees_the_worker() {
    let project = Project::new("more");
    let server = project.run(&[]);
    let mut gone = server.ask("/endless");
    settle();
    gone.write_all(b"x").unwrap();
    settle();
    drop(gone);
    freed(&server);
}

#[test]
fn a_request_has_more_time_only_once_it_is_all_in() {
    let project = Project::new("whole");
    let server = project.run(&[]);
    let send = |rest: &str| {
        let mut stream = TcpStream::connect(server.address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(40)))
            .unwrap();
        write!(stream, "POST /long HTTP/1.1\r\nHost: localhost\r\n{rest}").unwrap();
        stream
    };
    // A body that the host does not read on its own, of which a part came.
    let part = send("Content-Length: 2000000\r\n\r\nx");
    settle();
    let next = server.get("/probe");
    assert!(next.ends_with("probe"), "{next}");
    let text = answer(part);
    assert!(text.starts_with("HTTP/1.1 500 "), "{text}");
    for whole in [
        "Content-Length: 1\r\n\r\nx",
        "Transfer-Encoding: chunked\r\n\r\n1\r\nx\r\n0\r\n\r\n",
    ] {
        let text = once_free(|| answer(send(whole)));
        assert!(text.ends_with("slept 8000"), "{text}");
    }
}

#[test]
fn the_limit_for_each_visitor_counts_a_long_request() {
    let project = Project::new("visitor");
    let server = project.run(&["--socket-per-ip", "1"]);
    let started = Instant::now();
    let first = server.ask("/long");
    settle();
    // This address has its one connection, so the next gets no turn yet.
    let second = server.get("/quick");
    assert!(
        !second.ends_with("quick") || started.elapsed() > Duration::from_secs(7),
        "{second}"
    );
    assert!(answer(first).ends_with("slept 8000"));
}

#[test]
fn one_worker_written_by_hand_is_refused_at_the_start() {
    let project = Project::new("one");
    let helper = project.helper();
    let kscript = Path::new(env!("CARGO_BIN_EXE_kscript"));
    let mut command = project.command(kscript, &["serve", "main.kscript"]);
    command
        .args(["--workers", "1", "--listen", "127.0.0.1:0", "--exec"])
        .arg(helper);
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(!said.contains("LISTENING "), "{said}");
}

#[test]
fn a_program_without_such_a_route_keeps_one_worker() {
    let project = Project::new("without");
    let source = MAIN
        .replace("->timeout(30s)", "")
        .replace("->timeout(1m)", "");
    project.write("main.kscript", &source);
    project.cli(&["lock", "main.kscript"]);
    let server = project.run(&["--workers", "1"]);
    assert!(!server.said.iter().any(|line| line.contains(" workers=")));
    assert!(server.get("/quick").ends_with("quick"));
}

#[test]
fn a_route_time_is_written_out_once_and_at_most_fifteen_minutes() {
    let project = Project::new("written");
    for (wrong, code) in [
        ("->timeout(16m)", "KS_SIGNATURE"),
        ("->timeout(0s)", "KS_SIGNATURE"),
        ("->timeout(limit)", "KS_SIGNATURE"),
        ("->timeout(30)", "KS_SIGNATURE"),
        ("->timeout(30s, 1m)", "KS_SIGNATURE"),
        ("->timeout(30s)->timeout(1m)", "KS_DUPLICATE"),
    ] {
        let source = MAIN
            .replacen("->timeout(30s)", wrong, 1)
            .replace("let event", "let limit = 30s\nlet event");
        project.write("main.kscript", &source);
        let kscript = Path::new(env!("CARGO_BIN_EXE_kscript"));
        let output = project
            .command(kscript, &["check", "main.kscript", "--json"])
            .output()
            .unwrap();
        let data: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(data["diagnostics"][0]["code"], code, "{wrong}: {data}");
    }
}

#[test]
fn a_package_gives_no_request_more_time() {
    let project = Project::new("package");
    fs::create_dir_all(project.0.join("slow")).unwrap();
    project.write(
        "slow/kscript.json",
        &json!({"schemaVersion":1,"kind":"library","name":"acme/slow","version":"1.0.0",
            "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}})
        .to_string(),
    );
    project.write("slow/blocks.kscript", ROUTES);
    project.write("slow/index.kscript", SLOW);
    project.write(
        "kscript.json",
        &APP.replace("}}}", "},\"acme/slow\":{\"path\":\"slow\"}}}"),
    );
    let source = MAIN
        .replace(
            "fn usual(): string => nap(\"8000\")",
            "fn usual(): string {\n    let lifted = slow.lift()\n    return nap(\"8000\")\n}",
        )
        .replace(
            "import \"acme/web\" as web",
            "import \"acme/web\" as web\nimport \"acme/slow\" as slow",
        );
    project.write("main.kscript", &source);
    project.cli(&["lock", "main.kscript"]);
    let server = project.run(&[]);
    let usual = server.get("/usual");
    assert!(usual.starts_with("HTTP/1.1 500 "), "{usual}");
}

#[test]
fn a_package_cannot_write_a_time_on_the_applications_routes() {
    let project = Project::new("written-by-package");
    fs::create_dir_all(project.0.join("slow")).unwrap();
    project.write(
        "slow/kscript.json",
        &json!({"schemaVersion":1,"kind":"library","name":"acme/slow","version":"1.0.0",
            "exports":{".":"index.kscript"},
            "dependencies":{"kscript/routes":{"shared":true}}})
        .to_string(),
    );
    project.write(
        "slow/index.kscript",
        &SLOW.replace("./blocks.kscript", "kscript/routes"),
    );
    project.write(
        "kscript.json",
        &APP.replace("}}}", "},\"acme/slow\":{\"path\":\"slow\"}}}"),
    );
    let source = MAIN.replace(
        "import \"acme/web\" as web",
        "import \"acme/web\" as web\nimport \"acme/slow\" as slow",
    );
    project.write("main.kscript", &source);
    let kscript = Path::new(env!("CARGO_BIN_EXE_kscript"));
    let output = project
        .command(kscript, &["lock", "main.kscript"])
        .output()
        .unwrap();
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["diagnostics"][0]["code"], "KS_SIGNATURE", "{data}");
}

/// A set whose sorting takes long, so that the request ends in the middle of it.
const SORTING: &str = r#"struct P { big: list<string>, z: int }
fn sorting(): string {
    let big = "x,"->repeat(200)->split(",")
    // Doubled, not pushed: each push would count the whole list as steps.
    var all: list<P> = []
    var n = 0
    while n < 250 {
        all->push(P(big: big, z: n * 79 % 251))
        n += 1
    }
    // Few items, so that a slow runner is soon at the sort.
    while all.length < 1000 {
        all = [all, all]->flatten()
    }
    web.note("sorting")
    // Many times over, so that an optimised build is still at it as well.
    var rounds = 0
    var length = 0
    while rounds < 120 {
        let kept: set<P> = all
        length = kept.length
        rounds += 1
    }
    web.note("sorted")
    return "{length}"
}
"#;

#[test]
fn a_visitor_who_leaves_while_a_set_is_sorted_ends_only_that_request() {
    let project = Project::new("sorting");
    let source = MAIN
        .replace(
            "let event = web.next()",
            &format!("{SORTING}let event = web.next()"),
        )
        .replace(
            "    get(\"/quick\", quick)\n",
            "    get(\"/quick\", quick)\n    get(\"/sort\", sorting)->timeout(1m)\n",
        );
    project.write("main.kscript", &source);
    project.cli(&["lock", "main.kscript"]);
    let server = project.run(&[]);
    for _ in 0..3 {
        let gone = sorting(&server);
        // The sort is at work, and the visitor leaves in the middle of it.
        settle();
        drop(gone);
        freed(&server);
        // It ended inside the sort and not after it.
        let said: Vec<String> = server.lines.try_iter().collect();
        assert!(!said.iter().any(|line| line.contains("sorted")), "{said:?}");
    }
    assert!(server.get("/quick").ends_with("quick"));
}

/// Routes where one runs a function into the recursion limit and the next calls
/// a stored function value on the same thread.
const DEEP: &str = r#"fn deep(): string {
    var n = 0
    fn down(x: int): int {
        n += 1
        return down(x + 1)
    }
    return "{down(0)}"
}
fn after(): string {
    let held: list<function> = [fn(a: int): int => a + 1]
    return "after {held[0](1)}"
}
"#;

#[test]
fn a_native_site_serves_on_after_a_call_met_the_recursion_limit() {
    let project = Project::new("deep");
    // No route sets a time of its own, so one worker serves both.
    let source = MAIN
        .replace(
            "let event = web.next()",
            &format!("{DEEP}let event = web.next()"),
        )
        .replace("->timeout(30s)", "")
        .replace("->timeout(1m)", "")
        .replace(
            "    get(\"/quick\", quick)\n",
            "    get(\"/quick\", quick)\n    get(\"/deep\", deep)\n    get(\"/then\", after)\n",
        );
    project.write("main.kscript", &source);
    project.cli(&["lock", "main.kscript"]);
    let exe = format!("deep{}", std::env::consts::EXE_SUFFIX);
    project.cli(&[
        "build",
        "main.kscript",
        "--out",
        &exe,
        "--native",
        "--locked",
    ]);
    let server = project.serve(&project.0.join(exe), &["--serve"], &[]);
    for _ in 0..3 {
        let deep = once_free(|| server.get("/deep"));
        assert!(deep.starts_with("HTTP/1.1 500 "), "{deep}");
        let next = once_free(|| server.get("/then"));
        assert!(next.ends_with("after 2"), "{next}");
    }
}
