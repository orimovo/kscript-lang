//! `kscript mcp --http` with a client of our own on loopback.
#![cfg(feature = "mcp")]
use crate::support;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

struct Server {
    root: PathBuf,
    child: Child,
    port: u16,
    token: String,
}

impl Server {
    fn start() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "ks-mcp-http-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        fs::write(
            root.join("kscript.json"),
            r#"{"schemaVersion":1,"devDependencies":{"kscript/mcp":{"version":"0.1.0"}}}"#,
        )
        .unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&root)
            .env("KSCRIPT_CATALOG", support::mcp_stand_in())
            .env_remove("KSCRIPT_ENV")
            .args(["mcp", "--http", "--port", "0", "--env", "local"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = BufReader::new(child.stderr.take().unwrap()).lines();
        let address = said.next().unwrap().unwrap();
        let header = said.next().unwrap().unwrap();
        let port = address
            .strip_prefix("http://127.0.0.1:")
            .and_then(|rest| rest.strip_suffix("/mcp"))
            .unwrap();
        let token = header.strip_prefix("Authorization: Bearer ").unwrap();
        // 256 bits.
        assert!(token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()));
        Self {
            root,
            port: port.parse().unwrap(),
            token: token.into(),
            child,
        }
    }

    fn connect(&self) -> TcpStream {
        let stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        stream
    }

    fn headers(&self, length: usize) -> Vec<(String, String)> {
        [
            ("Host", format!("127.0.0.1:{}", self.port)),
            ("Authorization", format!("Bearer {}", self.token)),
            ("Content-Type", "application/json".into()),
            ("Accept", "application/json, text/event-stream".into()),
            ("Content-Length", length.to_string()),
        ]
        .map(|(name, value)| (name.to_owned(), value))
        .to_vec()
    }

    /// Changes some headers. `None` leaves one out.
    fn send(&self, method: &str, changes: &[(&str, Option<&str>)], body: &str) -> Reply {
        let mut headers = self.headers(body.len());
        for (name, value) in changes {
            headers.retain(|(n, _)| n != name);
            if let Some(value) = value {
                headers.push((name.to_string(), value.to_string()));
            }
        }
        self.raw(&format!("{method} /mcp HTTP/1.1"), &headers, body)
    }

    fn raw(&self, line: &str, headers: &[(String, String)], body: &str) -> Reply {
        let mut stream = self.connect();
        let head = headers.iter().map(|(n, v)| format!("{n}: {v}\r\n"));
        let head = format!("{line}\r\n{}\r\n", head.collect::<String>());
        // A refused client can be cut off while it still sends.
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(body.as_bytes());
        read(stream)
    }

    fn post(&self, message: &Value) -> Reply {
        self.send("POST", &[], &message.to_string())
    }

    fn run(&self, code: &str) -> Value {
        let ask = json!({"op":"run","code":code});
        let reply = self.post(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"ask","arguments":{"asks":[ask]}}}));
        reply.body["result"]["structuredContent"]["answers"][0]["value"].clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        fs::remove_dir_all(&self.root).unwrap();
    }
}

#[derive(Debug)]
struct Reply {
    status: u16,
    head: String,
    body: Value,
}

fn read(mut stream: TcpStream) -> Reply {
    let mut bytes = Vec::new();
    let _ = stream.read_to_end(&mut bytes);
    let text = String::from_utf8(bytes).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let head = head.to_ascii_lowercase();
    let status = head.split(' ').nth(1).and_then(|s| s.parse().ok());
    let reply = Reply {
        status: status.unwrap_or(0),
        body: serde_json::from_str(body).unwrap_or(Value::Null),
        head,
    };
    // No web page may read an answer, whatever it was.
    assert!(!reply.head.contains("access-control"), "{reply:?}");
    reply
}

fn ping() -> Value {
    json!({"jsonrpc":"2.0","id":7,"method":"ping"})
}

#[test]
fn one_message_gets_one_json_answer() {
    let server = Server::start();
    let reply = server.post(&ping());
    assert_eq!(reply.status, 200);
    assert_eq!(reply.body, json!({"jsonrpc":"2.0","id":7,"result":{}}));
    assert!(reply.head.contains("content-type: application/json"));
    for version in ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"] {
        let header = [("MCP-Protocol-Version", Some(version))];
        assert_eq!(
            server.send("POST", &header, &ping().to_string()).status,
            200
        );
    }
    let named = format!("localhost:{}", server.port);
    let reply = server.send("POST", &[("Host", Some(&named))], &ping().to_string());
    assert_eq!(reply.status, 200);
    let note = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
    let reply = server.post(&note);
    assert_eq!((reply.status, reply.body), (202, Value::Null));
    let reply = server.send("POST", &[], "{");
    assert_eq!(reply.status, 400);
    assert_eq!(reply.body["error"]["code"], -32700);
}

