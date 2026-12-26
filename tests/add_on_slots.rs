// Plan step 18d: what an add-on's `slot` shares between requests and packages,
// and what it never does.
#![cfg(feature = "host")]
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

struct App(PathBuf);

const CACHE: &str = r#"
export modifier cache<T> on fn(..): T {
    let kept = slot.get(call.key)
    if kept != null { return kept }
    let value = next()
    slot.put(call.key, value, 1h)
    return value
}
"#;

const WEB: &str = r#"
export fn head(): string => hostReceive("\r\n\r\n")
export fn reply(body: string): bool => hostSend("HTTP/1.1 200 OK\r\nContent-Length: {hostByteLength(body)}\r\nConnection: close\r\n\r\n{body}")
"#;

impl App {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ks-slots-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let app = Self(root);
        for (name, source) in [("web", WEB), ("keep", CACHE), ("files", "")] {
            fs::create_dir(app.0.join(name)).unwrap();
            let uses = match name {
                "keep" => json!({}),
                _ => json!({"acme/keep":{"shared":true}}),
            };
            app.put(
                &format!("{name}/kscript.json"),
                &json!({
                    "schemaVersion":1,"kind":"library","name":format!("acme/{name}"),
                    "version":"1.0.0","exports":{".":"index.kscript"},"dependencies":uses
                })
                .to_string(),
            );
            app.put(&format!("{name}/index.kscript"), source);
        }
        app.put(
            "kscript.json",
            &json!({"schemaVersion":1,"dependencies":{
                "acme/web":{"path":"web","host":["listen"]},
                "acme/keep":{"path":"keep"},
                "acme/files":{"path":"files","host":["read"]}
            }})
            .to_string(),
        );
        app
    }
    fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
    }
    fn cli(&self, args: &[&str]) -> (bool, Value) {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        let data = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
        (out.status.success(), data)
    }
    fn lock(&self) {
        let (ok, data) = self.cli(&["lock", "main.kscript"]);
        assert!(ok, "{data}");
    }
}

