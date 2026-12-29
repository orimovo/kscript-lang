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
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: a.test\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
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

    // A route that asked for binary gets 32 KiB of every byte value back
    // unchanged, whole or in fragments, and still takes text.
    let body: Vec<u8> = (0..32 * 1024).map(|i| (i % 256) as u8).collect();
    let mut raw = open(address, "/binary", "").unwrap();
    raw.write_all(&frame(true, 2, &body)).unwrap();
    assert!(read_frame(&mut raw).expect("a frame") == (2, body.clone()));
    raw.write_all(&frame(false, 2, &body[..1000])).unwrap();
    raw.write_all(&frame(true, 0, &body[1000..])).unwrap();
    assert!(read_frame(&mut raw).expect("a frame") == (2, body.clone()));
    raw.write_all(&frame(true, 1, b"hello")).unwrap();
    assert_eq!(text(&mut raw), "echo:5");
    raw.write_all(&frame(true, 2, &vec![0; 32 * 1024 + 1]))
        .unwrap();
    assert_eq!(close_code(&mut raw), 1009);

    // Rules for frames: no binary unless the route asked, UTF-8 text only,
    // masked client frames.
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

// The same entry three ways: the VM on one worker, the VM on two and a
// standalone build. `extra` carries the operator's socket limits.
fn each_program(site: &Project, extra: &[&str], check: impl Fn(SocketAddr)) {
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
    // `--locked` stays last: the CLI reads it by position.
    let vm = |workers: &[&'static str]| {
        let mut args = vec!["serve", "main.kscript", "--port", "0"];
        args.extend_from_slice(workers);
        args.extend_from_slice(extra);
        args.push("--locked");
        args
    };
    let mut standalone = vec!["--listen", "127.0.0.1:0", "--serve"];
    standalone.extend_from_slice(extra);
    for (program, args) in [
        (cli, vm(&[])),
        (cli, vm(&["--workers", "2"])),
        (exe.as_path(), standalone),
    ] {
        let server = start(program, &site.0, &args);
        check(server.1);
    }
}

#[test]
fn sockets_behave_the_same_in_the_vm_and_a_standalone_build() {
    let site = project("run", json!(["listen"]));
    each_program(&site, &[], scenario);
}

// A frame read that expects the peer to say nothing for `time`.
fn quiet(stream: &mut TcpStream, time: Duration) {
    stream.set_read_timeout(Some(time)).unwrap();
    let mut byte = [0u8; 1];
    let got = stream.read(&mut byte);
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    assert!(
        matches!(&got, Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)),
        "{got:?}"
    );
}

// Opens a socket, waiting for a slot that a closed one is still giving back.
fn open_when_free(address: SocketAddr, path: &str) -> TcpStream {
    for _ in 0..40 {
        match open(address, path, "") {
            Ok(stream) => return stream,
            Err(503) => std::thread::sleep(Duration::from_millis(100)),
            Err(other) => panic!("{other}"),
        }
    }
    panic!("no slot came free");
}

