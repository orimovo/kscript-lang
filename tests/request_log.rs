//! A request that fails has one line in the log of a service, on the VM and in
//! both kinds of built program. It names places of the program, and nothing
//! that came with the request or that the error says.
#![cfg(feature = "host")]
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::PathBuf,
    process::{Child, ChildStderr, Command, Stdio},
    time::Duration,
};

const WEB: &str = r#"
export fn path(): string => hostReceive("\r\n\r\n")->split(" ")[1]->split("?")[0]
export fn reply(status: int): bool => hostSend("HTTP/1.1 {status} Any\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
"#;
const MAIN: &str = r#"import "acme/web" as web
import "./deep.kscript" as deep

fn serve() {
    let path = web.path()
    if path == "/fatal" { deep.fatal([1]) }
    if path == "/thrown" { deep.thrown(path) }
    web.reply(path == "/fine" ? 200 : 503)
}
serve()
"#;
const DEEP: &str = r#"
export fn fatal(items: list<int>) {
    let at = items.length
    echo items[at + 3]
}
fn inner(path: string) {
    throw Broken "secret {path}"
}
export fn thrown(path: string) {
    inner(path)
}
"#;

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Server(Child, String, BufReader<ChildStderr>);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Server {
    fn start(mut command: Command) -> Self {
        let command = command.stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let log = BufReader::new(child.stderr.take().unwrap());
        let mut server = Self(child, String::new(), log);
        let line = server.line();
        server.1 = line.strip_prefix("LISTENING ").expect(&line).into();
        server
    }

    fn line(&mut self) -> String {
        let mut line = String::new();
        self.2.read_line(&mut line).unwrap();
        line.trim().into()
    }

    fn status(&self, path: &str) -> String {
        let mut stream = TcpStream::connect(&self.1).unwrap();
        let time = Some(Duration::from_secs(10));
        stream.set_read_timeout(time).unwrap();
        write!(
            stream,
            "GET {path}?secret=1 HTTP/1.1\r\nHost: local\r\n\r\n"
        )
        .unwrap();
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        assert!(!text.contains("secret"), "{text}");
        text.split(' ').nth(1).unwrap().into()
    }
}

#[test]
fn a_failed_request_has_one_line_with_places_and_no_values() {
    let name = format!("ks-request-log-{}", std::process::id());
    let app = Project(std::env::temp_dir().canonicalize().unwrap().join(name));
    fs::create_dir_all(app.0.join("web")).unwrap();
    let put = |path: &str, text: &str| fs::write(app.0.join(path), text).unwrap();
    put(
        "web/kscript.json",
        &json!({"schemaVersion":1,"kind":"library","name":"acme/web","version":"1.0.0",
            "exports":{".":"index.kscript"}})
        .to_string(),
    );
    put("web/index.kscript", WEB);
    put("main.kscript", MAIN);
    put("deep.kscript", DEEP);
    put(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/web":{"path":"web","host":["listen"]}}}"#,
    );
    let cli = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command.current_dir(&app.0).env_remove("KSCRIPT_ENV");
        command.args(args);
        command
    };
    let done = |args: &[&str]| {
        let output = cli(args).output().unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    done(&["lock", "main.kscript"]);
    done(&["build", "main.kscript", "--out", "site"]);
    done(&["build", "main.kscript", "--out", "native", "--native"]);
    let flags = ["--serve", "--listen", "127.0.0.1:0"];
    let run = [&["run", "main.kscript"][..], &flags].concat();
    for (name, mut command) in [
        ("run", cli(&run)),
        ("site", Command::new(app.0.join("site"))),
        ("native", Command::new(app.0.join("native"))),
    ] {
        if name != "run" {
            command.args(flags);
        }
        let mut server = Server::start(command);
        for (path, status, error, places) in [
            ("/fine", "200", "", &[][..]),
            (
                "/fatal",
                "500",
                "KS_INDEX",
                &["deep.kscript:4", "main.kscript:6", "main.kscript:10"][..],
            ),
            (
                "/thrown",
                "500",
                "Broken",
                &[
                    "deep.kscript:7",
                    "deep.kscript:10",
                    "main.kscript:7",
                    "main.kscript:10",
                ][..],
            ),
            ("/refused", "503", "", &[][..]),
        ] {
            assert_eq!(server.status(path), status, "{name} {path}");
            // The next line is of this request, so one that worked had none.
            if status == "200" {
                continue;
            }
            let line = server.line();
            // What a collector of logs reads: the server writes to a pipe.
            let read: serde_json::Value = serde_json::from_str(&line).expect(&line);
            assert_eq!(read["status"].to_string(), status, "{name} {line}");
            assert_eq!(read["error"].as_str().unwrap_or_default(), error, "{name}");
            let at = read["at"].as_str();
            let calls = read["calls"].as_array().into_iter().flatten();
            let found: Vec<_> = at
                .into_iter()
                .chain(calls.filter_map(|c| c.as_str()))
                .collect();
            assert!(found.starts_with(places), "{name} {line}");
            assert_eq!(found.is_empty(), places.is_empty(), "{name} {line}");
            assert!(
                !line.contains("secret") && !line.contains(path),
                "{name} {line}"
            );
        }
    }
}