impl Drop for App {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

struct Server(Child, String);

impl Server {
    fn start(mut command: Command) -> Self {
        let mut child = command
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stderr.take().unwrap());
        let mut line = String::new();
        lines.read_line(&mut line).unwrap();
        let address = line.trim().strip_prefix("LISTENING ").expect(&line).into();
        // Keep reading, so the server never blocks on its log.
        std::thread::spawn(move || lines.lines().map_while(Result::ok).for_each(drop));
        Server(child, address)
    }
    fn get(&self, path: &str) -> String {
        let mut stream = TcpStream::connect(&self.1).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        write!(stream, "GET {path} HTTP/1.1\r\nHost: local\r\n\r\n").unwrap();
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        text.split_once("\r\n\r\n").expect(&text).1.to_owned()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// The file changes after the first read, so an answer from the slot is told
// from a new one.
#[test]
fn requests_share_a_kept_value_only_for_the_same_user_and_past_the_guard() {
    let app = App::new();
    app.put(
        "files/index.kscript",
        r#"import 'acme/keep' { cache }
fn may(user: string): bool => user != "eve"
export fn page(user: string): string->can(may)->cache() => user + " " + hostRead("page")
export fn plain(user: string): string->cache() => user + " " + hostRead("page")
"#,
    );
    app.put(
        "main.kscript",
        r#"import 'acme/web' as web
import 'acme/files' as files
let parts = web.head()->split(" ")[1]->split("/")
let user = parts[2]
fn answer(kind: string, user: string): string {
    try { return kind == "page" ? files.page(user) : files.plain(user) } catch Forbidden { return "refused" }
}
web.reply(answer(parts[1], user))
"#,
    );
    fs::create_dir(app.0.join("data")).unwrap();
    app.lock();
    let exe = app.0.join(format!("site{}", std::env::consts::EXE_SUFFIX));
    let (ok, data) = app.cli(&[
        "build",
        "main.kscript",
        "--out",
        exe.to_str().unwrap(),
        "--locked",
    ]);
    assert!(ok, "{data}");
    for standalone in [false, true] {
        app.put("data/page", "one");
        let mut command = Command::new(if standalone {
            exe.to_str().unwrap()
        } else {
            env!("CARGO_BIN_EXE_kscript")
        });
        command.current_dir(&app.0).env_remove("KSCRIPT_ENV");
        if !standalone {
            command.args(["run", "main.kscript"]);
        }
        command.args(["--listen", "127.0.0.1:0", "--serve", "--read", "data"]);
        command.args(["--workers", "2"]);
        if !standalone {
            command.arg("--locked");
        }
        let server = Server::start(command);
        assert_eq!(server.get("/page/ann"), "ann one");
        app.put("data/page", "two");
        // Every worker answers from the one slot.
        for _ in 0..6 {
            assert_eq!(server.get("/page/ann"), "ann one");
            // Another user has another key, and a guard is asked each time.
            assert_eq!(server.get("/page/eve"), "refused");
        }
        assert_eq!(server.get("/page/bob"), "bob two");
        // The same arguments to another function are not the same call.
        assert_eq!(server.get("/plain/ann"), "ann two");
        assert_eq!(server.get("/plain/eve"), "eve two");
        assert_eq!(server.get("/page/eve"), "refused");
    }
}

#[test]
fn a_function_that_reads_the_request_is_not_kept() {
    let app = App::new();
    for source in [
        "import 'acme/keep' { cache }\nimport 'acme/web' as web\nfn a(): string->cache() => web.head()\necho a()\n",
        "import 'acme/keep' { cache }\nimport 'acme/web' as web\nfn b(): string => web.head()\nfn a(): string->cache() => \"{b()}\"\necho a()\n",
        "import 'acme/keep' { cache }\nimport 'acme/web' as web\nfn a(): bool->cache() => web.reply(\"x\")\necho a()\n",
        // Nor may the add-on keep what it read there itself.
        "import 'acme/web' as web\nmodifier peek on fn(..): string { slot.put(call.key, web.head(), 5m)\n return \"\" }\nfn a(): string->peek() => \"x\"\necho a()\n",
    ] {
        app.put("main.kscript", source);
        let (mut ok, mut data) = app.cli(&["lock", "main.kscript"]);
        if ok {
            (ok, data) = app.cli(&["check", "main.kscript"]);
        }
        assert!(!ok, "{source}");
        assert_eq!(
            data["diagnostics"][0]["code"], "KS_ADDON_SLOT",
            "{source}: {data}"
        );
    }
    // One that keeps nothing may wrap it.
    app.put(
        "main.kscript",
        "import 'acme/web' as web\nmodifier plain<T> on fn(..): T => next()\nfn a(): string->plain() => web.head()\necho a()\n",
    );
    app.lock();
    let (ok, data) = app.cli(&["check", "main.kscript"]);
    assert!(ok, "{data}");
}

// Two packages that export the same function, called with the same arguments.
#[test]
fn packages_never_share_a_slot() {
    let app = App::new();
    for name in ["files", "web"] {
        app.put(
            &format!("{name}/index.kscript"),
            &format!(
                "import 'acme/keep' {{ cache }}\n\
                 export fn load(n: int): string->cache() {{ echo \"{name}\"; return \"{name}!\" }}\n"
            ),
        );
    }
    app.put(
        "main.kscript",
        "import 'acme/files' as files\nimport 'acme/web' as web\n\
         echo files.load(1)\necho web.load(1)\necho files.load(1)\necho web.load(1)\n",
    );
    app.lock();
    let (ok, data) = app.cli(&["run", "main.kscript"]);
    assert!(ok, "{data}");
    assert_eq!(
        data["result"]["output"], "files\nfiles!\nweb\nweb!\nfiles!\nweb!",
        "{data}"
    );
}

const RATES: &str = r#"import 'acme/keep' { cache }
export fn rates(day: string, unit: string = "GBP"): string->cache() {
    echo "load {day} {unit}"
    return day
}
// It clears itself while it is being worked out.
export fn slow(n: int): int->cache() {
    echo "work {n}"
    slow->forget(n)
    return n
}
fn hidden(n: int): int->cache() => n
"#;

const CLEARING: &str = r#"import './rates.kscript' as r { slow }
fn ask() {
    let a = r.rates("mon")
    let b = r.rates("tue")
    echo "-"
}
ask()
ask()
r.rates->forget("mon")
ask()
r.rates->forget(day: "tue", unit: "GBP")
r.rates->forget("mon", "EUR")
ask()
r.rates->forget()
ask()
let x = slow(1)
let y = slow(1)
"#;

#[test]
fn a_kept_result_is_cleared_for_one_call_or_for_all() {
    let app = App::new();
    app.put("rates.kscript", RATES);
    app.put("main.kscript", CLEARING);
    app.lock();
    let exe = app.0.join(format!("clear{}", std::env::consts::EXE_SUFFIX));
    let (ok, data) = app.cli(&[
        "build",
        "main.kscript",
        "--out",
        exe.to_str().unwrap(),
        "--locked",
    ]);
    assert!(ok, "{data}");
    let both = "load mon GBP\nload tue GBP\n-\n";
    let expected = format!(
        "{both}-\nload mon GBP\n-\nload tue GBP\n-\n{both}work 1\nwork 1\n"
    );
    for standalone in [false, true] {
        let mut command = Command::new(if standalone {
            exe.to_str().unwrap()
        } else {
            env!("CARGO_BIN_EXE_kscript")
        });
        command.current_dir(&app.0).env_remove("KSCRIPT_ENV");
        if !standalone {
            command.args(["run", "main.kscript", "--locked"]);
        }
        let out = command.output().unwrap();
        assert!(out.status.success(), "{out:?}");
        let mut printed = String::from_utf8(out.stdout).unwrap().replace('\r', "");
        // The command answers a pipe with one document.
        if !standalone {
            let data: Value = serde_json::from_str(&printed).unwrap();
            printed = format!("{}\n", data["result"]["output"].as_str().unwrap());
        }
        assert_eq!(printed, expected);
    }
    for (line, code) in [
        ("r.rates->forget(1)", "KS_TYPE"),
        ("r.rates->forget(wrong: \"a\")", "KS_LABEL"),
        ("r.hidden->forget()", "KS_PRIVATE"),
        ("parallel { a: r.rates->forget() }", "KS_PARALLEL"),
    ] {
        app.put(
            "main.kscript",
            &format!("import './rates.kscript' as r\n{line}\n"),
        );
        let (mut ok, mut data) = app.cli(&["lock", "main.kscript"]);
        if ok {
            (ok, data) = app.cli(&["check", "main.kscript"]);
        }
        assert!(!ok, "{line}");
        assert_eq!(data["diagnostics"][0]["code"], code, "{line}: {data}");
    }
}

// Each worker of one server keeps in the same slot, so each sees a clear.
#[test]
fn a_clear_reaches_every_worker_of_a_server() {
    let app = App::new();
    app.put(
        "files/index.kscript",
        r#"import 'acme/keep' { cache }
export fn page(): string->cache() => hostRead("page")
"#,
    );
    app.put(
        "main.kscript",
        r#"import 'acme/web' as web
import 'acme/files' as files
if web.head()->split(" ")[1] == "/clear" {
    files.page->forget()
    web.reply("cleared")
} else {
    web.reply(files.page())
}
"#,
    );
    fs::create_dir(app.0.join("data")).unwrap();
    app.put("data/page", "one");
    app.lock();
    let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
    command.current_dir(&app.0).env_remove("KSCRIPT_ENV");
    command.args(["run", "main.kscript", "--listen", "127.0.0.1:0", "--serve"]);
    command.args(["--read", "data", "--workers", "4", "--locked"]);
    let server = Server::start(command);
    assert_eq!(server.get("/"), "one");
    app.put("data/page", "two");
    for _ in 0..8 {
        assert_eq!(server.get("/"), "one");
    }
    assert_eq!(server.get("/clear"), "cleared");
    for _ in 0..8 {
        assert_eq!(server.get("/"), "two");
    }
}