fn hostile(address: SocketAddr) {
    use std::time::Instant;

    // Slowloris: connections that start a head and stop do not hold up the
    // sockets that are open, and the host cuts them off at the head deadline.
    let mut ws = open(address, "/echo", "").unwrap();
    let mut slow: Vec<TcpStream> = (0..2)
        .map(|_| {
            let mut s = connect(address);
            s.write_all(b"GET /echo HTTP/1.1\r\nHost:").unwrap();
            s
        })
        .collect();
    let started = Instant::now();
    ws.write_all(&frame(true, 1, b"hello")).unwrap();
    assert_eq!(text(&mut ws), "echo:5");
    assert!(
        started.elapsed() < Duration::from_millis(900),
        "{:?}",
        started.elapsed()
    );
    // A complete request is served while they stall.
    assert!(get(address, "/plain").ends_with("plain"));
    for stream in &mut slow {
        let mut reply = String::new();
        let _ = stream.read_to_string(&mut reply);
        assert!(
            reply.is_empty() || reply.starts_with("HTTP/1.1 408"),
            "{reply}"
        );
    }
    assert!(started.elapsed() < Duration::from_secs(4));
    drop(ws);

    // Silent upgrades stop at the per-address cap. The ones held still work.
    let mut held: Vec<TcpStream> = (0..4).map(|_| open_when_free(address, "/echo")).collect();
    assert_eq!(open(address, "/echo", "").err(), Some(503));
    held[0].write_all(&frame(true, 1, b"still")).unwrap();
    assert_eq!(text(&mut held[0]), "echo:5");
    // They do not keep a plain request out.
    assert!(get(address, "/plain").ends_with("plain"));

    // The idle limit takes silent sockets back (the host's limit is 2 s here).
    let started = Instant::now();
    for stream in &mut held {
        assert_eq!(close_code(stream), 1008);
    }
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    drop(held);
    let _ = open_when_free(address, "/echo");

    // Close codes 1012 to 1014 are valid and echoed. 1015 is a violation.
    for code in [1012u16, 1013, 1014] {
        let mut ws = open_when_free(address, "/echo");
        ws.write_all(&frame(true, 8, &code.to_be_bytes())).unwrap();
        assert_eq!(close_code(&mut ws), code);
    }
    let mut ws = open_when_free(address, "/echo");
    ws.write_all(&frame(true, 8, &1015u16.to_be_bytes()))
        .unwrap();
    assert_eq!(close_code(&mut ws), 1002);

    // The app shortens the limit for its own route, and a message resets it.
    let mut ws = open_when_free(address, "/idle");
    std::thread::sleep(Duration::from_millis(600));
    ws.write_all(&frame(true, 1, b"x")).unwrap();
    assert_eq!(text(&mut ws), "echo:1");
    std::thread::sleep(Duration::from_millis(600));
    ws.write_all(&frame(true, 1, b"y")).unwrap();
    assert_eq!(text(&mut ws), "echo:1");
    let started = Instant::now();
    assert_eq!(close_code(&mut ws), 1008);
    assert!(
        started.elapsed() < Duration::from_millis(2500),
        "{:?}",
        started.elapsed()
    );

    // Timers: one-shot fires once, a cancelled one never, a repeating one
    // until it is stopped, and nothing arrives after that.
    let mut ws = open_when_free(address, "/timers");
    let mut seen = Vec::new();
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(1100) {
        ws.set_read_timeout(Some(Duration::from_millis(150)))
            .unwrap();
        if let Some((1, payload)) = read_frame(&mut ws) {
            seen.push(String::from_utf8(payload).unwrap());
        }
    }
    ws.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    assert_eq!(
        seen.iter().filter(|t| *t == "timer:once").count(),
        1,
        "{seen:?}"
    );
    assert!(
        seen.iter().filter(|t| *t == "timer:beat").count() >= 2,
        "{seen:?}"
    );
    assert!(!seen.iter().any(|t| t == "timer:gone"), "{seen:?}");
    ws.write_all(&frame(true, 1, b"stop")).unwrap();
    loop {
        match text(&mut ws).as_str() {
            "timer:beat" => {}
            "stopped" => break,
            other => panic!("{other}"),
        }
    }
    quiet(&mut ws, Duration::from_millis(900));
    // A timer on a socket that closes does not outlive it.
    drop(ws);
    std::thread::sleep(Duration::from_millis(500));
    assert!(get(address, "/plain").ends_with("plain"));

    // A proxy may repeat a list header. The fields that decide the upgrade
    // must not repeat.
    assert!(
        open(
            address,
            "/echo",
            "X-Forwarded-For: 1.1.1.1\r\nX-Forwarded-For: 2.2.2.2\r\n"
        )
        .is_ok()
    );
    assert_eq!(
        open(address, "/echo", "Origin: a\r\nOrigin: b\r\n").err(),
        Some(400)
    );
    assert_eq!(open(address, "/echo", "Host: b.test\r\n").err(), Some(400));
}

