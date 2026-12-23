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
            &[&[], &["--fast"]]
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
    ("recursion", "deep(250)"),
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

    const LIBRARY: &str = "export fn next(): string => hostReceive(\"\\n\")
export fn reply(text: string): bool => hostSend(text)
";
    // Each step of `deep` keeps 100 KB.
    const MAIN: &str = "import \"acme/lib\" as lib
fn deep(n: int): int {
    let mine = \"{'a'->repeat(100000)}{n}\"
    if n == 0 { return 0 }
    return deep(n - 1) + mine.length
}
let request = lib.next()
let size = request->trim()->toInt()
lib.reply(\"done {deep(size)}\")
";

    fn site(label: &str) -> Project {
        let site = Project::new(label, MAIN);
        fs::create_dir(site.0.join("lib")).unwrap();
        let write = |file: &str, text: &str| fs::write(site.0.join(file), text).unwrap();
        write(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"acme/lib":{"path":"lib","host":["listen"]}}}"#,
        );
        write(
            "lib/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/lib","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#,
        );
        write("lib/index.kscript", LIBRARY);
        let locked = site.cli(&["lock", "main.kscript"]);
        assert!(locked.status.success(), "{locked:?}");
        site
    }

    fn serve(site: &Project, program: Option<&Path>, flags: &[&str]) -> Server {
        let cli = Path::new(env!("CARGO_BIN_EXE_kscript"));
        let mut command = Command::new(program.unwrap_or(cli));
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

    fn ask(server: &Server, size: usize) -> String {
        let mut client = TcpStream::connect(&server.1).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        client.write_all(format!("{size}\n").as_bytes()).unwrap();
        let mut reply = String::new();
        let _ = client.read_to_string(&mut reply);
        reply
    }

    #[test]
    fn only_the_request_that_takes_too_much_fails() {
        let site = site("serve");
        let builds = site.builds();
        for program in [None]
            .into_iter()
            .chain(builds.iter().map(|p| Some(p.as_path())))
        {
            let mut server = serve(&site, program, &["--workers", "2", "--memory", "32MB"]);
            for _ in 0..3 {
                std::thread::scope(|scope| {
                    let greedy = scope.spawn(|| ask(&server, 250));
                    assert!(ask(&server, 20).starts_with("done "), "{program:?}");
                    assert_eq!(greedy.join().unwrap(), "", "{program:?}");
                });
                assert!(ask(&server, 20).starts_with("done "), "{program:?}");
            }
            assert!(server.0.try_wait().unwrap().is_none(), "{program:?}");
        }
    }

    #[test]
    fn a_service_starts_with_the_workers_its_budget_has_room_for() {
        let site = site("workers");
        let server = serve(&site, None, &["--workers", "32", "--memory", "24MB"]);
        assert!(ask(&server, 5).starts_with("done "));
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
