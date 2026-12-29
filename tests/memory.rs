//! One memory budget for the whole process (docs/security.md, "Memory
//! budget"): a program that asks for more ends with `KS_MEMORY`, whatever
//! holds the memory and in every kind of build, and the process goes on.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(label: &str, source: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-memory-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        fs::write(root.join("main.kscript"), source).unwrap();
        Self(root)
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap()
    }

    fn run(&self, memory: &str) -> Output {
        self.cli(&["run", "main.kscript", "--memory", memory])
    }

    /// The program as each kind of standalone build this CLI can make.
    fn builds(&self) -> Vec<PathBuf> {
        let kinds: &[&[&str]] = if cfg!(feature = "fast-build") {
            &[&["--native"], &["--fast"]]
        } else {
            &[&[]]
        };
        let build = |(i, kind): (usize, &&[&str])| {
            let name = format!("app{i}{}", std::env::consts::EXE_SUFFIX);
            let args = [&["build", "main.kscript", "--out", &name], *kind].concat();
            let output = self.cli(&args);
            assert!(output.status.success(), "{output:?}");
            self.0.join(name)
        };
        kinds.iter().enumerate().map(build).collect()
    }
}

fn start(program: &Path, args: &[&str]) -> Output {
    Command::new(program).args(args).output().unwrap()
}

/// The code a run ended with, from its diagnostic or a standalone's stop.
fn code(output: &Output) -> String {
    assert!(!output.status.success(), "{output:?}");
    match serde_json::from_slice::<serde_json::Value>(&output.stdout) {
        Ok(answer) => answer["diagnostics"][0]["code"]
            .as_str()
            .unwrap()
            .to_owned(),
        Err(_) => {
            let text = String::from_utf8_lossy(&output.stderr);
            text.split_whitespace().next().unwrap_or("").to_owned()
        }
    }
}

fn echoed(output: &Output) -> String {
    assert!(output.status.success(), "{output:?}");
    let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    answer["result"]["output"].as_str().unwrap().to_owned()
}

/// Every value here is far inside its own limits. Only the total is not.
const HOARDS: [(&str, &str); 7] = [
    ("lists", "kept[i] = hold(big->reverse())"),
    ("bytes", "kept[i] = hold(wide(i)->toBytes())"),
    ("captures", "kept[i] = hold(wide(i))"),
    ("hidden", "kept[i] = hold(wide(i)->hide())"),
    ("parsed", "kept[i] = hold(json->parseJson())"),
    ("nested", "kept[i] = hold(hold(hold(wide(i))))"),
    ("recursion", "let _ = deep(250)"),
];

fn hoard(step: &str) -> String {
    format!(
        "fn hold(x: any) {{ return fn() => x }}
fn wide(n: int): string => \"{{'a'->repeat(100000)}}{{n}}\"
fn deep(n: int): int {{
    let mine = wide(n)
    if n == 0 {{ return 0 }}
    return deep(n - 1) + mine.length
}}
let json = \"[{{'1,'->repeat(9000)}}1]\"
var big: list = []
for i in 0..5000 {{ big[i] = i }}
var kept: list = []
for i in 0..9000 {{ {step} }}
echo 'zq9end'
"
    )
}

#[test]
fn the_budget_holds_whatever_takes_the_memory() {
    for (label, step) in HOARDS {
        let project = Project::new(label, &hoard(step));
        let output = project.run("24MB");
        assert_eq!(code(&output), "KS_MEMORY", "{label}");
        assert!(!String::from_utf8_lossy(&output.stdout).contains("zq9end"));
    }
}

#[test]
fn a_standalone_build_has_the_same_budget() {
    let project = Project::new("standalone", &hoard(HOARDS[2].1));
    for program in project.builds() {
        let output = start(&program, &["--memory", "24MB"]);
        assert_eq!(code(&output), "KS_MEMORY", "{program:?}");
        let refused = start(&program, &["--memory", "1MB"]);
        assert_eq!(code(&refused), "KS_MEMORY_BUDGET", "{program:?}");
        let late = start(&program, &["--gc-stats", "--memory", "24MB"]);
        assert!(!late.status.success(), "{program:?}");
        assert!(String::from_utf8_lossy(&late.stderr).contains("KS_MEMORY"));
        let refused = start(&program, &["--memory"]);
        assert_eq!(code(&refused), "KS_MEMORY_BUDGET", "{program:?}");
    }
}