#[test]
fn web_pages_foreign_names_and_wrong_tokens_are_refused() {
    let server = Server::start();
    let last = if server.token.ends_with('0') {
        '1'
    } else {
        '0'
    };
    let near = format!("Bearer {}{last}", &server.token[..63]);
    let bare = server.token.clone();
    let other = format!("127.0.0.1:{}", server.port ^ 1);
    let origin = format!("http://127.0.0.1:{}", server.port);
    let suffix = format!("localhost:{}.evil.test", server.port);
    for (name, value, status) in [
        ("Host", Some("evil.test"), 403),
        ("Host", Some(other.as_str()), 403),
        ("Host", Some(suffix.as_str()), 403),
        ("Host", Some("127.0.0.1"), 403),
        ("Host", None, 403),
        ("Origin", Some(origin.as_str()), 403),
        ("Origin", Some("null"), 403),
        ("Authorization", None, 401),
        ("Authorization", Some("Bearer "), 401),
        ("Authorization", Some(near.as_str()), 401),
        ("Authorization", Some(bare.as_str()), 401),
        ("Content-Type", None, 415),
        ("Content-Type", Some("text/plain"), 415),
        ("MCP-Protocol-Version", Some("1999-01-01"), 400),
        ("Content-Length", None, 411),
        ("Content-Length", Some("262145"), 413),
        ("Content-Length", Some("-1"), 400),
        ("Transfer-Encoding", Some("chunked"), 411),
        // Some readers take these for the end of a line, or of the value.
        ("X-Note", Some("a\nOrigin: http://evil.test"), 400),
        ("X-Note", Some("a\rOrigin: http://evil.test"), 400),
        ("X-Note", Some("a\0"), 400),
        ("X-Note", Some("x".repeat(16 * 1024).as_str()), 431),
    ] {
        let reply = server.send("POST", &[(name, value)], &ping().to_string());
        assert_eq!(reply.status, status, "{name}: {value:?} {reply:?}");
        assert!(!reply.head.contains(&server.token));
    }
    for method in ["GET", "DELETE", "PUT"] {
        assert_eq!(server.send(method, &[], "").status, 405, "{method}");
        let open = [("Authorization", None)];
        assert_eq!(server.send(method, &open, "").status, 401);
    }
    let preflight = [
        ("Origin", Some("https://evil.test")),
        ("Authorization", None),
    ];
    assert_eq!(server.send("OPTIONS", &preflight, "").status, 403);

    // Two headers that say different things.
    let body = ping().to_string();
    let mut twice = server.headers(body.len());
    twice.push(("host".into(), "evil.test".into()));
    let reply = server.raw("POST /mcp HTTP/1.1", &twice, &body);
    assert_eq!(reply.status, 400);
    let headers = server.headers(body.len());
    for (line, status) in [
        ("POST / HTTP/1.1", 404),
        ("POST /mcp?token=x HTTP/1.1", 404),
        ("POST http://evil.test/mcp HTTP/1.1", 404),
        ("POST /mcp", 400),
    ] {
        assert_eq!(server.raw(line, &headers, &body).status, status, "{line}");
    }
    assert_eq!(server.post(&ping()).status, 200);
}

#[test]
fn slow_and_too_many_clients_are_closed() {
    let server = Server::start();
    let start = Instant::now();
    let mut idle = Vec::new();
    for _ in 0..8 {
        let mut stream = server.connect();
        stream.write_all(b"POST /mcp HTTP/1.1\r\n").unwrap();
        idle.push(stream);
    }
    thread::sleep(Duration::from_millis(300));
    assert_eq!(server.post(&ping()).status, 0);
    for stream in idle {
        assert_eq!(read(stream).status, 0);
    }
    let waited = start.elapsed();
    assert!(waited >= Duration::from_secs(4), "{waited:?}");
    // The places are free again.
    thread::sleep(Duration::from_millis(300));
    assert_eq!(server.post(&ping()).status, 200);
}

#[test]
fn one_run_goes_at_a_time_and_other_requests_go_on() {
    let server = Server::start();
    thread::scope(|scope| {
        let endless = scope.spawn(|| server.run("while true {}"));
        thread::sleep(Duration::from_millis(1500));
        assert_eq!(server.run("echo 1")["busy"], true);
        assert_eq!(server.post(&ping()).status, 200);
        let ended = endless.join().unwrap();
        assert_eq!(ended["diagnostic"]["code"], "KS_TIMEOUT", "{ended}");
    });
    assert_eq!(server.run("echo 1")["output"], "1\n");
}