#[test]
fn hostile_clients_cannot_starve_sockets_or_leave_timers_behind() {
    let site = project("hostile", json!(["listen"]));
    each_program(
        &site,
        &[
            "--socket-per-ip",
            "4",
            "--socket-head",
            "1",
            "--socket-idle",
            "2",
        ],
        hostile,
    );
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

// `--socket-idle` belongs to whoever starts the program. The app may set less
// for a socket, when it opens it and later, and never more.
#[test]
fn an_app_cannot_set_a_longer_silence_than_the_operator() {
    let site = project("idle", json!(["listen"]));
    fs::write(
        site.0.join("main.kscript"),
        r#"import "acme/socket" as socket
let event = socket.next()
if event->get("kind", "") == "http" {
    let path = event->get("head", "")->split(" ")[1]
    let made = socket.upgrade({idle: path->slice(1)->toInt()})
} else if event->get("kind", "") == "message" {
    let id = event->get("socket", 0)
    let time = event->get("data", "")->toInt()
    let set = socket.idle(id, time)
    socket.send(id, "{time} {set}")
}
"#,
    )
    .unwrap();
    let library = site.0.join("socket/index.kscript");
    let source = fs::read_to_string(&library).unwrap()
        + "export fn idle(socket: int, after: int): bool => hostSocket({op: \"idle\", socket: socket, after: after})->get(\"ok\", false)\n";
    fs::write(&library, source).unwrap();
    each_program(&site, &["--socket-idle", "60"], |address| {
        assert_eq!(open(address, "/60001", "").err(), Some(500));
        let mut ws = open(address, "/60000", "").unwrap();
        // The app gets no answer for the one above the limit, only an error.
        for time in ["1000", "60001", "60000"] {
            ws.write_all(&frame(true, 1, time.as_bytes())).unwrap();
        }
        assert_eq!(text(&mut ws), "1000 true");
        assert_eq!(text(&mut ws), "60000 true");
    });
}

// The handle is all that an app needs to reach a socket, so another client
// must not be able to work it out: not from its own, and not from an earlier
// start of the same program.
#[test]
fn a_socket_handle_is_new_after_every_start() {
    let site = project("handle", json!(["listen"]));
    fs::write(
        site.0.join("main.kscript"),
        r#"import "acme/socket" as socket
let event = socket.next()
if event->get("kind", "") == "http" {
    let made = socket.upgrade({maxMessage: 100})
} else if event->get("kind", "") == "message" {
    let id = event->get("socket", 0)
    socket.send(id, "{id}")
}
"#,
    )
    .unwrap();
    let seen = Mutex::new(Vec::new());
    each_program(&site, &[], |address| {
        for _ in 0..2 {
            let mut ws = open(address, "/", "").unwrap();
            ws.write_all(&frame(true, 1, b"id")).unwrap();
            seen.lock()
                .unwrap()
                .push(text(&mut ws).parse::<u64>().unwrap());
        }
    });
    let mut handles = seen.into_inner().unwrap();
    assert_eq!(handles.len(), 6);
    handles.sort_unstable();
    handles.dedup();
    assert_eq!(handles.len(), 6, "{handles:?}");
}

// Anyone can reach a public listener, so one address gets 16 sockets there
// unless the operator sets another number. Not on macOS, where the firewall
// asks the person at the machine before a program may listen beyond loopback.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_public_listener_gives_one_address_sixteen_sockets() {
    let site = project("per-address", json!(["listen"]));
    let lock = kscript(&site.0, &["lock", "main.kscript"]);
    assert!(lock.status.success(), "{lock:?}");
    let exe = site.0.join(format!("site{}", std::env::consts::EXE_SUFFIX));
    let out = exe.to_str().unwrap();
    let build = kscript(
        &site.0,
        &["build", "main.kscript", "--out", out, "--locked"],
    );
    assert!(build.status.success(), "{build:?}");
    let cli = Path::new(env!("CARGO_BIN_EXE_kscript"));
    let public = ["--listen-public", "0.0.0.0:0"];
    for (program, args) in [
        (
            cli,
            [&["serve", "main.kscript"], &public[..], &["--locked"]].concat(),
        ),
        (exe.as_path(), [&public[..], &["--serve"]].concat()),
    ] {
        let server = start(program, &site.0, &args);
        assert!(server.1.ip().is_unspecified(), "{}", server.1);
        let address = SocketAddr::from(([127, 0, 0, 1], server.1.port()));
        let held: Vec<_> = (0..16).map(|_| open(address, "/", "")).collect();
        assert!(held.iter().all(Result::is_ok), "{program:?}");
        assert_eq!(open(address, "/", "").err(), Some(503), "{program:?}");
    }
}

/// One answer of a connection that may stay open: its head and its body.
fn answer(stream: &mut TcpStream) -> (String, String) {
    let head = head(stream);
    let length = head
        .split("\r\n")
        .find_map(|line| line.strip_prefix("Content-Length: "))
        .expect(&head)
        .parse()
        .unwrap();
    let mut body = vec![0; length];
    stream.read_exact(&mut body).unwrap();
    (head, String::from_utf8(body).unwrap())
}

