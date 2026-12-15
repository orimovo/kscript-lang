use serde_json::Value;
use std::process::Command;

fn cli() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
    command.env_remove("KSCRIPT_ENV");
    command
}

#[test]
fn lsp_is_discoverable_and_restricted_to_development() {
    let out = cli().arg("context").output().unwrap();
    let context: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        context["result"]["toolLibraries"]["kscript/lsp"]["linked"],
        cfg!(feature = "lsp")
    );
    for env in ["prod", "ci", "dev", "local"] {
        let output = cli().args(["lsp", "--env", env]).output().unwrap();
        if cfg!(feature = "lsp") && matches!(env, "dev" | "local") {
            assert!(
                output.status.success() && output.stdout.is_empty(),
                "{output:?}"
            );
        } else {
            assert_eq!(output.status.code(), Some(3), "{output:?}");
            let response: Value = serde_json::from_slice(&output.stdout).unwrap();
            let code = if matches!(env, "dev" | "local") {
                "KS_LSP_UNAVAILABLE"
            } else {
                "KS_LSP_ENVIRONMENT"
            };
            assert_eq!(response["diagnostics"][0]["code"], code);
        }
    }
}

#[cfg(feature = "lsp")]
mod protocol {
    use super::*;
    use serde_json::json;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        process::{Child, Stdio},
        sync::mpsc,
        time::Duration,
    };

    struct Client {
        server: Child,
        replies: mpsc::Receiver<Value>,
    }

    impl Client {
        fn start() -> Self {
            let mut server = cli()
                .args(["lsp", "--env", "dev"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut input = BufReader::new(server.stdout.take().unwrap());
            let (sender, replies) = mpsc::channel();
            // Detect missing frames and flushes without hanging the test process.
            std::thread::spawn(move || {
                let mut line = String::new();
                while input.read_line(&mut line).unwrap() != 0 {
                    let size = line
                        .trim()
                        .strip_prefix("Content-Length: ")
                        .unwrap()
                        .parse::<usize>()
                        .unwrap();
                    let mut bytes = vec![0; size + 2];
                    input.read_exact(&mut bytes).unwrap();
                    assert_eq!(&bytes[..2], b"\r\n");
                    sender
                        .send(serde_json::from_slice(&bytes[2..]).unwrap())
                        .unwrap();
                    line.clear();
                }
            });
            Self { server, replies }
        }

        fn send(&mut self, mut message: Value) {
            message["jsonrpc"] = json!("2.0");
            let body = message.to_string();
            write!(self.server.stdin.as_mut().unwrap(),
                "Content-Type: application/vscode-jsonrpc; charset=utf-8\r\ncontent-length: {}\r\n\r\n{body}",body.len()
            ).unwrap();
        }

        fn read(&self) -> Value {
            let reply = self.replies.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(reply["jsonrpc"], "2.0");
            reply
        }

        fn initialize(&mut self) {
            self.send(json!({"id":0,"method":"initialize","params":{"processId":null,"rootUri":null,"capabilities":{}}}));
            let reply = self.read();
            assert_eq!(reply["id"], 0);
            let capabilities = &reply["result"]["capabilities"];
            assert_eq!(capabilities["positionEncoding"], "utf-16");
            assert_eq!(
                capabilities["textDocumentSync"],
                json!({"openClose":true,"change":2})
            );
            assert!(capabilities["completionProvider"].is_object());
            self.send(json!({"method":"initialized","params":{}}));
        }

        fn finish(mut self) {
            self.send(json!({"method":"shutdown","id":4}));
            assert_eq!(self.read(), json!({"jsonrpc":"2.0","id":4,"result":null}));
            self.send(json!({"method":"exit"}));
            assert!(self.server.wait().unwrap().success());
            assert!(self.replies.recv().is_err());
        }
    }

    fn span(line: u32, start: u32, end: u32) -> Value {
        json!({"start":{"line":line,"character":start},"end":{"line":line,"character":end}})
    }

    #[test]
    fn unsaved_diagnostics_completion_and_atomic_edits_use_utf16() {
        let mut client = Client::start();
        client.initialize();
        let uri = "untitled:🧭.kscript";
        let text = "let mail: email = 'a@b.co'\r\necho '🧭'; echo mail.do錯";
        let range = span(1, 21, 24);
        client.send(json!({"method":"textDocument/didOpen","params":{
            "textDocument":{"uri":uri,"version":1,"languageId":"kscript","text":text}
        }}));
        let opened = client.read();
        assert_eq!(opened["method"], "textDocument/publishDiagnostics");
        assert_eq!(opened["params"]["uri"], uri);
        assert_eq!(opened["params"]["version"], 1);
        let issue = &opened["params"]["diagnostics"][0];
        assert_eq!(issue["code"], "KS_FIELD");
        assert_eq!(issue["range"], range);
        assert_eq!(issue["severity"], 1);

        // Reject stale changes and roll back the entire invalid edit batch.
        let change = |version: u32, changes: Value| {
            json!({"method":"textDocument/didChange","params":{
                "textDocument":{"uri":uri,"version":version},"contentChanges":changes
            }})
        };
        client.send(change(1, json!([{"text":""}])));
        client.send(change(
            2,
            json!([{"range":range,"text":"local"},{"range":span(1,7,7),"text":"!"}]),
        ));
        let complete = |character: u32| {
            json!({"id":"🧭","method":"textDocument/completion","params":{
                "textDocument":{"uri":uri},"position":{"line":1,"character":character}
            }})
        };
        client.send(complete(7)); // Inside a surrogate pair.
        assert_eq!(client.read()["error"]["code"], -32602);
        client.send(complete(23));
        let reply = client.read();
        assert_eq!(reply["id"], "🧭");
        let edit = &reply["result"]["items"][0]["textEdit"];
        assert_eq!(edit, &json!({"newText":"domain","range":range}));
        client.send(change(
            2,
            json!([
                {"range":edit["range"],"text":edit["newText"]},
                {"range":span(1,27,27),"text":"; assert(false)"}
            ]),
        ));
        assert_eq!(
            client.read()["params"],
            json!({"uri":uri,"version":2,"diagnostics":[]})
        );
        client.send(change(3, json!([{"text":"echo '🧭'; echo $"}])));
        let syntax = client.read();
        let issue = &syntax["params"]["diagnostics"][0];
        assert_eq!(issue["code"], "KS_SYNTAX");
        assert_eq!(issue["range"], span(0, 16, 17));

        client
            .send(json!({"method":"textDocument/didClose","params":{"textDocument":{"uri":uri}}}));
        assert_eq!(client.read()["params"], json!({"uri":uri,"diagnostics":[]}));
        client.send(complete(0));
        assert_eq!(client.read()["error"]["code"], -32602);
        client.finish();
    }

    #[test]
    fn imports_are_inert_and_buffers_are_isolated() {
        let mut client = Client::start();
        client.initialize();
        let source = "import \"./libraries/kscript-mcp/src/index.kscript\" as mcp\necho mcp.re";
        for (uri, text, code) in [
            ("file:///main.kscript", source, json!("KS_IMPORT")),
            (
                "untitled:other",
                "folder->copy(to: destination, recursive)",
                Value::Null,
            ),
            (
                "untitled:third",
                "echo 'no output'; assert(false)",
                Value::Null,
            ),
        ] {
            client.send(json!({"method":"textDocument/didOpen","params":{
                "textDocument":{"uri":uri,"version":1,"languageId":"kscript","text":text}
            }}));
            assert_eq!(client.read()["params"]["diagnostics"][0]["code"], code);
        }
        client.send(json!({"id":1,"method":"textDocument/completion","params":{
            "textDocument":{"uri":"file:///main.kscript"},"position":{"line":1,"character":11}
        }}));
        assert_eq!(client.read()["result"]["items"], json!([]));
        client.finish();
    }

    #[test]
    fn invalid_json_and_lifecycle_errors_leave_the_stream_usable() {
        let mut client = Client::start();
        client
            .server
            .stdin
            .as_mut()
            .unwrap()
            .write_all(b"Content-Length: 1\r\n\r\n?")
            .unwrap();
        assert_eq!(client.read()["error"]["code"], -32700);
        client.send(json!({"id":9,"method":"shutdown"}));
        assert_eq!(client.read()["error"]["code"], -32002);
        client.initialize();
        client.send(json!({"id":8,"method":"initialize"}));
        assert_eq!(client.read()["error"]["code"], -32600);
        client.send(json!({"id":7,"method":"workspace/executeCommand"}));
        assert_eq!(client.read()["error"]["code"], -32601);
        client.finish();
    }

    #[test]
    fn invalid_frames_and_premature_exit_fail_without_polluting_stdout() {
        let exit = r#"{"jsonrpc":"2.0","method":"exit"}"#;
        for input in [
            "Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}".into(),
            "Content-Length: -1\r\n\r\n".into(),
            "Content-Length: 1048577\r\n\r\n".into(),
            "Content-Length: 3\r\n\r\n{}".into(),
            "Content-Type: application/json\r\n\r\n".into(),
            format!(
                "Content-Length: 2\r\nPadding: {}\r\n\r\n{{}}",
                " ".repeat(8192)
            ),
            format!("Content-Length: {}\r\n\r\n{exit}", exit.len()),
        ] {
            let mut server = cli()
                .args(["lsp", "--env", "local"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            server
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
            let output = server.wait_with_output().unwrap();
            assert_eq!(output.status.code(), Some(1));
            assert!(output.stdout.is_empty());
            assert_eq!(
                String::from_utf8(output.stderr).unwrap().trim(),
                "KS_LSP_IO"
            );
        }
    }
}
