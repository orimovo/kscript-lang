use crate::support;
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ks-io-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        support::adapter("io", &project.0.join("io"));
        project.write(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"kscript/io":{"path":"io"}}}"#,
        );
        project.write(
            "main.test.kscript",
            r#"import "kscript/io" as io
let input = io.readText("name")
let value = io.readText(input)
assert(io.writeText(io.readText("target"), value))
echo value
"#,
        );
        project
    }

    fn write(&self, file: &str, contents: &str) {
        fs::write(self.0.join(file), contents).unwrap();
    }

    fn cli(&self, action: &str) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript"));
        cmd.current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args([action, "main.test.kscript"]);
        cmd
    }

    fn error(&self, code: &str) {
        let output = self.cli("check").output().unwrap();
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["diagnostics"][0]["code"], code, "{result}");
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn raw_effects_reject_an_application_and_a_changed_adapter() {
    support::needs_released_catalogue!();
    let project = Project::new();
    if !cfg!(feature = "host") {
        project.error("KS_CALL");
    }
    let path = "io/src/index.kscript";
    let mut altered = fs::read_to_string(project.0.join(path)).unwrap();
    altered.push_str("\n// changed\n");
    project.write(path, &altered);
    project.error("KS_CALL");
    project.write("main.test.kscript", r#"echo hostRead("name")"#);
    project.error("KS_CALL");
}

#[cfg(feature = "host")]
#[test]
fn a_dependency_cannot_call_the_approved_adapter() {
    support::needs_released_catalogue!();
    let project = Project::new();
    fs::create_dir(project.0.join("wrapper")).unwrap();
    fs::rename(project.0.join("io"), project.0.join("wrapper/io")).unwrap();
    project.write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/wrapper":{"path":"wrapper"}}}"#,
    );
    project.write(
        "wrapper/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/wrapper","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"dependencies":{"kscript/io":{"path":"io"}}}"#,
    );
    project.write(
        "wrapper/index.kscript",
        r#"import "kscript/io" as io
export fn inspect(): string => io.readText("secret")"#,
    );
    project.write(
        "main.test.kscript",
        r#"import "acme/wrapper" as wrapper
echo wrapper.inspect()"#,
    );
    project.error("KS_GRANT");
}

#[cfg(feature = "host")]
#[test]
fn vm_and_standalone_require_explicit_roots_and_create_once() {
    support::needs_released_catalogue!();
    let project = Project::new();
    let app = project
        .0
        .join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let build = project
        .cli("build")
        .arg("--out")
        .arg(&app)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    fs::create_dir(project.0.join("input")).unwrap();
    project.write("secret", "private");
    project.write("input/text", "café");
    for vm in [true, false] {
        let dest = if vm { "vm" } else { "native" };
        fs::create_dir(project.0.join(dest)).unwrap();
        let run = |args: &[&str], error: Option<&str>| {
            let mut cmd = if vm {
                project.cli("run")
            } else {
                Command::new(&app)
            };
            let output = cmd.current_dir(&project.0).args(args).output().unwrap();
            assert_eq!(
                output.status.code(),
                Some(if error.is_some() { 3 } else { 0 }),
                "{cmd:?} {output:?}"
            );
            if vm {
                let result: Value = serde_json::from_slice(&output.stdout).unwrap();
                if let Some(code) = error {
                    assert_eq!(result["diagnostics"][0]["code"], code, "{result}");
                } else {
                    assert_eq!(result["result"]["output"], "café");
                }
            } else if let Some(code) = error {
                assert!(output.stdout.is_empty());
                assert_eq!(
                    std::str::from_utf8(&output.stderr)
                        .unwrap()
                        .split_whitespace()
                        .next(),
                    Some(code)
                );
            } else {
                assert_eq!(output.stdout, "café\n".as_bytes());
            }
        };
        let grants = ["--write", dest, "--read", "input"];
        project.write("input/name", "text");
        project.write("input/target", "copy");
        run(&[], Some("KS_GRANT"));
        run(&["--write", dest], Some("KS_GRANT"));
        run(&["--read", "input"], Some("KS_GRANT"));
        run(
            &["--read", "input", "--read", ".", "--write", dest],
            Some("KS_GRANT"),
        );
        project.write("input/name", "../secret");
        run(&grants, Some("KS_GRANT"));
        project.write("input/name", "text");
        project.write("input/target", "../escaped");
        run(&grants, Some("KS_GRANT"));
        assert!(!project.0.join("escaped").exists());
        project.write("input/target", "copy");
        run(&grants, None);
        project.write("input/text", "replacement");
        run(&grants, Some("KS_EXISTS"));
        assert_eq!(
            fs::read_to_string(project.0.join(dest).join("copy")).unwrap(),
            "café"
        );
        project.write("input/text", "café");
    }
}

