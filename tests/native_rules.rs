//! A native service reads one copy of its type rules, built once for the
//! process. Every request, on any worker, gets the same answers from it.
#![cfg(feature = "host")]
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::PathBuf,
    process::{Child, Command, Stdio},
};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const MAIN: &str = r#"import "acme/lib" as lib
export type Count with [int] { min: 1; max: 9; not: [4] }
export type Size with [string] { oneOf: ["small", "large"] }
export type Slug with [string] { pattern: "[a-z]+-[0-9]+" }
struct Item { count: Count, size: Size, slug: Slug, note?: string }
fn count(text: string): Count => text->toInt()
fn read(json: string): Item => json->parseJson()
fn answer(path: string): string {
    if path->startsWith("n") { return "ok {count(path->slice(1))}" }
    let item = read('{"count":' + path->slice(1) + ',"size":"small","slug":"ab-1"}')
    return "ok {item.count} {item.size} {item.slug}"
}
let path = lib.receive()
lib.reply(answer(path))
"#;

#[test]
fn every_worker_answers_every_request_by_the_same_rules() {
    let root = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("ks-native-rules-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("lib")).unwrap();
    let project = Project(root);
    for (name, text) in [
        ("main.kscript", MAIN),
        (
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"acme/lib":{"path":"lib","host":["listen"]}}}"#,
        ),
        (
            "lib/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/lib","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
        ),
        (
            "lib/index.kscript",
            "export fn receive(): string => hostReceive(\"\\r\\n\\r\\n\")->after(\"/\")->before(\" \")
export fn reply(text: string) { let _ = hostSend(\"HTTP/1.1 200 OK\\r\\n\\r\\n\" + text) }\n",
        ),
    ] {
        fs::write(project.0.join(name), text).unwrap();
    }
    let app = format!("app{}", std::env::consts::EXE_SUFFIX);
    for args in [
        &["lock", "main.kscript"][..],
        &["build", "main.kscript", "--out", &app, "--native"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&project.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let mut child = Command::new(project.0.join(&app))
        .current_dir(&project.0)
        .args(["--serve", "--listen", "127.0.0.1:0", "--workers", "3"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut log = BufReader::new(child.stderr.take().unwrap()).lines();
    let _server = Server(child);
    let address = log
        .by_ref()
        .map_while(Result::ok)
        .find_map(|line| line.strip_prefix("LISTENING ").map(str::to_owned))
        .unwrap();
    std::thread::spawn(move || log.map_while(Result::ok).count());
    let ask = |path: &str| {
        let mut client = TcpStream::connect(&address).unwrap();
        write!(client, "GET /{path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        let (head, body) = reply.split_once("\r\n\r\n").unwrap();
        // A value the rules refuse ends its request, which the host answers.
        let failed = head.starts_with("HTTP/1.1 500 ");
        assert!(failed || head.starts_with("HTTP/1.1 200 "));
        (!failed).then(|| body.to_owned())
    };
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..20 {
                    assert_eq!(ask("n9").as_deref(), Some("ok 9"));
                    assert_eq!(ask("n4"), None);
                    assert_eq!(ask("n10"), None);
                    assert_eq!(ask("s3").as_deref(), Some("ok 3 small ab-1"));
                    assert_eq!(ask("s0"), None);
                }
            });
        }
    });
}