const REUSE: &str = "fn wide(n: int): string => \"{'a'->repeat(100000)}{n}\"
fn deep(n: int): int {
    let mine = wide(n)
    if n == 0 { return 0 }
    return deep(n - 1) + mine.length
}
var total = 0
for i in 0..200 { total = total + deep(40) }
echo total > 0
";

// About 800 MB in all, 4 MB at a time.
#[test]
fn memory_that_is_let_go_is_used_again() {
    let project = Project::new("reuse", REUSE);
    assert_eq!(echoed(&project.run("16MB")), "true");
    for program in project.builds() {
        let output = start(&program, &["--memory", "16MB"]);
        assert!(output.status.success(), "{output:?}");
    }
}

#[test]
fn no_handler_catches_it() {
    let source = "fn hold(x: any) { return fn() => x }
fn hoard(text: string): string {
    var kept: list = []
    for i in 0..9000 { kept[i] = hold(\"{'a'->repeat(100000)}{i}\") }
    return 'zq9kept'
}
interface Row {
    a: int
}
let row = '{\"a\":1}'
let text = \"[{\"{row},\"->repeat(9000)}{row}]\"
fn parse(text: string): string {
    var kept: list = []
    for i in 0..9000 {
        let rows: list<Row> = text->parseJson() catch => []
        kept[i] = hold(text->parseJson())
    }
    return 'zq9kept'
}
let first = STEP(text) catch => 'zq9caught'
echo first
";
    for step in ["hoard", "parse"] {
        let project = Project::new(step, &source.replace("STEP", step));
        let output = project.run("24MB");
        assert_eq!(code(&output), "KS_MEMORY", "{output:?}");
        assert!(!String::from_utf8_lossy(&output.stdout).contains("zq9"));
        for program in project.builds() {
            let output = start(&program, &["--memory", "24MB"]);
            assert_eq!(code(&output), "KS_MEMORY", "{program:?}");
        }
    }
}

#[test]
fn a_budget_that_cannot_work_is_refused_before_anything_runs() {
    let project = Project::new("refused", "echo 'zq9marker'\n");
    for bad in ["1MB", "15MB", "0MB", "64", "64mb", "1.5GB", "9999GB"] {
        let output = project.run(bad);
        assert_eq!(code(&output), "KS_MEMORY_BUDGET", "{bad}");
        assert!(!String::from_utf8_lossy(&output.stdout).contains("zq9marker"));
    }
    assert_eq!(echoed(&project.run("16MB")), "zq9marker");
}

// Past what there is, the system would end the process at some later moment.
// Only Linux says how much a machine has without a call to the system. The
// limit of a container is held by `tools/soak.py`.
#[cfg(target_os = "linux")]
#[test]
fn a_budget_above_the_machine_is_refused() {
    // Something to work out: `--fast` keeps no budget for a fixed text.
    let source = "let made = [1, 2]->map(fn(n) => \"zq9marker{n}\")\necho made[0]\n";
    let project = Project::new("machine", source);
    let ends = |output: Output| {
        assert_eq!(code(&output), "KS_MEMORY_BUDGET");
        assert!(!String::from_utf8_lossy(&output.stdout).contains("zq9marker"));
    };
    // The largest size the flag takes at all.
    ends(project.run("1024GB"));
    for program in project.builds() {
        ends(start(&program, &["--memory", "1024GB"]));
        assert!(start(&program, &["--memory", "16MB"]).status.success());
    }
}

/// Each call keeps sixty lists.
fn endless() -> String {
    let lists: String = (0..60)
        .map(|i| format!("    let v{i} = [n, {i}]->map(fn(x) => x + n)\n"))
        .collect();
    let kept: String = (0..60)
        .map(|i| format!("    sum = sum + v{i}[0]\n"))
        .collect();
    format!(
        "fn endless(n: int): int {{\n{lists}    var sum = endless(n + 1)\n{kept}    return sum\n}}\n"
    )
}

#[test]
fn calls_without_end_are_an_error() {
    let source = format!("{}echo endless(0)\n", endless());
    let project = Project::new("endless", &source);
    let mut runs = vec![project.cli(&["run", "main.kscript"])];
    runs.extend(project.builds().iter().map(|build| start(build, &[])));
    for output in runs {
        assert_eq!(code(&output), "KS_RESOURCE_LIMIT");
    }
}

/// One function has half of the stack for itself, however it is called.
#[test]
fn a_function_too_large_for_its_stack_is_not_built() {
    let body = "    sum = sum + '{n}{n}{n}{n}'->trim().length\n";
    for (count, fits) in [(1000, true), (13000, false)] {
        let lines = body.repeat(count);
        let source = format!(
            "fn big(n: int): int {{\n    var sum = 0\n{lines}    return sum\n}}\necho big(1)\n"
        );
        let project = Project::new(&format!("large{count}"), &source);
        let output = project.cli(&["emit-rust", "main.kscript"]);
        assert_eq!(output.status.success(), fits);
        assert!(fits || code(&output) == "KS_NATIVE_LIMIT");
    }
}

#[cfg(feature = "host")]
mod service {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpStream,
        process::{Child, Stdio},
        time::Duration,
    };

    struct Server(Child, String);

    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// The application in tests/fixtures/memory, which tools/soak.py runs too:
    /// its requests choose what takes the memory.
    fn site(label: &str) -> Project {
        let site = Project::new(label, "");
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/memory");
        fs::create_dir(site.0.join("lib")).unwrap();
        for file in ["kscript.json", "lib/kscript.json", "lib/index.kscript"] {
            fs::copy(from.join(file), site.0.join(file)).unwrap();
        }
        // A granted program starts in its own folder.
        let blob = site.0.join("blob");
        fs::write(&blob, "x".repeat(900_000)).unwrap();
        let blob = blob.to_str().unwrap().replace('\\', "/");
        let main = fs::read_to_string(from.join("main.kscript")).unwrap();
        fs::write(site.0.join("main.kscript"), main.replace("BLOB", &blob)).unwrap();
        let locked = site.cli(&["lock", "main.kscript"]);
        assert!(locked.status.success(), "{locked:?}");
        site
    }

    /// A site whose `stay` holds its memory until this pipe is closed, or its
    /// five seconds are over.
    #[cfg(unix)]
    fn held_site(label: &str) -> (Project, PathBuf, String) {
        let site = site(label);
        let pipe = site.0.join("held");
        assert!(
            Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );
        let main = site.0.join("main.kscript");
        let source = fs::read_to_string(&main).unwrap();
        let sleeps = "run([\"10\"])";
        assert_eq!(source.matches(sleeps).count(), 1);
        let waits = format!("run([\"{}\"])", pipe.display());
        fs::write(&main, source.replace(sleeps, &waits)).unwrap();
        let cat = fs::canonicalize("/bin/cat").unwrap();
        (site, pipe, cat.to_str().unwrap().into())
    }

    /// Returns once `stay` has all its memory: only then is its pipe read.
    #[cfg(unix)]
    fn holds(pipe: &Path) -> fs::File {
        let (done, opened) = std::sync::mpsc::channel();
        let pipe = pipe.to_owned();
        std::thread::spawn(move || done.send(fs::File::create(pipe).unwrap()));
        opened.recv_timeout(Duration::from_secs(20)).unwrap()
    }

    /// It got no memory while the other held it, for five seconds `since` that
    /// one was sent.
    #[cfg(unix)]
    fn waited(reply: &str, since: Duration) {
        if reply.starts_with("HTTP/1.1 503 ") {
            assert!(reply.contains("\r\nRetry-After: "), "{reply}");
        } else {
            assert!(reply.contains("done "), "{reply}");
            assert!(since > Duration::from_millis(4900), "{since:?}");
        }
    }

    /// The application as it is deployed first, then in the VM.
    fn programs(site: &Project) -> Vec<Option<PathBuf>> {
        site.builds().into_iter().map(Some).chain([None]).collect()
    }

    fn serve(site: &Project, program: &Option<PathBuf>, flags: &[&str]) -> Server {
        let mut command = match program {
            Some(program) => Command::new(program),
            None => Command::new(env!("CARGO_BIN_EXE_kscript")),
        };
        if program.is_none() {
            command.args(["run", "main.kscript"]);
        }
        let mut child = command
            .current_dir(&site.0)
            .env_remove("KSCRIPT_ENV")
            .args(["--serve", "--listen", "127.0.0.1:0"])
            .args(flags)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut log = BufReader::new(child.stderr.take().unwrap()).lines();
        let address = log
            .by_ref()
            .map_while(Result::ok)
            .find_map(|line| line.strip_prefix("LISTENING ").map(str::to_owned))
            .unwrap();
        std::thread::spawn(move || log.map_while(Result::ok).count());
        Server(child, address)
    }

    fn connect(server: &Server) -> TcpStream {
        let client = TcpStream::connect(&server.1).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        client
    }

    fn ask(server: &Server, path: &str) -> String {
        let mut client = connect(server);
        let head = format!("GET /{path} HTTP/1.1\r\nHost: x\r\n\r\n");
        client.write_all(head.as_bytes()).unwrap();
        let mut reply = String::new();
        let _ = client.read_to_string(&mut reply);
        reply
    }

    fn works(server: &Server, program: &Option<PathBuf>, path: &str) {
        let reply = ask(server, path);
        assert!(reply.contains("done "), "{path} {program:?} {reply}");
    }

    #[test]
    fn only_the_request_that_takes_too_much_fails() {
        let site = site("serve");
        for program in programs(&site) {
            let mut server = serve(&site, &program, &["--workers", "2", "--memory", "40MB"]);
            for (label, _) in HOARDS {
                std::thread::scope(|scope| {
                    let greedy = scope.spawn(|| ask(&server, &format!("{label}/9000")));
                    works(&server, &program, "deep/20");
                    let reply = greedy.join().unwrap();
                    // 503 when the other request had some of it just then.
                    let refused = ["HTTP/1.1 500 ", "HTTP/1.1 503 "];
                    let refused = refused.iter().any(|status| reply.starts_with(status));
                    assert!(refused, "{label} {program:?} {reply}");
                });
                works(&server, &program, "deep/20");
            }
            assert!(server.0.try_wait().unwrap().is_none(), "{program:?}");
        }
    }

    // Each needs more than its worker is sure of, and all of them together far
    // more than there is.
    #[test]
    fn requests_wait_for_each_other_to_let_go() {
        let site = site("queue");
        for program in programs(&site) {
            let server = serve(&site, &program, &["--workers", "4", "--memory", "64MB"]);
            std::thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(|| {
                        for _ in 0..10 {
                            works(&server, &program, "deep/120");
                        }
                    });
                }
            });
        }
    }

    /// One request keeps its memory, and another waits for it with the last
    /// worker.
    #[test]
    #[cfg(unix)]
    fn a_wait_for_memory_does_not_keep_the_last_worker() {
        let (site, pipe, cat) = held_site("worker");
        let flags = ["--workers", "2", "--memory", "64MB", "--exec", &cat];
        for program in programs(&site) {
            let server = serve(&site, &program, &flags);
            std::thread::scope(|scope| {
                scope.spawn(|| ask(&server, "stay/300"));
                let _held = holds(&pipe);
                let waits = scope.spawn(|| ask(&server, "deep/200"));
                std::thread::sleep(Duration::from_millis(150));
                let started = std::time::Instant::now();
                works(&server, &program, "small/1");
                assert!(started.elapsed() < Duration::from_secs(3), "{program:?}");
                let reply = waits.join().unwrap();
                assert!(reply.starts_with("HTTP/1.1 503 "), "{program:?} {reply}");
                assert!(reply.contains("\r\nRetry-After: "), "{program:?}");
            });
        }
    }

    /// One gives its worker away. The others go on waiting.
    #[test]
    #[cfg(unix)]
    fn one_wait_for_memory_is_enough_to_free_a_worker() {
        let (site, pipe, cat) = held_site("enough");
        let flags = ["--workers", "4", "--memory", "128MB", "--exec", &cat];
        for program in programs(&site) {
            let server = serve(&site, &program, &flags);
            std::thread::scope(|scope| {
                let first = std::time::Instant::now();
                // All that can be borrowed, so no other gets beyond its part.
                scope.spawn(|| ask(&server, "stay/600"));
                let _held = holds(&pipe);
                let begun = std::time::Instant::now();
                let waits: Vec<_> = (0..3)
                    .map(|_| {
                        let server = &server;
                        scope.spawn(move || {
                            let reply = ask(server, "deep/200");
                            (begun.elapsed(), first.elapsed(), reply)
                        })
                    })
                    .collect();
                std::thread::sleep(Duration::from_millis(150));
                works(&server, &program, "small/1");
                let mut early = 0;
                for wait in waits {
                    let (took, since, reply) = wait.join().unwrap();
                    waited(&reply, since);
                    // By itself a wait ends after 4.5 seconds.
                    early += usize::from(took < Duration::from_secs(4));
                }
                assert_eq!(early, 1, "{program:?}");
            });
        }
    }

    #[test]
    #[cfg(unix)]
    fn a_wait_that_ends_is_answered_with_another_time() {
        let (site, pipe, cat) = held_site("later");
        let flags = ["--workers", "2", "--memory", "64MB", "--exec", &cat];
        for program in programs(&site) {
            let server = serve(&site, &program, &flags);
            std::thread::scope(|scope| {
                let begun = std::time::Instant::now();
                let first = scope.spawn(|| ask(&server, "stay/300"));
                let _held = holds(&pipe);
                let reply = ask(&server, "deep/200");
                waited(&reply, begun.elapsed());
                first.join().unwrap();
            });
            works(&server, &program, "deep/200");
        }
    }

    #[test]
    #[cfg(unix)]
    fn a_wait_ends_for_the_one_that_goes_on() {
        let site = site("other");
        let sleep = fs::canonicalize("/bin/sleep").unwrap();
        let sleep = sleep.to_str().unwrap();
        let flags = ["--workers", "2", "--memory", "64MB", "--exec", sleep];
        for program in programs(&site) {
            let server = serve(&site, &program, &flags);
            // The other keeps what it has borrowed for longer than this can wait.
            works(&server, &program, "late/350");
            std::thread::scope(|scope| {
                let first = scope.spawn(|| ask(&server, "late/350"));
                std::thread::sleep(Duration::from_millis(200));
                let second = scope.spawn(|| ask(&server, "stay/250"));
                let reply = first.join().unwrap();
                assert!(reply.starts_with("HTTP/1.1 503 "), "{program:?} {reply}");
                second.join().unwrap();
            });
            // Each could work alone, and both would wait for the other.
            std::thread::scope(|scope| {
                let first = scope.spawn(|| works(&server, &program, "late/350"));
                std::thread::sleep(Duration::from_millis(200));
                let reply = ask(&server, "soon/350");
                assert!(reply.starts_with("HTTP/1.1 503 "), "{program:?} {reply}");
                first.join().unwrap();
            });
            // What never fits is not worth another try.
            let reply = ask(&server, "captures/9000");
            assert!(reply.starts_with("HTTP/1.1 500 "), "{program:?} {reply}");
        }
    }

    const UPGRADE: &str = "GET / HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\n\
        Connection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\
        Sec-WebSocket-Key: AAAAAAAAAAAAAAAAAAAAAA==\r\n\r\n";

    /// A WebSocket that has read what the application sends first.
    fn open(server: &Server) -> TcpStream {
        let mut client = connect(server);
        client.write_all(UPGRADE.as_bytes()).unwrap();
        let mut pushed = vec![0; 200_000];
        client.read_exact(&mut pushed).unwrap();
        client
    }

    /// The application with an answer to each message, which says that a worker
    /// took it.
    fn answering(label: &str) -> Project {
        let site = site(label);
        let main = site.0.join("main.kscript");
        let source = fs::read_to_string(&main).unwrap();
        let answer = "\nif event[\"kind\"] == \"message\" {\n    let _ = socket({\"op\": \"send\", \"socket\": event[\"socket\"], \"text\": \"ok\"})\n}\n";
        fs::write(&main, source + answer).unwrap();
        assert!(site.cli(&["lock", "main.kscript"]).status.success());
        site
    }

    fn message() -> Vec<u8> {
        let mut message = vec![0x81, 0xff];
        message.extend(900_000u64.to_be_bytes());
        message.extend([0; 4]);
        message.resize(message.len() + 900_000, b'a');
        message
    }

    fn answered(socket: &mut TcpStream) {
        // The end of what was sent first comes before it.
        let mut seen = Vec::new();
        while !seen.ends_with(b"\x81\x02ok") {
            let mut byte = [0];
            socket.read_exact(&mut byte).unwrap();
            seen.extend(byte);
        }
    }

    const SOCKETS: [&str; 4] = ["--memory", "48MB", "--socket-per-ip", "64"];

    #[test]
    fn an_idle_socket_keeps_nothing_of_its_last_message() {
        let site = answering("idle");
        for program in programs(&site) {
            let server = serve(&site, &program, &SOCKETS);
            let mut sockets: Vec<TcpStream> = (0..40).map(|_| open(&server)).collect();
            for socket in &mut sockets {
                socket.write_all(&message()).unwrap();
            }
            sockets.iter_mut().for_each(answered);
            works(&server, &program, "deep/200");
        }
    }

    // The messages are most of the budget together, and the request half of it.
    #[test]
    fn a_request_has_room_while_messages_wait() {
        let site = answering("backlog");
        for program in programs(&site) {
            let server = serve(&site, &program, &SOCKETS);
            let mut sockets: Vec<TcpStream> = (0..40).map(|_| open(&server)).collect();
            std::thread::scope(|scope| {
                let clients: Vec<_> = sockets
                    .iter_mut()
                    .map(|socket| {
                        scope.spawn(|| {
                            socket.write_all(&message()).unwrap();
                            answered(socket);
                        })
                    })
                    .collect();
                while !clients.iter().all(|client| client.is_finished()) {
                    works(&server, &program, "deep/200");
                }
            });
        }
    }

    /// Everything the host keeps for clients at once, at the smallest budget:
    /// large heads, bodies, messages, and replies and sockets nobody reads.
    #[test]
    fn small_requests_are_answered_beside_all_kinds_of_slow_clients() {
        let site = site("mixed");
        let begin = |client: &mut TcpStream, head: &str, size: usize| {
            // It ends when the host has what it wants.
            let limit = Some(Duration::from_millis(200));
            client.set_write_timeout(limit).unwrap();
            let _ = client.write_all(head.as_bytes());
            let _ = client.write_all(&vec![b'x'; size]);
        };
        for program in programs(&site) {
            let flags = ["--workers", "4", "--memory", "16MB"];
            let mut server = serve(&site, &program, &flags);
            let mut slow = Vec::new();
            std::thread::scope(|scope| {
                let clients: Vec<_> = (0..48)
                    .map(|i| {
                        let server = &server;
                        scope.spawn(move || {
                            let mut client = connect(server);
                            let large = format!(
                                "GET /small/1 HTTP/1.1\r\nA: {}\r\n\r\n",
                                "a".repeat(60_000)
                            );
                            match i % 4 {
                                0 => begin(&mut client, &large, 0),
                                1 => begin(
                                    &mut client,
                                    "POST /small/1 HTTP/1.1\r\nContent-Length: 900001\r\n\r\n",
                                    900_000,
                                ),
                                2 => begin(&mut client, "GET /page/1 HTTP/1.1\r\n\r\n", 0),
                                _ => begin(&mut client, UPGRADE, 0),
                            }
                            client
                        })
                    })
                    .collect();
                slow.extend(clients.into_iter().map(|client| client.join().unwrap()));
            });
            for _ in 0..5 {
                let started = std::time::Instant::now();
                works(&server, &program, "small/1");
                assert!(started.elapsed() < Duration::from_secs(10));
            }
            // A socket that reads gets all of what it is sent.
            drop(open(&server));
            drop(slow);
            works(&server, &program, "deep/10");
            assert!(server.0.try_wait().unwrap().is_none());
        }
    }

    /// A function with many values takes a large part of the stack each time it
    /// calls itself. That ends the request, on every worker.
    #[test]
    fn calls_without_end_fail_only_their_request() {
        let site = site("calls");
        let main = site.0.join("main.kscript");
        let source = fs::read_to_string(&main).unwrap();
        let route = "fn answer(path: string, n: int): int {\n";
        let endless = endless();
        let endless =
            format!("{endless}{route}    if path == \"endless\" {{ return endless(n) }}\n");
        assert!(source.contains(route));
        fs::write(&main, source.replace(route, &endless)).unwrap();
        assert!(site.cli(&["lock", "main.kscript"]).status.success());
        let built = programs(&site);
        for program in &built {
            let mut server = serve(&site, program, &["--workers", "2"]);
            for _ in 0..6 {
                let reply = ask(&server, "endless/1");
                assert!(reply.starts_with("HTTP/1.1 500 "), "{program:?} {reply}");
            }
            works(&server, program, "small/1");
            assert!(server.0.try_wait().unwrap().is_none());
        }
        // At the smallest budget what they leave behind is a small part of it.
        #[cfg(target_os = "linux")]
        for program in &built {
            let server = serve(&site, program, &["--memory", "16MB"]);
            works(&server, program, "small/1");
            let before = resident(&server);
            for _ in 0..4 {
                ask(&server, "endless/1");
            }
            works(&server, program, "small/1");
            let grown = resident_growth(before, resident(&server));
            assert!(grown < 6 << 10, "{program:?} {grown} KiB");
        }
    }

    // RSS can fall when the server returns pages during a request.
    fn resident_growth(before: usize, after: usize) -> usize {
        after.saturating_sub(before)
    }

    #[test]
    fn resident_growth_counts_only_added_pages() {
        assert_eq!(resident_growth(2048, 1024), 0);
        assert_eq!(resident_growth(2048, 2048), 0);
        assert_eq!(resident_growth(2048, 2048 + (6 << 10)), 6 << 10);
    }

    /// In KiB.
    #[cfg(target_os = "linux")]
    fn resident(server: &Server) -> usize {
        let status = fs::read_to_string(format!("/proc/{}/status", server.0.id())).unwrap();
        let line = status.lines().find(|line| line.starts_with("VmRSS:"));
        let size = line.unwrap().split_whitespace().nth(1).unwrap();
        size.parse().unwrap()
    }

    #[test]
    fn workers_do_not_take_memory_from_each_other_as_they_start() {
        let site = site("heavy");
        let main = site.0.join("main.kscript");
        let source = fs::read_to_string(&main).unwrap().replace(
            "let event = receive()",
            "var built: list = []
for i in 0..80 { built[i] = hold(wide(i)) }
let event = receive()",
        );
        fs::write(&main, source).unwrap();
        assert!(site.cli(&["lock", "main.kscript"]).status.success());
        for program in programs(&site) {
            for memory in ["36MB", "48MB", "64MB"] {
                for _ in 0..3 {
                    let flags = ["--workers", "4", "--memory", memory];
                    let mut server = serve(&site, &program, &flags);
                    std::thread::scope(|scope| {
                        for _ in 0..8 {
                            scope.spawn(|| works(&server, &program, "small/1"));
                        }
                    });
                    assert!(server.0.try_wait().unwrap().is_none(), "{program:?}");
                }
            }
        }
    }

    // Each of these moves far more than the budget through another thread,
    // which makes or frees the bytes.
    #[test]
    #[cfg(unix)]
    fn what_threads_hand_each_other_never_adds_up() {
        let site = site("handover");
        // The folder is a link on some systems, which no grant follows.
        let cat = fs::canonicalize("/bin/cat").unwrap();
        let cat = cat.to_str().unwrap();
        let flags = ["--workers", "2", "--memory", "24MB", "--exec", cat];
        for program in programs(&site) {
            let mut server = serve(&site, &program, &flags);
            for i in 0..60 {
                assert!(
                    ask(&server, "file/0").contains("done 900000"),
                    "{program:?}"
                );
                works(&server, &program, &format!("slot/{i}"));
            }
            for _ in 0..150 {
                open(&server);
            }
            works(&server, &program, "deep/20");
            assert!(server.0.try_wait().unwrap().is_none(), "{program:?}");
        }
    }

    #[test]
    fn a_service_starts_with_the_workers_its_budget_has_room_for() {
        let site = site("workers");
        for program in programs(&site) {
            let server = serve(&site, &program, &["--workers", "32", "--memory", "24MB"]);
            works(&server, &program, "deep/5");
        }
        let refused = site.cli(&[
            "run",
            "main.kscript",
            "--serve",
            "--listen",
            "127.0.0.1:0",
            "--memory",
            "8MB",
        ]);
        assert_eq!(code(&refused), "KS_MEMORY_BUDGET");
    }
}
