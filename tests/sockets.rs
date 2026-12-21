//! Server sockets (plan step 22) through the real listener: the VM and a
//! standalone build run the same entry against the same client. The library
//! here is a stand-in that calls `hostSocket`, the way `kscript/socket` does.
#![cfg(feature = "host")]

use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};

const KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";
const ACCEPT: &str = "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";

struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Server(Child, SocketAddr, Arc<Mutex<Vec<String>>>);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        if std::thread::panicking() {
            eprintln!("server log: {:?}", self.2.lock().unwrap());
        }
    }
}

fn project(label: &str, host: serde_json::Value) -> Project {
    let root = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("ks-sockets-{}-{label}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("socket")).unwrap();
    fs::write(
        root.join("kscript.json"),
        json!({"schemaVersion":1,"main":"main.kscript","dependencies":{"acme/socket":{"path":"socket","host":host}}}).to_string(),
    )
    .unwrap();
    fs::write(
        root.join("socket/kscript.json"),
        r#"{"schemaVersion":1,"name":"acme/socket","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#,
    )
    .unwrap();
    fs::write(
        root.join("socket/index.kscript"),
        include_str!("fixtures/sockets/socket.kscript"),
    )
    .unwrap();
    fs::write(
        root.join("main.kscript"),
        include_str!("fixtures/sockets/main.kscript"),
    )
    .unwrap();
    Project(root)
}

fn kscript(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn start(program: &Path, root: &Path, args: &[&str]) -> Server {
    let mut child = Command::new(program)
        .current_dir(root)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(child.stderr.take().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let address: SocketAddr = line
        .trim()
        .strip_prefix("LISTENING ")
        .expect(&line)
        .parse()
        .unwrap();
    // Keep the log for a failure report, and keep the pipe drained.
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log);
    std::thread::spawn(move || {
        for line in reader.lines().map_while(Result::ok) {
            sink.lock().unwrap().push(line);
        }
    });
    Server(child, address, log)
}

fn connect(address: SocketAddr) -> TcpStream {
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(3)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
}

fn head(stream: &mut TcpStream) -> String {
    let mut got = Vec::new();
    let mut byte = [0u8; 1];
    while !got.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        got.push(byte[0]);
    }
    String::from_utf8(got).unwrap()
}

fn status(head: &str) -> u16 {
    head.split(' ').nth(1).unwrap().parse().unwrap()
}

fn upgrade_request(path: &str, extra: &str) -> String {
    format!(
        "GET {path} HTTP/1.1\r\nHost: a.test\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {KEY}\r\nSec-WebSocket-Version: 13\r\n{extra}\r\n"
    )
}

// The handshake, returning the open stream or the refusing status.
fn open(address: SocketAddr, path: &str, extra: &str) -> Result<TcpStream, u16> {
    let mut stream = connect(address);
    stream
        .write_all(upgrade_request(path, extra).as_bytes())
        .unwrap();
    let reply = head(&mut stream);
    match status(&reply) {
        101 => {
            assert!(reply.contains(ACCEPT), "{reply}");
            Ok(stream)
        }
        other => Err(other),
    }
}

fn frame(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![(u8::from(fin) << 7) | opcode];
    match payload.len() {
        n @ 0..=125 => out.push(0x80 | n as u8),
        n @ 126..=65535 => {
            out.push(0x80 | 126);
            out.extend((n as u16).to_be_bytes());
        }
        n => {
            out.push(0x80 | 127);
            out.extend((n as u64).to_be_bytes());
        }
    }
    let mask = [7, 11, 13, 17];
    out.extend(mask);
    out.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    out
}

// One server frame: opcode and payload, or None when the peer closed the TCP
// connection.
fn read_frame(stream: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
    let mut start = [0u8; 2];
    stream.read_exact(&mut start).ok()?;
    let length = match start[1] & 0x7f {
        126 => {
            let mut b = [0u8; 2];
            stream.read_exact(&mut b).ok()?;
            u16::from_be_bytes(b) as usize
        }
        127 => {
            let mut b = [0u8; 8];
            stream.read_exact(&mut b).ok()?;
            u64::from_be_bytes(b) as usize
        }
        n => n as usize,
    };
    let mut payload = vec![0; length];
    stream.read_exact(&mut payload).ok()?;
    Some((start[0] & 0x0f, payload))
}

fn text(stream: &mut TcpStream) -> String {
    let (opcode, payload) = read_frame(stream).expect("a frame");
    assert_eq!(opcode, 1);
    String::from_utf8(payload).unwrap()
}

fn close_code(stream: &mut TcpStream) -> u16 {
    let (opcode, payload) = read_frame(stream).expect("a close frame");
    assert_eq!(opcode, 8);
    u16::from_be_bytes([payload[0], payload[1]])
}

fn get(address: SocketAddr, path: &str) -> String {
    let mut stream = connect(address);
    write!(stream, "GET {path} HTTP/1.1\r\nHost: a.test\r\n\r\n").unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

fn scenario(address: SocketAddr) {
    // Text frames echo, and the app closes by handle with its own code.
    let mut ws = open(address, "/echo", "").unwrap();
    ws.write_all(&frame(true, 1, b"hello")).unwrap();
    assert_eq!(text(&mut ws), "echo:5");
    ws.write_all(&frame(true, 1, b"close")).unwrap();
    assert_eq!(close_code(&mut ws), 4005);
    ws.write_all(&frame(true, 8, &4005u16.to_be_bytes()))
        .unwrap();

    // The handler decides: a reply instead of an upgrade, with any status.
    assert_eq!(open(address, "/auth", "").err(), Some(401));
    assert!(open(address, "/auth", "authorization: yes\r\n").is_ok());

    // Headers that are not a valid upgrade never upgrade, and the connection
    // stays plain HTTP.
    for (from, to, expected) in [
        (
            "Sec-WebSocket-Version: 13",
            "Sec-WebSocket-Version: 12",
            400,
        ),
        (KEY, "bad", 400),
        ("Connection: Upgrade", "Connection: keep-alive", 400),
    ] {
        let mut stream = connect(address);
        let request = upgrade_request("/echo", "").replace(from, to);
        stream.write_all(request.as_bytes()).unwrap();
        assert_eq!(status(&head(&mut stream)), expected);
    }

    // A browser origin must be listed by the app.
    assert_eq!(
        open(address, "/web", "Origin: https://evil.test\r\n").err(),
        Some(403)
    );
    assert_eq!(
        open(address, "/web", "Origin: https://ok.test.evil\r\n").err(),
        Some(403)
    );
    assert!(open(address, "/web", "Origin: https://ok.test\r\n").is_ok());
    assert_eq!(
        open(address, "/echo", "Origin: https://ok.test\r\n").err(),
        Some(403)
    );

    // 48 KiB arrives intact, and past the app's limit closes 1009.
    let mut big = open(address, "/big", "").unwrap();
    big.write_all(&frame(true, 1, &vec![b'x'; 48 * 1024]))
        .unwrap();
    assert_eq!(text(&mut big), "echo:49152");
    let mut small = open(address, "/echo", "").unwrap();
    small.write_all(&frame(true, 1, &vec![b'x'; 1001])).unwrap();
    assert_eq!(close_code(&mut small), 1009);

    // Rules for frames: no binary, UTF-8 text only, masked client frames.
    for (bytes, expected) in [
        (frame(true, 2, b"x"), 1003),
        (frame(true, 1, &[0xff, 0xfe]), 1007),
        (vec![0x81, 0x01, b'x'], 1002),
    ] {
        let mut ws = open(address, "/echo", "").unwrap();
        ws.write_all(&bytes).unwrap();
        assert_eq!(close_code(&mut ws), expected);
    }

    // One exclusive name. A second claim is refused, the first keeps working,
    // and another handler reaches it by name.
    let mut first = open(address, "/named", "").unwrap();
    assert_eq!(open(address, "/named", "").err(), Some(409));
    assert!(get(address, "/tell").ends_with("true"));
    assert_eq!(text(&mut first), "told");
    // A peer's close is told to the named socket by the close event.
    let mut other = open(address, "/echo", "").unwrap();
    other
        .write_all(&frame(true, 8, &1000u16.to_be_bytes()))
        .unwrap();
    assert_eq!(close_code(&mut other), 1000);
    assert_eq!(text(&mut first), "left:1000");
    // Replacing takes the name and closes the old socket. HTTP can close it.
    let mut second = open(address, "/swap", "").unwrap();
    assert_eq!(close_code(&mut first), 1008);
    assert!(get(address, "/kick").ends_with("kicked"));
    assert_eq!(close_code(&mut second), 4000);

    // A label closes every socket under it and can never be sent to.
    let mut one = open(address, "/team", "").unwrap();
    let mut two = open(address, "/team", "").unwrap();
    assert!(get(address, "/team-close").ends_with("2"));
    assert_eq!(close_code(&mut one), 4001);
    assert_eq!(close_code(&mut two), 4001);

    // An error after the upgrade closes the socket with 1011. (Messages that
    // arrive meanwhile are dropped: see the unit test. Writing here would race
    // the close frame with a reset on Windows.)
    let mut failing = open(address, "/openfail", "").unwrap();
    assert_eq!(close_code(&mut failing), 1011);
    assert!(read_frame(&mut failing).is_none());

    // A bare line feed cannot hide a second header.
    let mut stream = connect(address);
    let request = upgrade_request("/echo", "X: a\nSec-WebSocket-Version: 99\r\n")
        .replace("Sec-WebSocket-Version: 13\r\n", "");
    stream.write_all(request.as_bytes()).unwrap();
    assert_eq!(status(&head(&mut stream)), 400);

    // A plain request is still served by the HTTP path.
    assert!(get(address, "/plain").ends_with("plain"));
}

#[test]
fn sockets_behave_the_same_in_the_vm_and_a_standalone_build() {
    let site = project("run", json!(["listen"]));
    let lock = kscript(&site.0, &["lock", "main.kscript"]);
    assert!(lock.status.success(), "{lock:?}");
    let exe = site.0.join(format!("site{}", std::env::consts::EXE_SUFFIX));
    let build = kscript(
        &site.0,
        &[
            "build",
            "main.kscript",
            "--out",
            exe.to_str().unwrap(),
            "--locked",
        ],
    );
    assert!(build.status.success(), "{build:?}");
    let cli = Path::new(env!("CARGO_BIN_EXE_kscript"));
    for (program, args) in [
        (
            cli,
            vec!["serve", "main.kscript", "--port", "0", "--locked"],
        ),
        (
            cli,
            vec![
                "serve",
                "main.kscript",
                "--port",
                "0",
                "--workers",
                "2",
                "--locked",
            ],
        ),
        (exe.as_path(), vec!["--listen", "127.0.0.1:0", "--serve"]),
    ] {
        let server = start(program, &site.0, &args);
        scenario(server.1);
    }
}

#[test]
fn a_library_without_the_listen_delegation_cannot_use_sockets() {
    for host in [json!(["read"]), json!(["connect"])] {
        let site = project("denied", host);
        let output = kscript(&site.0, &["lock", "main.kscript"]);
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["diagnostics"][0]["code"], "KS_GRANT");
    }
}