/// Nothing more comes: the server has closed.
fn ended(stream: &mut TcpStream) -> bool {
    matches!(stream.read(&mut [0; 1]), Ok(0) | Err(_))
}

// A file of several megabytes leaves through the thread that reads files, and
// the connection is kept all the same.
#[test]
fn a_large_file_leaves_its_connection_open() {
    let project = project("keep-file", json!(["listen"]));
    // Public files are for the released HTTP adapter alone.
    crate::support::needs_released_catalogue!();
    let added = kscript(&project.0, &["lib", "add", "kscript/http"]);
    assert!(added.status.success(), "{added:?}");
    fs::write(
        project.0.join("main.kscript"),
        "import \"kscript/http\" as http\nlet sent = http.serveFile(http.receive())\n",
    )
    .unwrap();
    let locked = kscript(&project.0, &["lock", "main.kscript"]);
    assert!(locked.status.success(), "{locked:?}");
    fs::create_dir(project.0.join("public")).unwrap();
    let big = "x".repeat(3 << 20);
    fs::write(project.0.join("public/big.txt"), &big).unwrap();
    let server = start(
        Path::new(env!("CARGO_BIN_EXE_kscript")),
        &project.0,
        &[
            "serve",
            "main.kscript",
            "--port",
            "0",
            "--locked",
            "--public",
            "public",
        ],
    );
    let mut stream = connect(server.1);
    for _ in 0..3 {
        stream
            .write_all(b"GET /static/big.txt HTTP/1.1\r\nHost: a.test\r\n\r\n")
            .unwrap();
        let (head, body) = answer(&mut stream);
        assert!(head.contains("Keep-Alive: timeout="), "{head}");
        assert!(body == big, "{} bytes", body.len());
    }
}

#[test]
fn a_connection_carries_more_requests_only_when_their_ends_are_beyond_doubt() {
    let project = project("keep", json!(["listen"]));
    let locked = kscript(&project.0, &["lock", "main.kscript"]);
    assert!(locked.status.success(), "{locked:?}");
    let server = start(
        Path::new(env!("CARGO_BIN_EXE_kscript")),
        &project.0,
        &["serve", "main.kscript", "--port", "0", "--locked"],
    );
    let address = server.1;
    let plain = "GET /a HTTP/1.1\r\nHost: a.test\r\n\r\n";

    // One after the other, and two sent at once.
    let mut stream = connect(address);
    for _ in 0..3 {
        stream.write_all(plain.as_bytes()).unwrap();
        let (head, body) = answer(&mut stream);
        assert_eq!(body, "plain");
        assert!(!head.contains("Connection:"), "{head}");
    }
    let posted = "POST /a HTTP/1.1\r\nHost: a.test\r\nContent-Length: 2\r\n\r\nok";
    stream.write_all(posted.as_bytes()).unwrap();
    assert_eq!(answer(&mut stream).1, "plain");
    stream.write_all(plain.as_bytes()).unwrap();
    assert_eq!(answer(&mut stream).1, "plain");

    // Whatever leaves a doubt gets its answer and no second turn: what
    // follows it on the connection is never taken as a request.
    for first in [
        "GET /a HTTP/1.0\r\nHost: a.test\r\n\r\n",
        "GET /a HTTP/1.1\r\nHost: a.test\r\nConnection: close\r\n\r\n",
        "GET /a HTTP/1.1\r\nHost: a.test\r\nContent-Length: 0\r\nContent-Length: 0\r\n\r\n",
        "GET /a HTTP/1.1\r\nHost: a.test\r\nX-A: 1\r\n folded\r\n\r\n",
        "GET /a HTTP/1.1\r\nHost: a.test\r\nX-A : 1\r\n\r\n",
        "GET /a HTTP/1.1\r\nHost: a.test\r\nX-A: 1\nX-B: 2\r\n\r\n",
        "GET /a HTTP/1.1\r\nHost: a.test\r\n\r\nGET /b HTTP/1.1\r\nHost: a.test\r\n\r\n",
    ] {
        let mut stream = connect(address);
        stream.write_all(first.as_bytes()).unwrap();
        let mut all = String::new();
        let _ = stream.read_to_string(&mut all);
        assert_eq!(all.matches("HTTP/1.1 ").count(), 1, "{first:?}: {all:?}");
        assert!(all.contains("Connection: close"), "{first:?}: {all:?}");
    }

    // A connection that only waits gives way, and one that sends no more ends.
    let mut idle = connect(address);
    idle.write_all(plain.as_bytes()).unwrap();
    answer(&mut idle);
    let waited = std::time::Instant::now();
    assert!(ended(&mut idle));
    assert!(waited.elapsed() < Duration::from_secs(5));

    // It has no more than its share of requests.
    let mut stream = connect(address);
    for _ in 0..100 {
        stream.write_all(plain.as_bytes()).unwrap();
        answer(&mut stream);
    }
    assert!(ended(&mut stream));

    // Waiting connections do not keep a new one of the same address out.
    let mut held = Vec::new();
    for _ in 0..40 {
        let mut stream = connect(address);
        stream.write_all(plain.as_bytes()).unwrap();
        answer(&mut stream);
        held.push(stream);
    }
}

