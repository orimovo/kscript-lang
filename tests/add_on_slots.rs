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
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: local\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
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

// `forget` drops what a function keeps. The function that is worked out again
// prints, so the output tells which calls ran it.
#[test]
fn forget_drops_what_a_function_keeps() {
    let source = r#"import 'acme/keep' { cache }

fn rates(currency: string): int->cache() {
    echo "rates {currency}"
    return currency.length
}
fn names(): int->cache() {
    echo "names"
    return 1
}
fn all(): string => "{rates("EUR")}{rates("SEK")}{names()}"

echo all()
echo all()
forget(rates, "SEK")
echo all()
forget(rates)
echo all()
"#;
    let app = App::new();
    app.put("main.kscript", source);
    app.lock();
    let expected = [
        "rates EUR",
        "rates SEK",
        "names",
        "331",
        "331",
        "rates SEK",
        "331",
        "rates EUR",
        "rates SEK",
        "331",
    ]
    .join("\n");
    let (ok, data) = app.cli(&["run", "main.kscript"]);
    assert!(ok, "{data}");
    assert_eq!(data["result"]["output"], expected);
    let binary = app.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let (ok, data) = app.cli(&["build", "main.kscript", "--out", binary.to_str().unwrap()]);
    assert!(ok, "{data}");
    let built = Command::new(binary).output().unwrap();
    assert_eq!(
        String::from_utf8(built.stdout).unwrap(),
        format!("{expected}\n")
    );
    // A function of that name is the program's own.
    app.put(
        "main.kscript",
        "fn forget(n: int): int => n + 1\necho forget(1)\n",
    );
    app.lock();
    let (ok, data) = app.cli(&["run", "main.kscript"]);
    assert!(ok, "{data}");
    assert_eq!(data["result"]["output"], "2");
}

#[test]
fn forget_takes_a_function_that_keeps_and_all_its_arguments_or_none() {
    let app = App::new();
    let head = "import 'acme/keep' { cache }\nfn rates(c: string): int->cache() => c.length\nfn plain(): int => 1\n";
    for call in [
        "forget()",
        "forget(plain)",
        "forget(\"rates\")",
        "forget(rates, \"a\", \"b\")",
    ] {
        app.put("main.kscript", &format!("{head}{call}\n"));
        let (ok, data) = app.cli(&["lock", "main.kscript"]);
        assert!(!ok, "{call}");
        assert_eq!(
            data["diagnostics"][0]["code"], "KS_ADDON_SLOT",
            "{call}: {data}"
        );
    }
    app.put("main.kscript", &format!("{head}forget(rates, 1)\n"));
    let (ok, data) = app.cli(&["lock", "main.kscript"]);
    assert!(!ok);
    assert_eq!(data["diagnostics"][0]["code"], "KS_TYPE", "{data}");
}

/// Parity row 01-097: each worker of a site has the rights of the run.
#[test]
fn every_worker_of_a_site_may_read_the_computer_when_the_run_may() {
    let app = App::new();
    app.put(
        "main.kscript",
        "import 'acme/web' as web\nlet _head = web.head()\n// Held, so that requests at once take several workers.\nwait(300ms)\nweb.reply(os.user)\n",
    );
    app.lock();
    let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
    command.current_dir(&app.0).env_remove("KSCRIPT_ENV");
    command.env("USER", "ada").env("USERNAME", "ada");
    command.args(["run", "main.kscript", "--listen", "127.0.0.1:0", "--serve"]);
    command.args(["--workers", "3", "--read-computer"]);
    let server = Server::start(command);
    std::thread::scope(|scope| {
        let asked: Vec<_> = (0..6).map(|_| scope.spawn(|| server.get("/"))).collect();
        for answer in asked {
            assert_eq!(answer.join().unwrap(), "ada");
        }
    });
}
