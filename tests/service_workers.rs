#![cfg(feature = "host")]

use crate::support;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

struct Site(PathBuf);
impl Drop for Site {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        self.0.wait().unwrap();
    }
}

/// Each request says `Connection: close`: `check` reads to the end, and the
/// server keeps a connection open otherwise.
fn send(address: SocketAddr, request: &str) -> TcpStream {
    let timeout = Duration::from_secs(3);
    let mut stream = TcpStream::connect_timeout(&address, timeout).unwrap();
    stream.set_read_timeout(Some(timeout)).unwrap();
    stream.set_write_timeout(Some(timeout)).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    stream
}

fn check(mut stream: TcpStream, body: &str) {
    let mut text = String::new();
    stream.read_to_string(&mut text).unwrap();
    let (headers, actual) = text.split_once("\r\n\r\n").unwrap();
    assert!(headers.starts_with("HTTP/1.1 200 "), "{headers}");
    assert_eq!(actual, body);
}

#[test]
fn two_workers_share_one_listener_and_isolate_requests_on_both_backends() {
    support::needs_released_catalogue!();
    let cli = env!("CARGO_BIN_EXE_kscript");
    let root = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("ks-workers-{}", std::process::id()));
    let create = Command::new(cli)
        .args(["make", "app", "--web"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(create.status.success(), "{create:?}");
    let site = Site(root);
    fs::write(site.0.join("data/name.txt"), "public").unwrap();
    // F22: `main.kscript` is the entry. The starter's older name is never
    // picked up, so the test replaces it.
    let _ = fs::remove_file(site.0.join("web.kscript"));
    // The starter manifest names its own entry, so point it at the new one.
    let manifest = site.0.join("kscript.json");
    let mut spec: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&manifest).unwrap()).unwrap();
    spec["main"] = serde_json::json!("main.kscript");
    fs::write(&manifest, spec.to_string()).unwrap();
    fs::write(
        site.0.join("main.kscript"),
        r#"
import "kscript/http" as http
import "kscript/io" as io
let req = http.receive()
if req.path == "/write" { if not io.writeText("bad", "x") => throw Write "Write failed" }
if req.path == "/fail" { throw Request "Deliberate failure" }
if not http.respond(req, req.status, io.readText("name.txt") + req.path + req.body) => throw Response "Send failed"
"#,
    )
    .unwrap();
    let exe = site.0.join(format!("web{}", std::env::consts::EXE_SUFFIX));
    for action in ["lock", "build"] {
        let mut cmd = Command::new(cli);
        cmd.current_dir(&site.0).args([action, "main.kscript"]);
        if action == "build" {
            cmd.arg("--out").arg(&exe).arg("--locked");
        }
        let output = cmd.output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let cli = Path::new(cli);
    for (program, args) in [
        (
            cli,
            &["run", "main.kscript", "--listen", "127.0.0.1:0", "--serve"][..],
        ),
        (cli, &["serve", "--port", "0"]),
        (
            cli,
            &["serve", "main.kscript", "--listen-public", "127.0.0.1:0"],
        ),
        (exe.as_path(), &["--listen", "127.0.0.1:0", "--serve"]),
    ] {
        let mut cmd = Command::new(program);
        cmd.current_dir(&site.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .args(["--read", "data", "--workers", "2"]);
        if program == cli {
            cmd.arg("--locked");
        }
        let mut server = Server(
            cmd.stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let stderr = BufReader::new(server.0.stderr.take().unwrap());
        let (send_log, log) = mpsc::channel();
        thread::spawn(move || {
            for line in stderr.lines().map_while(Result::ok) {
                if send_log.send(line).is_err() {
                    break;
                }
            }
        });
        let line = || log.recv_timeout(Duration::from_secs(10)).unwrap();
        let ready = line();
        let address: SocketAddr = ready
            .strip_prefix("LISTENING ")
            .expect(&ready)
            .parse()
            .unwrap();
        assert_eq!(address.ip(), std::net::Ipv4Addr::LOCALHOST);
        if args.first() == Some(&"serve") {
            assert_eq!(line(), format!("Serving http://{address}/"));
            if args.contains(&"--listen-public") {
                assert!(line().contains("plain HTTP"));
            }
        }
        // Hold one worker inside the body read. A second worker can fail and
        // then serve another request before the first client's deadline.
        let mut first = send(
            address,
            "POST /first HTTP/1.1\r\nHost: local\r\nConnection: close\r\nContent-Length: 2\r\n\r\na",
        );
        for (path, code) in [("write", "KS_GRANT"), ("fail", "Request")] {
            let _request = send(
                address,
                &format!("GET /{path} HTTP/1.1\r\nHost: local\r\nConnection: close\r\n\r\n"),
            );
            assert_eq!(crate::support::program::logged(&line()), code);
        }
        check(
            send(
                address,
                "GET /second HTTP/1.1\r\nHost: local\r\nConnection: close\r\n\r\n",
            ),
            "public/second",
        );
        first.write_all(b"b").unwrap();
        check(first, "public/firstab");
        assert!(!site.0.join("data/bad").exists());
    }
}
