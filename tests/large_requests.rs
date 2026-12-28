//! A visitor cannot make a server take more than its memory or its time: the
//! request ends, the log says why in one line, and the next one is answered.
#![cfg(feature = "host")]
use crate::support::program::{Program, logged};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    process::{Child, Command, Stdio},
    time::Duration,
};

const WEB: &str = r#"export fn head(): string => hostReceive("\r\n\r\n")
export fn reply(text: string) {
    hostSend("HTTP/1.1 200 OK\r\nContent-Length: {text.length}\r\nConnection: close\r\n\r\n{text}")
}
"#;
const SITE: &str = r#"import "acme/web" as web
let path = web.head()->split(" ")[1]
if path->startsWith("/text") {
    var text = "secret"
    while true { text = text + text }
}
if path == "/one" { web.reply("a"->repeat(1500000000)) }
if path == "/list" {
    var items: list<string> = []
    while true { items->push("item {items.length}") }
}
if path == "/map" {
    var seen: map = {}
    while true { seen["key {seen.length}"] = path }
}
if path == "/join" {
    let parts = (0..200000)->map(fn(n) => "part {n}")
    while true { if parts->join(",") == path { break } }
}
web.reply("ok")
"#;

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn ask(address: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    let most = Some(Duration::from_secs(20));
    stream.set_read_timeout(most).unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: local\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut text = String::new();
    stream.read_to_string(&mut text).unwrap();
    text
}

#[test]
fn a_request_that_builds_a_very_large_value_ends_alone() {
    let project = json!({"schemaVersion": 1, "dependencies":
        {"acme/web": {"path": "web", "host": ["listen"]}}});
    let manifest = json!({"schemaVersion": 1, "name": "acme/web", "kind": "library",
        "version": "1.0.0", "exports": {".": "index.kscript"}});
    let program = Program::new(SITE)
        .file("kscript.json", &project.to_string())
        .file("web/kscript.json", &manifest.to_string())
        .file("web/index.kscript", WEB);
    program.run(&["lock", "main.kscript"]);
    let app = program
        .0
        .join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let made = program.run(&["build", "main.kscript", "--out", app.to_str().unwrap()]);
    assert!(made["result"].is_object(), "{made}");
    for built in [false, true] {
        let mut command = Command::new(match built {
            true => app.to_str().unwrap(),
            false => env!("CARGO_BIN_EXE_kscript"),
        });
        if !built {
            command.args(["run", "main.kscript"]);
        }
        let child = command
            .current_dir(&program.0)
            .args(["--serve", "--listen", "127.0.0.1:0", "--memory", "64MB"])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut server = Server(child);
        let mut log = BufReader::new(server.0.stderr.take().unwrap()).lines();
        let first = log.next().unwrap().unwrap();
        let address = first.strip_prefix("LISTENING ").expect(&first);
        for path in ["/text?token=s3cret", "/one", "/list", "/map", "/join"] {
            let answer = ask(address, path);
            assert!(answer.starts_with("HTTP/1.1 50"), "{path} {answer}");
            let line = log.next().unwrap().unwrap();
            let code = logged(&line);
            assert!(
                ["KS_MEMORY", "KS_TIMEOUT", "KS_STEP_LIMIT"].contains(&code.as_str()),
                "{path} {line}"
            );
            assert!(!line.contains("s3cret") && !line.contains(path), "{line}");
            assert!(ask(address, "/").ends_with("\r\n\r\nok"), "{path}");
        }
    }
}
