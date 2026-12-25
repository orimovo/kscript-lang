use crate::support;
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "connect-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        for adapter in ["net", "redis", "io"] {
            support::adapter(adapter, &project.0.join(adapter));
        }
        project.write(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{
                "kscript/net":{"path":"net"},"kscript/redis":{"path":"redis"},
                "kscript/io":{"path":"io"}
            }}"#,
        );
        project
    }

    /// Until 0.2.0 `kscript/redis` speaks to the server itself. Later ones ask
    /// `kscript-services`, and kscript-libraries tests them there.
    fn redis_connects(&self) -> bool {
        let source = fs::read_to_string(self.0.join("redis/src/index.kscript")).unwrap();
        !source.contains("import \"kscript/service\"")
    }

    fn write(&self, file: &str, source: &str) {
        fs::write(self.0.join(file), source).unwrap();
    }

    fn cli(&self, action: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args([action, "main.test.kscript"]);
        command
    }

    fn accepted(&self, source: &str) {
        self.write("main.test.kscript", source);
        let output = self.cli("check").output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
    }

    fn rejected(&self, source: &str, expected: &str) {
        self.write("main.test.kscript", source);
        let output = self.cli("check").output().unwrap();
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        let body: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(body["diagnostics"][0]["code"], expected, "{body}");
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn only_the_entry_can_use_exact_adapters_with_host_support() {
    support::needs_released_catalogue!();
    let project = Project::new();
    project.rejected(r#"echo hostExchange("data", "")"#, "KS_CALL");
    for (name, call) in [("net", r#"line("hi")"#), ("redis", "ping()")] {
        if name == "redis" && !project.redis_connects() {
            continue;
        }
        let import = format!(r#"import "kscript/{name}" as api"#);
        let source = format!("{import}\necho api.{call}");
        if cfg!(feature = "host") {
            project.write(
                "relay.kscript",
                &format!("{import}\nexport fn relay(): any => api.{call}"),
            );
            // The application's own file has the entry's rights.
            project.accepted("import \"./relay.kscript\" as r\necho r.relay()");
        } else {
            project.rejected(&source, "KS_CALL");
        }
        let path = format!("{name}/src/index.kscript");
        let mut changed = fs::read_to_string(project.0.join(&path)).unwrap();
        changed.push_str("// changed\n");
        project.write(&path, &changed);
        project.rejected(&source, "KS_CALL");
    }
}

#[cfg(feature = "host")]
#[test]
fn locked_vm_and_native_enforce_framing_limits_and_grants() {
    support::needs_released_catalogue!();
    use std::{
        io::{ErrorKind, Read, Write},
        net::TcpListener,
        thread,
        time::{Duration, Instant},
    };

    let project = Project::new();
    let redis = project.redis_connects();
    if redis {
        project.rejected(
            r#"import "kscript/redis" as redis
echo redis.set("x", "v", ttlSeconds: -1)"#,
            "KS_REFINEMENT",
        );
    }
    let program = r#"import "kscript/net" as net
import "kscript/redis" as redis
import "kscript/io" as io

let mode = io.readText("mode")
if mode == "ok" {
    assert(net.line("café") == "hello")
    assert(net.exchange("next", delimiter: "END") == "🙂END")
    assert(net.exchange("all").length == 1048576)
    assert(redis.ping())
    assert(redis.set("hé", "a\r\n+OK\r\n", ttlSeconds: 60))
    assert(redis.get("hé") == "a\r\n+OK\r\n")
    assert(redis.set("x", ""))
    assert(redis.get("x") == "")
    assert(redis.exists("x"))
    assert(redis.expire("x", 1))
    assert(redis.delete("x"))
    assert(redis.get("x") == null)
    assert(not redis.delete("x"))
    assert(redis.increment("n") == -1)
    echo "ok"
} else if mode == "line" { echo net.line("hello\nother") }
else if mode == "ttl" {
    let ttl = -1
    echo redis.set("x", "v", ttlSeconds: ttl)
}
else if mode == "delimiter" { echo net.exchange("", "é"->repeat(33)) }
else if mode == "frame" { echo net.exchange("x", "\r\n") }
else if mode == "raw" { echo net.exchange("x") }
else if mode == "incr" { echo redis.increment("n") }
else { echo redis.get("x") }
"#;
    let program: Vec<_> = program
        .lines()
        .filter(|line| redis || !line.contains("redis"))
        .collect();
    project.write("main.test.kscript", &program.join("\n"));
    let app = project
        .0
        .join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let lock = project.cli("lock").output().unwrap();
    assert!(lock.status.success(), "{lock:?}");
    let build = project
        .cli("build")
        .arg("--out")
        .arg(&app)
        .arg("--locked")
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");

    // Every exchange must half-close the write side and use a fresh socket.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let accept = |expected: &str, reply: &[u8]| {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut client = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(1));
                }
                Err(e) => panic!("missing request {expected:?}: {e}"),
            }
        };
        client.set_nonblocking(false).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut bytes = Vec::new();
        client.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, expected.as_bytes());
        client.write_all(reply).unwrap();
        client
    };
    let resp = |command: &str, reply: &str| {
        accept(
            &format!("{command}*1\r\n$4\r\nQUIT\r\n"),
            format!("{reply}\r\n+OK\r\n").as_bytes(),
        );
    };
    let grant = ["--connect", addr.as_str()];
    let run = |mode: &str, flags: &[&str], error: Option<&str>, serve: &dyn Fn()| {
        project.write("mode", mode);
        for vm in [true, false] {
            let mut command = if vm {
                project.cli("run")
            } else {
                Command::new(&app)
            };
            command
                .current_dir(&project.0)
                .args(["--read", "."])
                .args(flags);
            if vm {
                command.arg("--locked");
            }
            let child = thread::spawn(move || command.output().unwrap());
            // Preserve diagnostics from the actual client when it exits
            // before the fixture has seen every expected request.
            let served = std::panic::catch_unwind(std::panic::AssertUnwindSafe(serve));
            let output = child.join().unwrap();
            assert!(served.is_ok(), "{mode}, vm={vm}: {output:?}");
            assert_eq!(
                output.status.code(),
                Some(if error.is_some() { 3 } else { 0 }),
                "{mode}, vm={vm}: {output:?}"
            );
            if vm {
                let body: Value = serde_json::from_slice(&output.stdout).unwrap();
                if let Some(code) = error {
                    assert_eq!(body["diagnostics"][0]["code"], code, "{body}");
                } else {
                    assert_eq!(body["result"]["output"], "ok");
                }
            } else if let Some(code) = error {
                assert!(output.stdout.is_empty());
                assert_eq!(
                    std::str::from_utf8(&output.stderr)
                        .unwrap()
                        .split_whitespace()
                        .next(),
                    Some(code),
                    "{output:?}"
                );
            } else {
                assert_eq!(output.stdout, b"ok\n");
            }
            assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
        }
    };

    run("raw", &[], Some("KS_GRANT"), &|| {});
    run(
        "raw",
        &["--listen", "127.0.0.1:0"],
        Some("KS_GRANT"),
        &|| {},
    );
    run(
        "raw",
        &["--connect", "localhost:8080"],
        Some("KS_GRANT"),
        &|| {},
    );
    run("raw", &[grant, grant].concat(), Some("KS_GRANT"), &|| {});
    run("line", &grant, Some("KS_THROW"), &|| {});
    if redis {
        run("ttl", &grant, Some("KS_REFINEMENT"), &|| {});
    }
    run("delimiter", &grant, Some("KS_VALUE_LIMIT"), &|| {});

    let get = "*2\r\n$3\r\nGET\r\n$1\r\nx\r\n";
    let incr = "*2\r\n$4\r\nINCR\r\n$1\r\nn\r\n";
    run("ok", &grant, None, &|| {
        accept("café\r\n", b"hello\r\nignored\xff");
        let mut split = accept("next", "🙂E".as_bytes());
        thread::sleep(Duration::from_millis(10));
        split.write_all(b"NDignored").unwrap();
        // The client must return at the delimiter even while the socket is open.
        accept("all", &vec![b'x'; 1 << 20]);
        if !redis {
            return;
        }
        resp("*1\r\n$4\r\nPING\r\n", "+PONG");
        resp(
            "*5\r\n$3\r\nSET\r\n$3\r\nhé\r\n$8\r\na\r\n+OK\r\n\r\n$2\r\nEX\r\n$2\r\n60\r\n",
            "+OK",
        );
        resp("*2\r\n$3\r\nGET\r\n$3\r\nhé\r\n", "$8\r\na\r\n+OK\r\n");
        resp("*3\r\n$3\r\nSET\r\n$1\r\nx\r\n$0\r\n\r\n", "+OK");
        resp(get, "$0\r\n");
        resp("*2\r\n$6\r\nEXISTS\r\n$1\r\nx\r\n", ":1");
        resp("*3\r\n$6\r\nEXPIRE\r\n$1\r\nx\r\n$1\r\n1\r\n", ":1");
        resp("*2\r\n$3\r\nDEL\r\n$1\r\nx\r\n", ":1");
        resp(get, "$-1");
        resp("*2\r\n$3\r\nDEL\r\n$1\r\nx\r\n", ":0");
        resp(incr, ":-1");
    });
    run("frame", &grant, Some("KS_STREAM"), &|| {
        accept("x", b"partial");
    });
    run("frame", &grant, Some("KS_VALUE_LIMIT"), &|| {
        accept("x", &vec![b'x'; 65536]);
    });
    run("raw", &grant, Some("KS_UTF8"), &|| {
        accept("x", &[255]);
    });
    run("raw", &grant, Some("KS_VALUE_LIMIT"), &|| {
        accept("x", &vec![b'x'; (1 << 20) + 1]);
    });
    if !redis {
        return;
    }
    run("get", &grant, Some("KS_THROW"), &|| {
        resp(get, "$1\r\né");
    });
    run("get", &grant, Some("KS_THROW"), &|| {
        resp(get, "-ERR failure");
    });
    run("get", &grant, Some("KS_THROW"), &|| {
        accept(&format!("{get}*1\r\n$4\r\nQUIT\r\n"), b"$-1\r\n");
    });
    run("incr", &grant, Some("KS_THROW"), &|| {
        resp(incr, ":1.0");
    });
}