#[cfg(feature = "host")]
#[test]
fn vm_and_standalone_serve_each_connection_with_a_fresh_handler() {
    support::needs_released_catalogue!();
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{Shutdown, SocketAddr, TcpStream},
        process::{Child, Stdio},
        sync::mpsc,
        thread,
        time::Duration,
    };

    struct Service {
        child: Child,
        address: SocketAddr,
        log: mpsc::Receiver<String>,
    }
    impl Drop for Service {
        fn drop(&mut self) {
            let _ = self.child.kill();
            self.child.wait().unwrap();
        }
    }
    impl Service {
        fn log_line(&self, waiting_for: &str) -> String {
            // A slow runner can take more than ten seconds. The word says which line never came.
            self.log
                .recv_timeout(Duration::from_secs(30))
                .unwrap_or_else(|error| panic!("no log line for {waiting_for}: {error}"))
        }

        fn connect(&self) -> TcpStream {
            let timeout = Duration::from_secs(10);
            let socket = TcpStream::connect_timeout(&self.address, timeout).unwrap();
            socket.set_read_timeout(Some(timeout)).unwrap();
            socket.set_write_timeout(Some(timeout)).unwrap();
            socket
        }

        fn assert_response(&self, request: &str, status: u16, body: &str) {
            let mut socket = self.connect();
            socket.write_all(request.as_bytes()).unwrap();
            socket.shutdown(Shutdown::Write).unwrap();
            let mut reply = String::new();
            socket.read_to_string(&mut reply).unwrap();
            let (headers, text) = reply.split_once("\r\n\r\n").unwrap();
            assert!(
                headers.starts_with(&format!("HTTP/1.1 {status} ")),
                "{reply}"
            );
            assert_eq!(text, body);
        }
    }

    let project = Project::new();
    let app = project.0.join("site");
    let create = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["make", "app", "--web"])
        .arg(&app)
        .output()
        .unwrap();
    assert!(create.status.success(), "{create:?}");
    let script = app.join("web.kscript");
    let exe = app.join(format!("web{}", std::env::consts::EXE_SUFFIX));
    // Keep the starter's imports and locked dependencies. Each successful
    // invocation writes enough local output to exceed the process-wide value
    // cap after two requests if a handler accidentally retains its output.
    let entry = fs::read_to_string(&script).unwrap();
    let imports = entry
        .lines()
        .take_while(|s| s.starts_with("import "))
        .collect::<Vec<_>>();
    fs::write(
        &script,
        format!(
            r#"{}
let request = http.receive()
if request.path == "/fail" {{ throw Request "Deliberate failure" }}
if request.path == "/spin" {{ while true {{ }} }}
echo "x"->repeat(600000)
if not http.respond(request, request.status, request.body) => throw Response "Send failed"
"#,
            imports.join("\n")
        ),
    )
    .unwrap();
    let build = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&app)
        .args(["build", "web.kscript", "--out"])
        .arg(&exe)
        .arg("--locked")
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");

    let mut services = Vec::new();
    for vm in [true, false] {
        let command = |flags: &[&str]| {
            let mut cmd = if vm {
                let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript"));
                cmd.args(["run", "web.kscript"]);
                cmd
            } else {
                Command::new(&exe)
            };
            cmd.current_dir(&app).env_remove("KSCRIPT_ENV").args(flags);
            if vm {
                cmd.arg("--locked");
            }
            cmd
        };
        for flags in [&["--serve"][..], &["--serve", "--listen", "0.0.0.0:0"]] {
            let denied = command(flags).output().unwrap();
            assert_eq!(denied.status.code(), Some(3), "{denied:?}");
            let message = [denied.stdout, denied.stderr].concat();
            assert!(String::from_utf8_lossy(&message).contains("KS_GRANT"));
        }
        let mut child = command(&["--listen", "127.0.0.1:0", "--serve"])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let logs = BufReader::new(child.stderr.take().unwrap());
        let (sender, log) = mpsc::channel();
        thread::spawn(move || {
            for line in logs.lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let mut server = Service {
            child,
            address: "127.0.0.1:0".parse().unwrap(),
            log,
        };
        let ready = server.log_line("ready");
        server.address = ready
            .trim()
            .strip_prefix("LISTENING ")
            .expect(&ready)
            .parse()
            .unwrap();
        services.push(server);
    }

    // Stay idle past the one-shot accept deadline. Then stall a partial body
    // on each listener and require the next client to receive its own reply.
    thread::sleep(Duration::from_millis(5250));
    let mut stalled = Vec::new();
    for server in &services {
        // The host answers what is no request. The handler does not see it.
        for (input, status) in [
            (&b"incomplete"[..], ""),
            (b"GET / HTTP/1.1\r\nHost: \xff\r\n\r\n", "HTTP/1.1 400 "),
            (
                b"GET /fail HTTP/1.1\r\nHost: local\r\n\r\n",
                "HTTP/1.1 500 ",
            ),
        ] {
            let mut client = server.connect();
            client.write_all(input).unwrap();
            client.shutdown(Shutdown::Write).unwrap();
            let mut reply = String::new();
            client.read_to_string(&mut reply).unwrap();
            assert!(reply.starts_with(status), "{reply}");
            assert_eq!(reply.is_empty(), status.is_empty(), "{reply}");
            assert!(!reply.contains("Deliberate"), "{reply}");
        }
        // The person who runs a script sees its message. A visitor and the log do not.
        let failure = server.log_line("failure");
        assert!(failure.contains(" error=Request "), "{failure}");
        assert!(!failure.contains("Deliberate"), "{failure}");
        server.assert_response("bad\r\n\r\n", 400, "400 Bad Request");
        let mut socket = server.connect();
        socket
            .write_all(b"POST / HTTP/1.1\r\nHost: local\r\nContent-Length: 3\r\n\r\na")
            .unwrap();
        stalled.push(socket);
    }
    // The host waits for the body, so no handler sees the request.
    for mut socket in stalled {
        let mut reply = String::new();
        socket.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 408 "), "{reply}");
    }
    // Exhaust either the step budget or the wall-clock deadline, whichever
    // comes first on this machine. The next request must still complete.
    for server in &services {
        server
            .connect()
            .write_all(b"GET /spin HTTP/1.1\r\nHost: local\r\n\r\n")
            .unwrap();
    }
    for server in &services {
        let failure = server.log_line("endless loop");
        assert!(
            matches!(
                failure
                    .split(' ')
                    .find_map(|part| part.strip_prefix("error=")),
                Some("KS_STEP_LIMIT" | "KS_TIMEOUT")
            ),
            "{failure}"
        );
        for value in ["one", "é.", "two"] {
            let request =
                format!("POST / HTTP/1.1\r\nHost: local\r\nContent-Length: 3\r\n\r\n{value}");
            server.assert_response(&request, 200, value);
        }
    }
}