// The front reads who a client is from the first head of a connection only, so
// nothing that came through it may be followed by another request.
#[cfg(all(unix, feature = "ide"))]
#[test]
fn a_connection_through_the_https_front_carries_one_request() {
    let project = project("keep-front", json!(["listen"]));
    let locked = kscript(&project.0, &["lock", "main.kscript"]);
    assert!(locked.status.success(), "{locked:?}");
    let mut child = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&project.0)
        .env("HOME", &project.0)
        .args([
            "serve",
            "main.kscript",
            "--https",
            "--port",
            "0",
            "--locked",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (said, heard) = std::sync::mpsc::channel();
    let pipes: [Box<dyn Read + Send>; 2] = [
        Box::new(child.stdout.take().unwrap()),
        Box::new(child.stderr.take().unwrap()),
    ];
    for pipe in pipes {
        let said = said.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                let _ = said.send(line);
            }
        });
    }
    let url = loop {
        let line = heard.recv_timeout(Duration::from_secs(30)).expect("a URL");
        if let Some(at) = line.find("https://") {
            break line[at..].split_whitespace().next().unwrap().to_owned();
        }
    };
    let url = format!("{}/a", url.trim_end_matches('/'));
    let got = Command::new("curl")
        .args(["-ksv", "--max-time", "20", &url, &url])
        .output()
        .unwrap();
    let _ = child.kill();
    let _ = child.wait();
    let told = String::from_utf8_lossy(&got.stderr);
    assert_eq!(String::from_utf8_lossy(&got.stdout), "plainplain", "{told}");
    assert!(told.contains("Connection: close"), "{told}");
    assert!(!told.to_lowercase().contains("re-using"), "{told}");
}

// A connection that waits for a place gets the next one that is free, and not
// the client that just had its answer.
#[test]
fn a_kept_connection_leaves_its_place_to_one_that_waits() {
    let project = project("keep-room", json!(["listen"]));
    let locked = kscript(&project.0, &["lock", "main.kscript"]);
    assert!(locked.status.success(), "{locked:?}");
    let server = start(
        Path::new(env!("CARGO_BIN_EXE_kscript")),
        &project.0,
        &[
            "serve",
            "main.kscript",
            "--port",
            "0",
            "--locked",
            "--socket-per-ip",
            "2",
        ],
    );
    let (begun, rest) = ("GET /a HTTP/1.1\r\n", "Host: a.test\r\n\r\n");
    let mut busy: Vec<_> = (0..2)
        .map(|_| {
            let mut stream = connect(server.1);
            write!(stream, "{begun}{rest}").unwrap();
            assert_eq!(answer(&mut stream).1, "plain");
            stream.write_all(begun.as_bytes()).unwrap();
            stream
        })
        .collect();
    // The host must see what both sent after their answers: a new connection
    // drops one that looks idle, and on a busy runner that can take a moment.
    std::thread::sleep(Duration::from_millis(200));
    let mut new = connect(server.1);
    write!(new, "{begun}{rest}").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    busy[0].write_all(rest.as_bytes()).unwrap();
    let (head, body) = answer(&mut busy[0]);
    assert!(head.contains("Keep-Alive: timeout=3"), "{head}");
    assert_eq!(body, "plain");
    assert!(ended(&mut busy[0]));
    assert_eq!(answer(&mut new).1, "plain");
}
