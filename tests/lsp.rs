use crate::support;
use serde_json::Value;
use std::process::Command;

fn lsp_catalogue() -> std::path::PathBuf {
    support::catalogue_for(support::Catalogue::new().add(support::stand_in::lsp()))
}

fn cli() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
    command
        .env_remove("KSCRIPT_ENV")
        .env("KSCRIPT_CATALOG", lsp_catalogue());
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
            Self::launch(&mut cli())
        }

        fn launch(command: &mut Command) -> Self {
            Self::launch_with(command, None)
        }

        fn launch_with(command: &mut Command, workspace: Option<&std::path::Path>) -> Self {
            let folders: Vec<_> = workspace.into_iter().collect();
            Self::launch_in(command, &folders)
        }

        fn launch_in(command: &mut Command, folders: &[&std::path::Path]) -> Self {
            command.arg("lsp");
            for root in folders {
                command.arg("--workspace").arg(root);
            }
            let mut server = command
                .args(["--env", "dev"])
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
                        .unwrap_or_else(|| panic!("Expected LSP frame, received {line:?}"))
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
            let mut reply = self.every();
            // The programs of these tests leave names unused, to be looked at.
            if let Some(found) = reply
                .pointer_mut("/params/diagnostics")
                .and_then(Value::as_array_mut)
            {
                found.retain(|issue| issue["code"] != "KS_UNUSED");
            }
            reply
        }

        /// `read` with the warnings about unused names.
        fn every(&self) -> Value {
            let reply = self.replies.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(reply["jsonrpc"], "2.0");
            reply
        }

        fn initialize(&mut self) -> Value {
            self.send(json!({"id":0,"method":"initialize","params":{"processId":null,"rootUri":null,"capabilities":{},"initializationOptions":{"codeLens":true}}}));
            let reply = self.read();
            assert_eq!(reply["id"], 0);
            let capabilities = &reply["result"]["capabilities"];
            assert_eq!(capabilities["positionEncoding"], "utf-16");
            assert_eq!(capabilities["textDocumentSync"]["openClose"], true);
            assert_eq!(capabilities["textDocumentSync"]["change"], 2);
            assert!(capabilities["completionProvider"].is_object());
            self.send(json!({"method":"initialized","params":{}}));
            capabilities.clone()
        }

        /// The next answer. Another open file can change its problems first.
        fn answer(&self) -> Value {
            loop {
                let reply = self.read();
                if reply["method"] != "textDocument/publishDiagnostics" {
                    return reply;
                }
            }
        }

        /// What is shown for a file from now on.
        fn problems(&self, uri: &str) -> Value {
            loop {
                let reply = self.read();
                assert_eq!(reply["method"], "textDocument/publishDiagnostics");
                if reply["params"]["uri"] == uri {
                    return reply["params"]["diagnostics"].clone();
                }
            }
        }

        fn request(&mut self, method: &str, params: Value) -> Value {
            self.send(json!({"method":method,"id":11,"params":params}));
            let reply = self.answer();
            assert_eq!(reply["id"], 11);
            assert!(reply.get("error").is_none(), "{method}: {reply}");
            reply["result"].clone()
        }

        fn open(&mut self, uri: &str, text: &str) -> Value {
            self.send(
                json!({"method":"textDocument/didOpen","params":{"textDocument":{
                    "uri":uri,"version":1,"languageId":"kscript","text":text
                }}}),
            );
            self.problems(uri)
        }

        fn keywords(&mut self, uri: &str, source: &str) -> Vec<String> {
            assert_eq!(self.open(uri, source), json!([]));
            let tokens = self.request(
                "textDocument/semanticTokens/full",
                json!({"textDocument":{"uri":uri}}),
            );
            let lines: Vec<_> = source.lines().collect();
            let (mut line, mut col, mut found) = (0, 0, vec![]);
            for item in tokens["data"].as_array().unwrap().chunks_exact(5) {
                let delta = item[0].as_u64().unwrap() as usize;
                line += delta;
                if delta != 0 {
                    col = 0;
                }
                col += item[1].as_u64().unwrap() as usize;
                // Index 8 of the server's legend is `keyword`.
                if item[3] == 8 {
                    let end = col + item[2].as_u64().unwrap() as usize;
                    found.push(lines[line][col..end].to_owned());
                }
            }
            found
        }

        fn editor() -> Option<Self> {
            let mut client = Self::start();
            let capabilities = client.initialize();
            let sibling = std::path::Path::new(env!("CARGO_BIN_EXE_kscript"))
                .with_file_name("kscript-libraries-v1.json");
            let catalog = if sibling.is_file() {
                sibling
            } else {
                lsp_catalogue()
            };
            let data: Value = serde_json::from_slice(&std::fs::read(catalog).unwrap()).unwrap();
            let package: Value =
                serde_json::from_str(data["files"]["kscript-lsp/kscript.json"].as_str().unwrap())
                    .unwrap();
            if package["version"] == "0.1.0" {
                assert!(capabilities.get("hoverProvider").is_none());
                client.send(json!({"method":"textDocument/hover","id":44}));
                assert_eq!(client.read()["error"]["code"], -32601);
                client.finish();
                return None;
            }
            for key in [
                "hoverProvider",
                "definitionProvider",
                "typeDefinitionProvider",
                "referencesProvider",
                "documentHighlightProvider",
                "documentSymbolProvider",
                "workspaceSymbolProvider",
                "inlayHintProvider",
                "foldingRangeProvider",
            ] {
                assert_eq!(capabilities[key], true, "{key}");
            }
            assert_eq!(capabilities["renameProvider"]["prepareProvider"], true);
            assert_eq!(capabilities["semanticTokensProvider"]["full"], true);
            assert_eq!(capabilities["experimental"]["kscriptDocs"], true);
            assert_eq!(
                capabilities["documentFormattingProvider"],
                cfg!(feature = "fmt")
            );
            assert!(capabilities["codeLensProvider"].is_object());
            Some(client)
        }

        fn finish(mut self) {
            self.send(json!({"method":"shutdown","id":4}));
            assert_eq!(self.answer(), json!({"jsonrpc":"2.0","id":4,"result":null}));
            self.send(json!({"method":"exit"}));
            assert!(self.server.wait().unwrap().success());
            assert!(self.replies.recv().is_err());
        }
    }

    fn span(line: u32, start: u32, end: u32) -> Value {
        json!({"start":{"line":line,"character":start},"end":{"line":line,"character":end}})
    }

    #[test]
    fn a_method_of_a_type_block_is_followed_and_renamed() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:step";
        let text = "type Step with [string] {\n    /// Loud.\n    fn shout(): string => this->upper()\n}\nlet step: Step = 'go'\necho step->shout()\n";
        assert_eq!(c.open(uri, text), json!([]));
        let call = point(uri, 5, 12);
        assert_eq!(
            c.request("textDocument/definition", call.clone()),
            json!({"uri":uri,"range":span(2,7,12)})
        );
        assert_eq!(
            c.request("textDocument/hover", call.clone())["contents"]["value"],
            "fn shout(): string\n\nLoud."
        );
        let mut rename = call;
        rename["newName"] = json!("yell");
        let edit = c.request("textDocument/rename", rename);
        assert_eq!(edit["changes"][uri].as_array().unwrap().len(), 2, "{edit}");
    }

    #[test]
    fn contextual_declaration_words_are_keywords() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let source = "struct U {\n    a: private set int = 0\n}\njson A for U strict {}\nerror E(status: 409, exposed) { id: int }\nfn p(): bool => true\nfn f(): int->can(p) => 1\nlet json = 1\necho json\n";
        let found = c.keywords("untitled:contextual", source);
        for word in [
            "private", "set", "json", "for", "strict", "error", "status", "exposed", "can",
        ] {
            assert!(found.iter().any(|w| w == word), "{word} {found:?}");
        }
        // A binding of the same name stays an ordinary word.
        assert_eq!(found.iter().filter(|w| *w == "json").count(), 1);
        c.finish();
    }

    #[test]
    fn words_that_start_an_expression_are_keywords() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let source = "fn f(x: int): int => x\nlet a = match f(2) {\n    2 => 1,\n    any => 0,\n}\nlet t = spawn f(a)\necho await t\nlet p = parallel {\n    one: f(1),\n}\necho p.one\n";
        let found = c.keywords("untitled:expression-words", source);
        for word in ["match", "spawn", "await", "parallel"] {
            assert!(found.iter().any(|w| w == word), "{word} {found:?}");
        }
        // As names they stay ordinary words.
        let names = "let match = 1\nlet spawn = 2\nlet parallel = 3\necho spawn\necho parallel\necho {await: parallel, match: 1}.await\n";
        let found = c.keywords("untitled:expression-names", names);
        for word in ["match", "spawn", "await", "parallel"] {
            assert!(!found.iter().any(|w| w == word), "{word} {found:?}");
        }
        c.finish();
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
                {"range":span(1,27,27),"text":"; echo false"}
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
    fn unused_code_is_faded_and_an_unused_import_has_a_fix() {
        let root = std::env::temp_dir().join(format!("ks-lsp-unused-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let text = "import \"./other.kscript\" as other\nlet spare = 1\necho 2\n";
        std::fs::write(root.join("main.kscript"), text).unwrap();
        std::fs::write(root.join("other.kscript"), "export fn one(): int => 1\n").unwrap();
        let root = root.canonicalize().unwrap();
        let uri = &format!("{}/main.kscript", address(&root));
        let mut client = Client::launch_with(&mut cli(), Some(&root));
        client.initialize();
        client.send(
            json!({"method":"textDocument/didOpen","params":{"textDocument":{
                "uri":uri,"version":1,"languageId":"kscript","text":text
            }}}),
        );
        let shown = loop {
            let reply = client.every();
            if reply["params"]["uri"] == *uri {
                break reply["params"]["diagnostics"].clone();
            }
        };
        let found: Vec<_> = shown.as_array().unwrap().iter().collect();
        assert_eq!(found.len(), 2, "{shown}");
        for issue in &found {
            assert_eq!(issue["code"], "KS_UNUSED");
            assert_eq!(issue["severity"], 2);
            assert_eq!(issue["tags"], json!([1]));
        }
        let actions = client.request(
            "textDocument/codeAction",
            json!({"textDocument":{"uri":uri},"range":span(0, 30, 30),"context":{"diagnostics":[]}}),
        );
        let edit = &actions[0]["edit"]["changes"][uri][0];
        assert_eq!(edit["newText"], "", "{actions}");
        assert_eq!(
            edit["range"],
            json!({"start":{"line":0,"character":0},"end":{"line":1,"character":0}})
        );
        client.finish();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_lowercase_type_name_is_an_editor_error() {
        let mut client = Client::start();
        client.initialize();
        let diagnostics = client.open("untitled:types.kscript", "interface user { name: string }");
        let issue = &diagnostics[0];
        assert_eq!(issue["code"], "KS_NAMING");
        assert_eq!(issue["range"], span(0, 10, 14));
        assert_eq!(issue["severity"], 1);
        client.finish();
    }

    #[test]
    fn an_edit_past_the_line_end_applies_at_the_line_end() {
        let mut client = Client::start();
        client.initialize();
        let uri = "untitled:clamp.kscript";
        client.send(json!({"method":"textDocument/didOpen","params":{
            "textDocument":{"uri":uri,"version":1,"languageId":"kscript","text":"let a = 1\r\necho a\n"}
        }}));
        assert_eq!(client.read()["params"]["diagnostics"], json!([]));
        // The protocol clamps a character beyond the line to its length.
        client.send(json!({"method":"textDocument/didChange","params":{
            "textDocument":{"uri":uri,"version":2},
            "contentChanges":[{"range":span(0,99,99),"text":"\r\nlet b = a"},{"range":span(2,99,99),"text":" + b"}]
        }}));
        assert_eq!(
            client.read()["params"],
            json!({"uri":uri,"version":2,"diagnostics":[]})
        );
        client.send(json!({"method":"textDocument/didChange","params":{
            "textDocument":{"uri":uri,"version":3},
            "contentChanges":[{"range":span(9,0,0),"text":"x"}]
        }}));
        client.send(json!({"id":7,"method":"textDocument/hover","params":{
            "textDocument":{"uri":uri},"position":{"line":2,"character":99}
        }}));
        // A line outside the document is still refused, leaving version 2.
        let reply = client.read();
        assert_eq!(reply["id"], 7);
        assert!(reply.get("error").is_none(), "{reply}");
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
                json!("KS_TEST_ONLY"),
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

    #[test]
    fn a_name_with_forms_goes_to_the_form_that_the_receiver_chooses() {
        let mut c = Client::start();
        c.initialize();
        let uri = "untitled:forms.kscript";
        let source = "fn twice(self: int): string => 'i'\nfn twice(self: float): string => 'f'\necho 5->twice()\necho 2.5->twice()\necho twice(5)\necho twice(2.5)";
        assert_eq!(c.open(uri, source), json!([]));
        for (line, form) in [(2, 0), (3, 1), (4, 0), (5, 1)] {
            let text = source.lines().nth(line).unwrap();
            let at = point(uri, line as u32, text.find("twice").unwrap() as u32 + 1);
            let found = c.request("textDocument/definition", at.clone());
            assert_eq!(found["range"]["start"]["line"], form, "{text}: {found}");
            let hover = c.request("textDocument/hover", at.clone());
            let kind = ["self: int", "self: float"][form];
            assert!(hover.to_string().contains(kind), "{text}: {hover}");
            // A rename would reach some of the calls only.
            assert_eq!(
                c.request("textDocument/prepareRename", at),
                Value::Null,
                "{text}"
            );
        }
    }

    #[test]
    fn a_method_with_forms_in_another_file_goes_to_its_form() {
        let lib = "export fn twice(self: int): string => 'i'\nexport fn twice(self: float): string => 'f'\n";
        let main = "import './lib.kscript' as lib\nfn half(self: int): int => self - 1\nfn half(self: float): float => self / 2.0\necho 5->twice()\necho 2.5->twice()\necho lib.twice(5)\necho lib.twice(2.5)\necho 2.5->h";
        let program = crate::support::program::Program::new(main).file("lib.kscript", lib);
        // The temporary folder of macOS is behind a link, which no workspace may
        // be.
        let root = program.0.canonicalize().unwrap();
        let uri = format!("{}/main.kscript", address(&root));
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        c.initialize();
        c.open(&uri, main);
        let offered = c.request("textDocument/completion", point(&uri, 7, 11));
        let list = offered["items"].as_array().or(offered.as_array()).unwrap();
        // One entry a name: the form for this receiver is what the call gets.
        assert_eq!(list.len(), 1, "{offered}");
        assert_eq!(list[0]["label"], "half()", "{offered}");
        let whole = main.trim_end_matches("\necho 2.5->h");
        c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":whole}]}}));
        assert_eq!(c.problems(&uri), json!([]));
        for (line, column, form) in [(3, 10, 0), (4, 12, 1), (5, 10, 0), (6, 10, 1)] {
            let at = point(&uri, line, column);
            let found = c.request("textDocument/definition", at.clone());
            assert_eq!(found["range"]["start"]["line"], form, "{line}: {found}");
            let hover = c.request("textDocument/hover", at);
            let kind = ["self: int", "self: float"][form];
            assert!(hover.to_string().contains(kind), "{line}: {hover}");
        }
        // The uses of one form are the calls that chose it.
        let lib_uri = format!("{}/lib.kscript", address(&root));
        c.open(&lib_uri, lib);
        for (declared, lines) in [(0, [3, 5]), (1, [4, 6])] {
            let mut asked = point(&lib_uri, declared, 11);
            asked["context"] = json!({"includeDeclaration": false});
            let found = c.request("textDocument/references", asked);
            let mut at: Vec<_> = found
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["range"]["start"]["line"].as_u64().unwrap())
                .collect();
            at.sort_unstable();
            assert_eq!(at, lines, "{found}");
        }
    }

    fn point(uri: &str, line: u32, character: u32) -> Value {
        json!({"textDocument":{"uri":uri},"position":{"line":line,"character":character}})
    }

    #[test]
    fn a_pattern_has_a_type_a_colour_and_named_groups() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:pattern";
        let text = "let word = /(?<year>\\d+)/i\nlet m = \"a 2026\"->find(word)\nif m != null {\n    echo m.groups.year\n}\n";
        assert_eq!(c.open(uri, text), json!([]));
        for (column, line, ty) in [(4, 0, "word: regex"), (4, 1, "m: Match?")] {
            let hover = c.request("textDocument/hover", point(uri, line, column));
            assert_eq!(hover["contents"]["value"], format!("let {ty}"));
        }
        let tokens = c.request("textDocument/semanticTokens/full", point(uri, 0, 0));
        // let, word, the pattern.
        let start = "let word = ".len();
        let data: Vec<_> = tokens["data"].as_array().unwrap().chunks(5).collect();
        assert_eq!(data[2][1], start - 4);
        assert_eq!(data[2][2], "/(?<year>\\d+)/i".len());
        let items = c.request("textDocument/completion", point(uri, 3, 18));
        let items = items.get("items").unwrap_or(&items);
        let labels: Vec<_> = items
            .as_array()
            .unwrap()
            .iter()
            .map(|i| &i["label"])
            .collect();
        assert_eq!(labels, ["year"]);
        c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[{"range":span(3,18,22),"text":"yaer"}]}}));
        let found = &c.read()["params"]["diagnostics"][0];
        assert_eq!(found["code"], "KS_FIELD");
        assert_eq!(found["range"], span(3, 18, 22));
        c.finish();
    }

    #[test]
    fn compiler_hover_definitions_signature_and_utf16_edits() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:🦀";
        let text = "type Count with [int] { min: 0 }\r\n/// Doubles a count.\r\nfn double(value: Count): int {\r\n    return value * 2\r\n}\r\nlet count: Count = 3\r\nlet result = double(count)\r\necho '🧭'; echo result";
        assert_eq!(c.open(uri, text), json!([]));
        let value = point(uri, 7, 17);
        let hover = c.request("textDocument/hover", value.clone());
        assert_eq!(
            hover["contents"],
            json!({"kind":"plaintext","value":"let result: int"})
        );
        assert_eq!(hover["range"], span(7, 16, 22));
        assert_eq!(
            c.request("textDocument/definition", value.clone()),
            json!({"uri":uri,"range":span(6,4,10)})
        );
        assert_eq!(
            c.request("textDocument/typeDefinition", point(uri, 6, 21))["range"],
            span(0, 5, 10)
        );
        let info = c.request("textDocument/hover", point(uri, 6, 15));
        assert_eq!(
            info["contents"]["value"],
            "fn double(value: Count): int\n\nDoubles a count."
        );
        let help = c.request("textDocument/signatureHelp", point(uri, 6, 22));
        assert_eq!(
            help["signatures"][0]["parameters"][0]["label"],
            json!([10, 15])
        );
        assert_eq!(help["signatures"][0]["documentation"], "Doubles a count.");
        let symbols = c.request("textDocument/documentSymbol", value.clone());
        assert_eq!(symbols[1]["children"][0]["selectionRange"], span(2, 10, 15));
        assert_eq!(symbols[1]["kind"], 12);
        assert_eq!(
            c.request("textDocument/foldingRange", value.clone())[0]["endLine"],
            4
        );
        let mut hints = value.clone();
        hints["range"] = span(6, 0, 12);
        assert_eq!(
            c.request("textDocument/inlayHint", hints),
            json!([{"kind":1,"label":": int","position":{"line":6,"character":10},"paddingRight":false}])
        );
        let tokens = c.request("textDocument/semanticTokens/full", value.clone());
        assert_eq!(tokens["data"].as_array().unwrap().len() % 5, 0);
        assert!(tokens["data"].as_array().unwrap().len() > 20);
        let lenses = c.request("textDocument/codeLens", value.clone());
        assert_eq!(lenses[1]["command"]["command"], "kscript.showReferences");
        assert_eq!(
            lenses[1]["command"]["arguments"][2][0]["range"],
            span(6, 13, 19)
        );
        c.send(json!({"method":"textDocument/hover","id":6,"params":point(uri,7,7)}));
        assert_eq!(c.read()["error"]["code"], -32602);
        c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[{"range":span(6,13,26),"text":"'hi'"}]}}));
        assert_eq!(c.read()["params"]["diagnostics"], json!([]));
        assert_eq!(
            c.request("textDocument/hover", value)["contents"]["value"],
            "let result: string"
        );
        c.finish();
    }

    #[test]
    fn builder_parameters_and_contextual_enum_uses_have_local_definitions() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:builders";
        let source = "import './setup.kscript' as config\nconfig local { fn build(s: Setup) => s }\nconfig next(extends: local) { fn build(s: Setup) => s }\necho s";
        c.open(uri, source);
        for (line, source) in source.lines().enumerate().skip(1).take(2) {
            let line = line as u32;
            let at = source.rfind("s }").unwrap() as u32;
            let start = source.find("s: Setup").unwrap() as u32;
            assert_eq!(
                c.request("textDocument/definition", point(uri, line, at))["range"],
                span(line, start, start + 1)
            );
        }
        assert_eq!(
            c.request("textDocument/definition", point(uri, 3, 5)),
            Value::Null
        );
        assert_eq!(
            c.request("textDocument/definition", point(uri, 2, 23))["range"],
            span(1, 7, 12)
        );
        let uri = "untitled:mode";
        assert_eq!(
            c.open(
                uri,
                "enum Mode { site, worker }\nfn run(as: Mode) => as\nrun(as: site)"
            ),
            json!([])
        );
        assert_eq!(
            c.request("textDocument/definition", point(uri, 2, 10))["range"],
            span(0, 12, 16)
        );
        assert_eq!(
            c.request("textDocument/completion", point(uri, 2, 10))["items"][0]["textEdit"],
            json!({"range":span(2,8,12),"newText":"site"})
        );
        c.finish();
    }

    #[test]
    fn a_shadowed_permission_flag_refers_to_its_local_binding() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:permission";
        let source = "fn grant(allowed: bool) => allowed\nlet allowed = false\necho grant(allowed)";
        assert_eq!(c.open(uri, source), json!([]));
        assert_eq!(
            c.request("textDocument/definition", point(uri, 2, 13))["range"],
            span(1, 4, 11)
        );
        let mut p = point(uri, 1, 5);
        p["newName"] = json!("decision");
        let edit = c.request("textDocument/rename", p);
        assert_eq!(edit["changes"][uri].as_array().unwrap().len(), 2);
    }

    #[test]
    fn the_type_of_a_json_block_is_renamed_and_completed() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:typed-block";
        let source = "struct Repo { name: string }\nlet r = ```json Repo\n{\"name\": \"k\"}\n```\necho r.name";
        assert_eq!(c.open(uri, source), json!([]));
        assert_eq!(
            c.request("textDocument/definition", point(uri, 1, 17))["range"],
            span(0, 7, 11)
        );
        let mut p = point(uri, 0, 8);
        p["newName"] = json!("Project");
        let edit = c.request("textDocument/rename", p);
        let edits = edit["changes"][uri].as_array().unwrap();
        assert!(
            edits.iter().any(|e| e["range"] == span(1, 16, 20)),
            "{edit}"
        );
        let typed = "struct Repo { name: string }\nlet r = ```json Re";
        c.open("untitled:typing", typed);
        let answer = c.request("textDocument/completion", point("untitled:typing", 1, 18));
        let items = answer["items"].as_array().unwrap();
        assert!(items.iter().any(|item| item["label"] == "Repo"), "{answer}");
    }

    #[test]
    fn renaming_a_struct_reaches_derived_fields() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:derived";
        let source = "struct User { id: int }\nstruct Public { id from User }";
        assert_eq!(c.open(uri, source), json!([]));
        let mut p = point(uri, 0, 8);
        p["newName"] = json!("Member");
        let edit = c.request("textDocument/rename", p);
        assert_eq!(edit["changes"][uri].as_array().unwrap().len(), 2);
        c.finish();
    }

    #[test]
    fn export_lists_and_returned_views_share_the_symbol_model() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:lists";
        let text = "import 'view.kscript' as view\nexport { page }\nfn page(title: string) => ```html\n<p>{title}</p>\n```\nfn other(): int => 1\nexport { o }";
        c.open(uri, text);
        // The listed name and the slot lead to their declarations.
        let listed = c.request("textDocument/definition", point(uri, 1, 10));
        assert_eq!(
            listed["range"]["start"],
            json!({"line":2,"character":3}),
            "{listed}"
        );
        let slot = c.request("textDocument/definition", point(uri, 3, 5));
        assert_eq!(
            slot["range"]["start"],
            json!({"line":2,"character":8}),
            "{slot}"
        );
        let found = c.request("textDocument/completion", point(uri, 6, 10));
        let labels: Vec<&str> = found["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["label"].as_str().unwrap())
            .collect();
        assert_eq!(labels, ["other"]);
        c.finish();
    }

    #[test]
    fn lexical_rename_disallows_capture_and_tracks_interpolation_and_named_parameters() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:rename";
        let source = "fn inc(value: int): int => value + 1\nlet x = 1\nif true {\n    let x = x + 1\n    echo x\n}\nlet y = inc(value: x)\necho \"🧭{x}\" // x\necho 'x'";
        assert_eq!(c.open(uri, source), json!([]));
        let mut p = point(uri, 1, 4);
        p["context"] = json!({"includeDeclaration":false});
        let refs = c.request("textDocument/references", p.clone());
        assert_eq!(refs.as_array().unwrap().len(), 3);
        assert_eq!(refs[0]["range"], span(3, 12, 13));
        assert_eq!(refs[2]["range"], span(7, 9, 10));
        let highlights = c.request("textDocument/documentHighlight", p.clone());
        assert_eq!(highlights[0]["kind"], 3);
        assert_eq!(highlights[1]["kind"], 2);
        assert_eq!(
            c.request("textDocument/definition", point(uri, 4, 9))["range"],
            span(3, 8, 9)
        );
        assert_eq!(
            c.request("textDocument/prepareRename", p.clone())["placeholder"],
            "x"
        );
        assert_eq!(
            c.request("textDocument/prepareRename", point(uri, 8, 6)),
            Value::Null
        );
        for invalid in ["y", "if", "x; echo 0", "1abc", ""] {
            p["newName"] = json!(invalid);
            c.send(json!({"id":1,"method":"textDocument/rename","params":p}));
            assert_eq!(c.read()["error"]["code"], -32803, "{invalid}");
        }
        p["newName"] = json!("outer");
        let edits = c.request("textDocument/rename", p);
        assert_eq!(edits["changes"][uri].as_array().unwrap().len(), 4);
        let mut param = point(uri, 6, 13);
        param["newName"] = json!("amount");
        let params = c.request("textDocument/rename", param);
        assert_eq!(params["changes"][uri].as_array().unwrap().len(), 3);
        assert_eq!(params["changes"][uri][2]["range"], span(6, 12, 17));
        let other = "untitled:capture";
        assert_eq!(
            c.open(other, "let x = 1\nif true { let y = 2; echo x }"),
            json!([])
        );
        c.send(json!({"id":1,"method":"textDocument/rename","params":{"textDocument":{"uri":other},"position":{"line":0,"character":4},"newName":"y"}}));
        assert_eq!(c.read()["error"]["code"], -32803);
        c.finish();
    }

    #[test]
    fn calls_completion_and_offline_documentation_obey_the_caret() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:docs";
        let source =
            "let mail: email = 'a@b.co'\necho mail.domain\necho 'mail.domain' // mail.domain\n";
        assert_eq!(c.open(uri, source), json!([]));
        let p = point(uri, 1, 12);
        let items = c.request("textDocument/completion", p.clone());
        assert_eq!(items["items"][0]["kind"], 10);
        assert_eq!(items["items"][0]["detail"], "email.domain: string");
        assert_eq!(
            items["items"][0]["textEdit"],
            json!({"range":span(1,10,16),"newText":"domain"})
        );
        let target = c.request("kscript/docsAt", p.clone());
        assert_eq!(target, json!({"name":"email.domain","range":span(1,10,16)}));
        let docs = c.request("kscript/docs", target);
        assert_eq!(docs["signature"], items["items"][0]["detail"]);
        assert_eq!(
            c.request("kscript/searchDocs", json!({"query":"email.","limit":1}))
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let suggestion = c.request(
            "kscript/docsForSuggestion",
            json!({"textDocument":{"uri":uri},"range":span(1,10,16),"text":"local"}),
        );
        assert_eq!(suggestion["name"], "email.local");
        for col in [13, 28] {
            let p = point(uri, 2, col);
            assert_eq!(
                c.request("textDocument/completion", p.clone())["items"],
                json!([])
            );
            assert_eq!(c.request("textDocument/hover", p), Value::Null);
        }
        let calls = "untitled:calls";
        let text = "fn send(to: string, now?: bool, cc?: string): string => to\nlet value = send('x'->replace('x', 'y'), cc: ";
        assert_eq!(c.open(calls, text)[0]["code"], "KS_SYNTAX");
        let end = text.lines().last().unwrap().len() as u32;
        let help = c.request("textDocument/signatureHelp", point(calls, 1, end));
        assert_eq!(help["activeParameter"], 2);
        assert_eq!(
            help["signatures"][0]["label"],
            text.lines().next().unwrap().split(" =>").next().unwrap()
        );
        let help = c.request("textDocument/signatureHelp", point(calls, 1, 35));
        assert_eq!(help["activeParameter"], 1);
        assert!(
            help["signatures"][0]["label"]
                .as_str()
                .unwrap()
                .starts_with("string->replace(")
        );
        c.finish();
    }

    #[test]
    fn assertions_follow_the_file_across_edits_and_isolated_buffers() {
        let Some(mut client) = Client::editor() else {
            return;
        };
        let source = "echo '🧭'; assert(true)";
        for (uri, test) in [
            ("file:///tmp/check.test.kscript", true),
            ("file:///tests/check.kscript", false),
            ("untitled:check.test.kscript", false),
            ("file:///tmp/main.kscript?name=.test.kscript", false),
            ("file:///tmp/main.kscript#.test.kscript", false),
            ("file:///tmp/math.test.kscript#case", true),
            ("file:///tmp/a.test.kscript/entry.kscript", false),
        ] {
            let diagnostics = client.open(uri, source);
            if test {
                assert_eq!(diagnostics, json!([]));
            } else {
                assert_eq!(diagnostics[0]["code"], "KS_TEST_ONLY");
                assert_eq!(diagnostics[0]["range"], span(0, 11, 23));
            }
            let items = client.request("textDocument/completion", point(uri, 0, 14));
            let suggestion = items["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["label"] == "assert");
            assert_eq!(suggestion.is_some(), test, "{uri}: {items}");
            if let Some(item) = suggestion {
                assert_eq!(item["textEdit"]["range"], span(0, 11, 17));
                assert_eq!(item["detail"], "assert(condition: bool)");
            }
            let help = client.request("textDocument/signatureHelp", point(uri, 0, 18));
            assert_eq!(!help.is_null(), test, "{uri}: {help}");
            let hover = client.request("textDocument/hover", point(uri, 0, 13));
            assert!(
                hover.to_string().contains(".test.kscript"),
                "{uri}: {hover}"
            );
            client.send(json!({"method":"textDocument/didChange","params":{
                "textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":"let check = fn() { assert(false) }"}]
            }}));
            let edited = client.read();
            assert_eq!(
                edited["params"]["diagnostics"][0]["code"],
                if test {
                    Value::Null
                } else {
                    json!("KS_TEST_ONLY")
                },
                "{edited}"
            );
        }
        client.finish();
    }

    #[test]
    fn a_misspelt_literal_key_offers_its_field() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "file:///folder/keys.kscript";
        let source = "interface U { active: bool }\nlet u: U = {actve: false}";
        assert_eq!(c.open(uri, source)[0]["code"], "KS_FIELD");
        let actions = c.request(
            "textDocument/codeAction",
            json!({"textDocument":{"uri":uri},"range":span(1,12,17),"context":{"only":["quickfix"]}}),
        );
        assert_eq!(
            actions[0]["edit"]["changes"][uri][0],
            json!({"range":span(1,12,17),"newText":"active"})
        );
    }

    #[test]
    fn a_bare_update_is_a_write_and_its_errors_have_fixes() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let own = "struct Box {\n  n: int\n  fn add(): Box => Box(n: this.n + 1)\n}\n";
        for (n, (source, line, kind, old, new)) in [
            (
                "let xs = [1]\nxs->push(2)",
                1,
                "quickfix",
                span(0, 0, 3),
                "var",
            ),
            (
                "let xs = [1]\necho xs->pop()",
                1,
                "quickfix",
                span(0, 0, 3),
                "var",
            ),
            (
                "var xs = [1]\nxs->append(2)",
                1,
                "quickfix",
                span(1, 4, 10),
                "push",
            ),
            (
                "let s = '5'\necho int(s)",
                1,
                "quickfix",
                span(1, 5, 11),
                "s->toInt()",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let uri = format!("file:///folder/update{n}.kscript");
            assert_ne!(c.open(&uri, source), json!([]), "{source}");
            let actions = c.request(
                "textDocument/codeAction",
                json!({"textDocument":{"uri":uri},"range":span(line,0,12),"context":{"only":[kind]}}),
            );
            assert_eq!(
                actions[0]["edit"]["changes"][uri.as_str()][0],
                json!({"range":old,"newText":new}),
                "{source}"
            );
        }
        // A `var` that is only updated stays a `var`.
        for (n, (source, offered)) in [
            ("var xs = [1]\nxs->push(2)".to_owned(), false),
            ("var xs = [1]\necho xs->pop()".to_owned(), false),
            ("var s = ' a'\ns->trim()".to_owned(), false),
            (format!("{own}var b = Box(n: 1)\nb->add()"), false),
            ("var xs = [1]\necho xs->push(2)".to_owned(), true),
        ]
        .into_iter()
        .enumerate()
        {
            let uri = format!("file:///folder/kept{n}.kscript");
            assert_eq!(c.open(&uri, &source), json!([]), "{source}");
            let line = source.lines().position(|l| l.starts_with("var")).unwrap();
            let actions = c.request(
                "textDocument/codeAction",
                json!({"textDocument":{"uri":uri},"range":span(line as u32, 0, 8),"context":{"only":["refactor"]}}),
            );
            assert_eq!(
                actions.to_string().contains("\"let\""),
                offered,
                "{source}\n{actions}"
            );
        }
    }

    #[test]
    fn a_match_missing_a_variant_offers_the_arm() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        for (n, (source, line, character, text)) in [
            (
                "// \u{1F9ED}\nenum A { x(n: int), y(m: int), z }\nfn f(a: A): int => match a {\n    A.x(n) => n\n}",
                4,
                0,
                "    A.y(m) => null\n    A.z => null\n",
            ),
            (
                "// \u{1F9ED}\r\nenum A { x(n: int), y }\r\nfn f(a: A): int => match a {\r\n    A.x(n) => n\r\n}\r\n",
                4,
                0,
                "    A.y => null\r\n",
            ),
            (
                "enum A { x(n: int), y }\nfn f(a: A): int => match a { A.x(n) => n }",
                1,
                40,
                ", A.y => null",
            ),
            (
                "struct A { n: int }\nstruct B { m: int }\ntype U = A | B\nfn f(u: U): int => match u {\n    A => u.n\n}",
                5,
                0,
                "    B => null\n",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let uri = format!("file:///folder/match{n}.kscript");
            let found = c.open(&uri, source);
            assert_eq!(found[0]["code"], "KS_MATCH", "{found}");
            let range = found[0]["range"].clone();
            let actions = c.request(
                "textDocument/codeAction",
                json!({"textDocument":{"uri":uri},"range":range,"context":{"only":["quickfix"]}}),
            );
            let edit = &actions[0]["edit"]["changes"][uri.as_str()][0];
            assert_eq!(edit["newText"], text, "{actions}");
            assert_eq!(edit["range"], span(line, character, character), "{actions}");
        }
    }

    #[test]
    fn open_workspace_only_actions_links_tests_and_formatting() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "file:///folder/one.test.kscript";
        let p = point(uri, 0, 0);
        assert_eq!(
            c.open(
                uri,
                "fn testFirst(){assert(true)}\nlet count = 1\ncount += 2"
            )[0]["code"],
            "KS_IMMUTABLE"
        );
        let actions = c.request(
            "textDocument/codeAction",
            json!({"textDocument":{"uri":uri},"range":span(2,0,5),"context":{"only":["quickfix"]}}),
        );
        assert_eq!(
            actions[0]["edit"]["changes"][uri][0],
            json!({"range":span(1,0,3),"newText":"var"})
        );
        assert_eq!(
            c.request("kscript/tests", p.clone())["tests"][0]["name"],
            "testFirst"
        );
        assert_eq!(
            c.request("kscript/blocks", p.clone())["blocks"][0]["range"],
            span(0, 0, 28)
        );
        if cfg!(feature = "fmt") {
            let edits = c.request("textDocument/formatting", p.clone());
            let formatted = c.request("kscript/formatWithFences", p.clone());
            assert_eq!(edits[0]["newText"], formatted["text"]);
            assert_eq!(formatted["version"], 1);
            assert!(
                formatted["text"]
                    .as_str()
                    .unwrap()
                    .contains("    assert(true)")
            );
        }
        let second = "file:///folder/two.kscript";
        let found = c.open(second,"import './one.test.kscript' as one\nimport '../outside.kscript' as other\nfn testSecond() {}");
        assert_eq!(found[0]["code"], "KS_TEST_ONLY");
        // A closed file is not read, which is no mistake.
        assert_eq!(found[1]["code"], "KS_IMPORT");
        assert_eq!(found[1]["severity"], 3);
        let links = c.request("textDocument/documentLink", point(second, 0, 1));
        assert_eq!(links.as_array().unwrap().len(), 1);
        assert_eq!(links[0]["target"], uri);
        let renames = c.request(
            "workspace/willRenameFiles",
            json!({"files":[
                {"oldUri":uri,"newUri":"file:///folder/new.test.kscript"}
            ]}),
        );
        assert_eq!(
            renames["changes"][second],
            json!([{
                "newText":"./new.test.kscript","range":span(0,8,26)
            }])
        );
        for target in [
            "file:///other/new.kscript",
            "file:///folder/../outside.kscript",
            "file:///folder/a'code.kscript",
            "https://example.com/remote.kscript",
        ] {
            let edits = c.request(
                "workspace/willRenameFiles",
                json!({"files":[{"oldUri":uri,"newUri":target}]}),
            );
            assert_eq!(edits, json!({"changes":{}}));
        }
        let query = json!({"query":"TEST"});
        assert_eq!(
            c.request("workspace/symbol", query.clone())
                .as_array()
                .unwrap()
                .len(),
            2
        );
        c.send(json!({"method":"textDocument/didClose","params":{"textDocument":{"uri":uri}}}));
        assert_eq!(c.read()["params"]["diagnostics"], json!([]));
        let matches = c.request("workspace/symbol", query);
        assert_eq!(matches.as_array().unwrap().len(), 1);
        assert_eq!(matches[0]["location"]["uri"], second);
        c.finish();
    }

    #[cfg(feature = "fmt")]
    #[test]
    fn formatter_selection_applies_to_unsaved_buffers() {
        let project = std::env::temp_dir().join(format!("ks-lsp-fmt-{}", std::process::id()));
        std::fs::create_dir(&project).unwrap();
        std::fs::write(
            project.join("kscript.json"),
            r#"{"schemaVersion":1,"dependencies":{"kscript/fmt":{"version":"0.1.0"}}}"#,
        )
        .unwrap();
        let selected = cli()
            .current_dir(&project)
            .args(["lib", "get", "--omit=ci"])
            .output()
            .unwrap();
        assert!(selected.status.success(), "{selected:?}");
        let mut client = Client::launch(cli().current_dir(&project));
        let capabilities = client.initialize();
        assert_ne!(capabilities["documentFormattingProvider"], true);
        assert_ne!(
            capabilities["experimental"]["kscriptFormatWithFences"],
            true
        );
        let uri = "untitled:omitted";
        assert_eq!(client.open(uri, "echo  1"), json!([]));
        for method in ["textDocument/formatting", "kscript/formatWithFences"] {
            client.send(json!({"id":1,"method":method,"params":point(uri,0,0)}));
            assert_eq!(client.read()["error"]["code"], -32601);
        }
        client.finish();
        std::fs::remove_dir_all(project).unwrap();
    }

    #[test]
    fn optional_interface_fields_keep_their_marker_in_details() {
        let Some(mut client) = Client::editor() else {
            return;
        };
        let uri = "untitled:optional";
        let source = "interface User { name: string, nick?: string }\nlet user: User = {name: 'a'}\necho user.nick";
        client.open(uri, source);
        let data = client.request("textDocument/completion", point(uri, 2, 10));
        let details: Vec<_> = data["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["detail"].clone())
            .collect();
        assert!(details.contains(&"User.nick?: string".into()), "{data}");
        assert!(details.contains(&"User.name: string".into()), "{data}");
    }

    #[test]
    fn member_details_and_inferred_types_survive_unfinished_lines() {
        let Some(mut client) = Client::editor() else {
            return;
        };
        let uri = "untitled:fields";
        let source = "enum Mode { read, write }\ninterface User { name: string, mode: Mode }\nlet user: User = {name: 'a', mode: Mode.read}\necho user.mode\nlet upper = 'a'->upper()\necho upper->";
        assert_eq!(client.open(uri, source)[0]["code"], "KS_SYNTAX");
        assert_eq!(
            client.request("textDocument/definition", point(uri, 3, 12))["range"],
            span(1, 31, 35)
        );
        assert_eq!(
            client.request("textDocument/typeDefinition", point(uri, 3, 12))["range"],
            span(0, 5, 9)
        );
        assert_eq!(
            client.request("textDocument/hover", point(uri, 2, 41))["contents"]["value"],
            "Mode.read"
        );
        let data = client.request("textDocument/completion", point(uri, 3, 11));
        assert_eq!(data["items"][0]["detail"], "User.mode: Mode");
        assert_eq!(
            client.request("textDocument/hover", point(uri, 4, 5))["contents"]["value"],
            "let upper: string"
        );
        let items = client.request("textDocument/completion", point(uri, 5, 12));
        assert!(
            items["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["detail"] == "string->lower(): string")
        );
        client.finish();
    }

    #[test]
    fn a_result_with_a_fallback_shows_it_on_hover() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:fallback";
        let text = "fn read<T>(text: string, fallback: T): T catch fallback => text->parseJson()\nlet count: int? = read('5', null)\necho count ?? 0";
        assert_eq!(c.open(uri, text), json!([]));
        assert_eq!(
            c.request("textDocument/hover", point(uri, 1, 19))["contents"]["value"],
            "fn read<T>(text: string, fallback: T): T catch fallback"
        );
        c.finish();
    }

    #[test]
    fn block_declared_types_hover_and_navigate_to_the_block() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let lib = "file:///folder/orm.kscript";
        let main = "file:///folder/app.kscript";
        let library = "export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }\nexport interface Model { columns: map }\nexport fn block(name: string): Model => {columns: {}}\nexport fn field(self: Model, name: string, type: FieldType): Model => {columns: self.columns->set(name, type)}";
        assert_eq!(c.open(lib, library), json!([]));
        let source = "import './orm.kscript' as model\nmodel Book {\n    id: int,\n    title: string\n}\nfn show(book: Book): string => book.title\n";
        assert_eq!(c.open(main, source), json!([]));
        let p = point(main, 5, 15);
        assert_eq!(
            c.request("textDocument/definition", p.clone()),
            json!({"uri":main,"range":span(1,6,10)})
        );
        assert!(
            c.request("textDocument/hover", p)["contents"]["value"]
                .as_str()
                .is_some_and(|text| text.contains("model Book")),
        );
        assert_eq!(
            c.request("textDocument/definition", point(main, 5, 37))["range"],
            span(3, 4, 9)
        );
        c.finish();
    }

    #[test]
    fn navigation_uses_only_open_same_directory_exports_without_resolving_imports() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let source = "file:///folder/one.kscript";
        let lib = "file:///folder/two.kscript";
        let main = "import './two.kscript' as helper\necho helper.price(2)\necho helper.hidden()";
        assert_eq!(c.open(source, main)[0]["code"], "KS_IMPORT");
        let p = point(source, 1, 13);
        assert_eq!(c.request("textDocument/definition", p.clone()), Value::Null);
        let library = "export type Count with [int] { min: 0 }\n/// The price.\nexport fn price(n: int): Count => n\nfn hidden(): int => 1";
        assert_eq!(c.open(lib, library), json!([]));
        assert_eq!(
            c.request("textDocument/definition", p.clone()),
            json!({"uri":lib,"range":span(2,10,15)})
        );
        assert_eq!(
            c.request("textDocument/typeDefinition", p.clone()),
            json!({"uri":lib,"range":span(0,12,17)})
        );
        assert_eq!(
            c.request("textDocument/hover", p.clone())["contents"]["value"],
            "export fn price(n: int): Count\n\nThe price."
        );
        assert_eq!(
            c.request("textDocument/definition", point(source, 2, 13)),
            Value::Null
        );
        let other = "file:///folder/elsewhere/three.kscript";
        assert_eq!(
            c.open(other, &main.replace("./two", "../two"))[0]["code"],
            "KS_PRIVATE"
        );
        assert_eq!(
            c.request("textDocument/definition", point(other, 1, 13)),
            Value::Null
        );
        c.send(json!({"method":"textDocument/didClose","params":{"textDocument":{"uri":lib}}}));
        assert_eq!(c.read()["params"]["diagnostics"], json!([]));
        assert_eq!(c.request("textDocument/definition", p), Value::Null);
        c.finish();
    }

    #[test]
    fn listed_names_navigate_like_qualified_ones() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let source = "file:///folder/main.kscript";
        let lib = "file:///folder/price.kscript";
        let main = "import './price.kscript' { price, Count }\nlet n: Count = price(2)";
        assert_eq!(c.open(source, main)[0]["code"], "KS_IMPORT");
        assert_eq!(
            c.open(
                lib,
                "export type Count with [int] { min: 0 }\nexport fn price(n: int): Count => n"
            ),
            json!([])
        );
        for (line, character, range) in [
            (0, 29, span(1, 10, 15)),
            (1, 16, span(1, 10, 15)),
            (1, 8, span(0, 12, 17)),
        ] {
            assert_eq!(
                c.request("textDocument/definition", point(source, line, character)),
                json!({"uri":lib,"range":range}),
                "{line}:{character}"
            );
        }
        let refs = c.request("textDocument/references", point(lib, 1, 11));
        for range in [span(0, 27, 32), span(1, 15, 20)] {
            assert!(
                refs.as_array()
                    .unwrap()
                    .contains(&json!({"uri":source,"range":range})),
                "{refs}"
            );
        }
        c.finish();
    }

    #[test]
    fn block_navigation_uses_the_imported_export_without_rewriting_the_alias() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let source = "file:///folder/main.kscript";
        let lib = "file:///folder/badge.kscript";
        let main = "import './badge.kscript' as tag\necho tag { title: 'hi' }";
        assert_eq!(c.open(source, main)[0]["code"], "KS_IMPORT");
        assert_eq!(
            c.open(lib, "export fn block(title: string): string => title"),
            json!([])
        );
        let call = point(source, 1, 6);
        assert_eq!(
            c.request("textDocument/definition", call.clone()),
            json!({"uri":lib,"range":span(0,10,15)})
        );
        assert_eq!(
            c.request("textDocument/hover", call.clone())["contents"]["value"],
            "export fn block(title: string): string"
        );
        let refs = c.request("textDocument/references", point(lib, 0, 12));
        assert!(
            refs.as_array()
                .unwrap()
                .contains(&json!({"uri":source,"range":span(1,5,8)}))
        );
        assert_eq!(c.request("textDocument/prepareRename", call), Value::Null);
        c.finish();
    }

    fn block_workspace(label: &str) -> (std::path::PathBuf, String) {
        use std::fs;
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-lsp-{label}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let base = address(&root);
        (root, base)
    }

    /// The address of a folder as a client writes it, on Windows too.
    fn address(folder: &std::path::Path) -> String {
        let path = folder
            .to_str()
            .unwrap()
            .trim_start_matches(r"\\?\")
            .replace('\\', "/")
            .replace(' ', "%20");
        format!("file:///{}", path.trim_start_matches('/'))
    }

    /// A page that takes everything from a bundle, in a checked workspace.
    #[test]
    fn members_of_a_bundle_navigate_and_complete_like_imports() {
        use crate::support::Package;
        let Some(client) = Client::editor() else {
            return;
        };
        client.finish();
        let (root, base) = block_workspace("bundle");
        let library = |name: &str, source: &str, shared: &[&str]| {
            let package = Package::new(name, "1.0.0").shared(shared);
            let package = package.file("src/index.kscript", source);
            package.write_to(&root.join("libraries").join(name.replace('/', "-")));
        };
        let html = "export interface Tag { name: string }\n/// Builds a tag.\nexport fn tag(name: string): Tag => {name: name}\nexport fn open(self: Tag): string => self.name";
        let badge = "export interface Badge { title: string }\nexport fn block(title: string): Badge => {title: title}";
        library("acme/html", html, &[]);
        library("acme/badge", badge, &[]);
        library("acme/unused", "export fn one(): int => 1", &[]);
        let ids = "export type Small with [int] { max: 9 }";
        library("acme/ids", ids, &[]);
        let routes = include_str!("fixtures/route_literals.kscript");
        library("acme/routes", routes, &[]);
        library(
            "acme/site",
            "/// Escapes text.\nexport import \"acme/html\" as html\nexport import \"acme/badge\" as badge\nexport import \"acme/unused\" as unused\nexport import \"acme/absent\" as absent\nexport import \"acme/ids\" as ids\nexport import \"acme/routes\" as routes",
            &[
                "acme/html",
                "acme/badge",
                "acme/unused",
                "acme/absent",
                "acme/ids",
                "acme/routes",
            ],
        );
        let names = ["html", "badge", "unused", "ids", "routes", "site"];
        let declared: serde_json::Map<_, _> = names
            .iter()
            .map(|n| {
                (
                    format!("acme/{n}"),
                    json!({"path": format!("libraries/acme-{n}")}),
                )
            })
            .collect();
        let manifest = json!({"schemaVersion": 1, "dependencies": declared});
        std::fs::write(root.join("kscript.json"), manifest.to_string()).unwrap();
        let main = "import \"acme/site\" as web\nfn show(tag: web.html.Tag): string => tag->open()\necho show(web.html.tag(\"a\"))\nlet b = badge { title: \"x\" }\nfn one(): string => \"\"\necho routes(\"\", {}) { get(/n/:n<web.ids.Small>, one) }\n";
        std::fs::write(root.join("main.kscript"), main).unwrap();
        let source = format!("{base}/main.kscript");
        let file = |name: &str| format!("{base}/libraries/acme-{name}/src/index.kscript");
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        c.initialize();
        assert_eq!(c.open(&source, main), json!([]));
        // The member goes to its line in the bundle, and a name to its library.
        for (line, character, uri, range) in [
            (2, 16, file("site"), span(1, 29, 33)),
            (1, 18, file("site"), span(1, 29, 33)),
            (2, 21, file("html"), span(2, 10, 13)),
            (1, 23, file("html"), span(0, 17, 20)),
            (1, 46, file("html"), span(3, 10, 14)),
            (3, 10, file("badge"), span(1, 10, 15)),
            (5, 37, file("site"), span(5, 28, 31)),
            (5, 41, file("ids"), span(0, 12, 17)),
        ] {
            assert_eq!(
                c.request("textDocument/definition", point(&source, line, character)),
                json!({"uri": uri, "range": range}),
                "{line}:{character}"
            );
        }
        let hover = c.request("textDocument/hover", point(&source, 2, 16));
        let text = hover["contents"]["value"].as_str().unwrap();
        assert!(text.contains("acme/html"), "{text}");
        let renamed = c.request("textDocument/prepareRename", point(&source, 2, 16));
        assert_eq!(renamed, Value::Null);
        let refs = c.request("textDocument/references", point(&file("html"), 2, 11));
        let called = json!({"uri": source, "range": span(2, 19, 22)});
        assert!(refs.as_array().unwrap().contains(&called), "{refs}");
        // A member the saved file does not name completes and checks at once.
        let mut version = 1;
        let mut write = |c: &mut Client, text: &str| {
            version += 1;
            c.send(json!({"method": "textDocument/didChange", "params": {
                "textDocument": {"uri": source, "version": version},
                "contentChanges": [{"text": text}]
            }}));
            c.read()["params"]["diagnostics"].clone()
        };
        write(&mut c, "import \"acme/site\" as web\necho web.unused.");
        let labels = |reply: &Value| -> Vec<String> {
            let items = reply["items"].as_array().unwrap().iter();
            items
                .map(|i| i["label"].as_str().unwrap().to_owned())
                .collect()
        };
        let found = c.request("textDocument/completion", point(&source, 1, 16));
        assert_eq!(labels(&found), ["one()"]);
        write(&mut c, "import \"acme/site\" as web\necho web.");
        let found = c.request("textDocument/completion", point(&source, 1, 9));
        let all = ["html", "badge", "unused", "absent", "ids", "routes"];
        assert_eq!(labels(&found), all);
        assert_eq!(found["items"][0]["detail"], "acme/html 1.0.0");
        let used = "import \"acme/site\" as web\necho web.unused.one()";
        assert_eq!(write(&mut c, used), json!([]));
        let wrong = "import \"acme/site\" as web\necho web.unsed.one()";
        let issues = write(&mut c, wrong);
        assert_eq!(issues[0]["code"], "KS_IMPORT");
        assert_eq!(issues[0]["range"], span(1, 9, 14));
        c.finish();
        // A second program beside a locked one has the members as well.
        let mut lock = cli();
        lock.current_dir(&root);
        let locked = lock.args(["lock", "main.kscript", "--env", "dev"]).output();
        let locked = locked.unwrap();
        assert!(locked.status.success(), "{locked:?}");
        let other = format!("{base}/other.kscript");
        let text = "import \"acme/site\" as web\necho web.html.tag(\"a\").name";
        std::fs::write(root.join("other.kscript"), text).unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        c.initialize();
        assert_eq!(c.open(&other, text), json!([]));
        let place = json!({"uri": file("html"), "range": span(2, 10, 13)});
        let found = c.request("textDocument/definition", point(&other, 1, 15));
        assert_eq!(found, place);
        let refs = c.request("textDocument/references", point(&file("html"), 2, 11));
        let called = json!({"uri": other, "range": span(1, 14, 17)});
        assert!(refs.as_array().unwrap().contains(&called), "{refs}");
        c.finish();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn signature_help_names_the_parameters_of_an_imported_function() {
        let root = std::env::temp_dir().join(format!("ks-lsp-imported-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("lib")).unwrap();
        let library = "/// Greets one.\nexport fn greet(name: string, loud: bool = false): string => name\nfn hidden(secret: int): int => secret\n";
        std::fs::write(root.join("lib/hello.kscript"), library).unwrap();
        let head = "import \"./lib/hello.kscript\" as h { greet }\n";
        std::fs::write(root.join("main.kscript"), head).unwrap();
        let root = root.canonicalize().unwrap();
        let uri = format!("{}/main.kscript", address(&root));
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        c.initialize();
        c.open(&uri, head);
        // The file is unfinished, as it is while a call is typed.
        for (version, line, active) in [
            (2, "echo h.greet(", 0),
            (3, "echo greet(\"a\", ", 1),
            (4, "echo h.greet(loud: ", 1),
        ] {
            let text = format!("{head}{line}");
            c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":version},"contentChanges":[{"text":text}]}}));
            c.problems(&uri);
            let at = u32::try_from(line.len()).unwrap();
            let help = c.request("textDocument/signatureHelp", point(&uri, 1, at));
            let signature = &help["signatures"][0];
            assert_eq!(signature["documentation"], "Greets one.", "{line}: {help}");
            assert_eq!(signature["parameters"].as_array().unwrap().len(), 2);
            assert_eq!(help["activeParameter"], active, "{line}");
        }
        // What the file does not export stays out.
        let text = format!("{head}echo h.hidden(");
        c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":5},"contentChanges":[{"text":text}]}}));
        println!("{}", c.problems(&uri));
        let help = c.request("textDocument/signatureHelp", point(&uri, 1, 14));
        assert_eq!(help, json!(null));
        c.finish();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_import_path_completes_files_folders_and_chosen_libraries() {
        let outer = std::env::temp_dir().join(format!("ks-lsp-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&outer);
        let root = outer.join("app");
        std::fs::create_dir_all(root.join("lib/.hidden")).unwrap();
        std::fs::write(outer.join("beside.kscript"), "").unwrap();
        for file in [
            "lib/hello.kscript",
            "lib/bye.kscript",
            "lib/notes.txt",
            "other.kscript",
        ] {
            std::fs::write(root.join(file), "").unwrap();
        }
        let manifest =
            json!({"schemaVersion": 1, "dependencies": {"acme/slugs": {"path": "slugs"}}});
        std::fs::write(root.join("kscript.json"), manifest.to_string()).unwrap();
        std::fs::write(root.join("main.kscript"), "").unwrap();
        // A folder that is a link out of the granted folder, with a manifest.
        #[cfg(unix)]
        {
            let elsewhere = outer.join("elsewhere");
            std::fs::create_dir_all(&elsewhere).unwrap();
            let theirs = json!({"schemaVersion": 1, "dependencies": {"other/secret": {}}});
            std::fs::write(elsewhere.join("kscript.json"), theirs.to_string()).unwrap();
            std::fs::write(elsewhere.join("main.kscript"), "").unwrap();
            std::os::unix::fs::symlink(&elsewhere, root.join("linked")).unwrap();
        }
        let root = root.canonicalize().unwrap();
        let uri = format!("{}/main.kscript", address(&root));
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        c.initialize();
        c.open(&uri, "");
        let mut version = 1;
        let mut offered = |c: &mut Client, line: &str| {
            version += 1;
            c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":version},"contentChanges":[{"text":line}]}}));
            c.problems(&uri);
            let at = u32::try_from(line.len()).unwrap();
            let answer = c.request("textDocument/completion", point(&uri, 0, at));
            let items = answer["items"].as_array().unwrap().iter();
            items
                .map(|item| item["label"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            offered(&mut c, "import \"./lib/"),
            ["bye.kscript", "hello.kscript"]
        );
        assert_eq!(offered(&mut c, "import \"./lib/he"), ["hello.kscript"]);
        assert_eq!(offered(&mut c, "import \"./"), ["lib/", "other.kscript"]);
        assert_eq!(
            offered(&mut c, "import \""),
            ["acme/slugs", "./lib/", "./other.kscript"]
        );
        assert_eq!(offered(&mut c, "export import \"acme/"), ["acme/slugs"]);
        // Nothing outside the folder that the editor was given.
        for line in ["import \"../", "import \"./lib/../../", "import \"/"] {
            assert_eq!(offered(&mut c, line), Vec::<String>::new(), "{line}");
        }
        // Only a package name is offered: any other key could write code on accept.
        let odd = json!({"schemaVersion": 1, "dependencies": {
            "acme/slugs": {"path": "slugs"},
            "a\"\necho 1\n\"/b": {},
            "Acme/Slugs": {},
            "plain": {},
        }});
        std::fs::write(root.join("kscript.json"), odd.to_string()).unwrap();
        assert_eq!(
            offered(&mut c, "import \""),
            ["acme/slugs", "./lib/", "./other.kscript"]
        );
        #[cfg(unix)]
        {
            let linked = format!("{}/linked/main.kscript", address(&root));
            let line = "import \"";
            c.open(&linked, line);
            let at = u32::try_from(line.len()).unwrap();
            let answer = c.request("textDocument/completion", point(&linked, 0, at));
            let items = answer["items"].as_array().unwrap().iter();
            let labels: Vec<_> = items.filter_map(|item| item["label"].as_str()).collect();
            assert!(!labels.contains(&"other/secret"), "{labels:?}");
        }
        c.finish();
        std::fs::remove_dir_all(outer).unwrap();
    }

    #[test]
    fn moving_a_file_to_another_folder_updates_its_imports_both_ways() {
        let root = std::env::temp_dir().join(format!("ks-lsp-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("lib/deep")).unwrap();
        let main = "import \"./lib/prices.kscript\" as prices\necho prices.total()\n";
        let prices =
            "import \"./rates.kscript\" as rates\nexport fn total(): int => rates.base()\n";
        for (file, text) in [
            ("main.kscript", main),
            ("lib/prices.kscript", prices),
            ("lib/rates.kscript", "export fn base(): int => 3\n"),
        ] {
            std::fs::write(root.join(file), text).unwrap();
        }
        let root = root.canonicalize().unwrap();
        let base = address(&root);
        let at = |file: &str| format!("{base}/{file}");
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        c.initialize();
        assert_eq!(c.open(&at("main.kscript"), main), json!([]));
        let moved = |c: &mut Client, to: &str| {
            let files = json!({"files":[{"oldUri":at("lib/prices.kscript"),"newUri":to}]});
            c.request("workspace/willRenameFiles", files)["changes"].clone()
        };
        // The importer follows the file, and the file still finds what it imports.
        let changes = moved(&mut c, &at("lib/deep/prices.kscript"));
        assert_eq!(
            changes[at("main.kscript")][0]["newText"],
            "./lib/deep/prices.kscript"
        );
        assert_eq!(
            changes[at("lib/prices.kscript")][0]["newText"],
            "../rates.kscript"
        );
        let changes = moved(&mut c, &at("costs.kscript"));
        assert_eq!(changes[at("main.kscript")][0]["newText"], "./costs.kscript");
        assert_eq!(
            changes[at("lib/prices.kscript")][0]["newText"],
            "./lib/rates.kscript"
        );
        // A new place outside the folder of the editor changes nothing.
        let outside = format!("{base}-beside/prices.kscript");
        assert_eq!(moved(&mut c, &outside), json!({}));
        c.finish();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn attributes_and_documented_parameters_are_completed() {
        let mut c = Client::start();
        c.initialize();
        let uri = "file:///folder/doc.kscript";
        let offered = |c: &mut Client, source: &str, line: u32, character: u32| {
            c.open(uri, source);
            let answer = c.request("textDocument/completion", point(uri, line, character));
            c.send(json!({"method":"textDocument/didClose","params":{"textDocument":{"uri":uri}}}));
            c.problems(uri);
            let items = answer["items"].as_array().unwrap().iter();
            items
                .map(|item| item["label"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        let function = "fn add(first: int, second: int): int => first + second\n";
        let text = format!("/// Adds.\n/// - \n{function}");
        assert_eq!(offered(&mut c, &text, 1, 6), ["first", "second"]);
        let text = format!("/// - first: one\n/// - se\n{function}");
        assert_eq!(offered(&mut c, &text, 1, 8), ["second"]);
        assert_eq!(offered(&mut c, "@de", 0, 3), ["deprecated"]);
        let all = offered(&mut c, &format!("@\n{function}"), 0, 1);
        assert!(all.contains(&"example".to_owned()) && all.contains(&"cases".to_owned()));
        c.finish();
    }

    #[test]
    fn block_handler_references_resolve_without_entering_leaf_bodies() {
        use std::fs;
        let (root, base) = block_workspace("handlers");
        let uri = &format!("{base}/main.kscript");
        let lib = &format!("{base}/selection.kscript");
        let library = "export interface State { path: string }
export fn block(): State => {path: ''}
export fn get(self: State, path: string): State => self
export fn group(self: State, prefix: string): State => self
export fn leaveGroup(self: State): State => self
export fn matches(self: State): bool => true
export fn handle(self: State, value: string): bool => true
export fn finish(self: State): bool => false
export fn context(self: State): string => self.path";
        let main = "import './selection.kscript' as api
fn home(path: string): string => path
fn get(): string => 'local'
api {
    group('/') {
        get('/home', home)
        get('/other') { return get() }
    }
}";
        fs::write(root.join("main.kscript"), main).unwrap();
        fs::write(root.join("selection.kscript"), library).unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        if c.initialize()["workspaceSymbolProvider"] != true {
            assert!(!cfg!(feature = "ide"), "workspace capabilities absent");
            c.finish();
            fs::remove_dir_all(root).unwrap();
            return;
        }
        assert_eq!(c.open(uri, main), json!([]));
        let p = point(uri, 5, 21);
        let help = c.request("textDocument/signatureHelp", p);
        assert_eq!(help["activeParameter"], 1, "{help}");
        assert_eq!(
            help["signatures"][0]["parameters"][1]["label"],
            "handler: fn(): string | fn(string): string"
        );
        let inline = c.request("textDocument/signatureHelp", point(uri, 6, 12));
        assert_eq!(
            inline["signatures"][0]["parameters"]
                .as_array()
                .map(Vec::len),
            Some(1)
        );
        for (line, col, file, range) in [
            (5, 10, lib, span(2, 10, 13)),
            (5, 22, uri, span(1, 3, 7)),
            (6, 32, uri, span(2, 3, 6)),
        ] {
            let p = point(uri, line, col);
            assert_eq!(
                c.request("textDocument/definition", p.clone()),
                json!({"uri":file,"range":range}),
                "{p}"
            );
        }
        assert_eq!(
            c.request("textDocument/references", point(uri, 1, 4))
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            c.request("textDocument/prepareRename", point(lib, 8, 12)),
            Value::Null
        );
        c.finish();
        fs::remove_dir_all(root).unwrap();
    }

    // Leaving a nested model out of a response is legal, so it is a warning
    // at the handler, and it goes when the inner model is exposed.
    #[test]
    fn a_skipped_model_field_is_a_warning_at_the_handler() {
        use std::fs;
        let (root, base) = block_workspace("skipped-model");
        let uri = format!("{base}/main.kscript");
        fs::write(
            root.join("orm.kscript"),
            "export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export type Id with [int] { min: 1 }
export struct HasMany<T> { items: list<T>, loaded: bool = false }
export interface Model { table: string }
export fn block(name: string, exposed: bool = false): Model => {table: name}
export fn field(self: Model, name: string, type: FieldType): Model => self",
        )
        .unwrap();
        fs::write(
            root.join("routes.kscript"),
            "export interface State { path: string }
export fn block(): State => {path: ''}
export fn get(self: State, path: string): State => self
export fn matches(self: State): bool => true
export fn handle(self: State, value: any): string => value->toJson()
export fn finish(self: State): string => ''",
        )
        .unwrap();
        let main = "import './orm.kscript' as orm
import './routes.kscript' as routes
orm User(exposed) { id: orm.Id, posts: orm.HasMany<Post> }
orm Post { id: orm.Id, author: User.Id }
fn show(): User => {id: 1, posts: orm.HasMany(items: [])}
routes {
    get('/a', show)
}";
        fs::write(root.join("main.kscript"), main).unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        if c.initialize()["workspaceSymbolProvider"] == true {
            let found = c.open(&uri, main);
            assert_eq!(found.as_array().map(Vec::len), Some(1), "{found}");
            assert_eq!(found[0]["code"], "KS_SKIPPED", "{found}");
            assert_eq!(found[0]["severity"], 2, "{found}");
            assert_eq!(found[0]["range"], span(6, 14, 18), "{found}");
            let sent = main.replace("orm Post {", "orm Post(exposed) {");
            c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":sent}]}}));
            assert_eq!(c.read()["params"]["diagnostics"], json!([]));
        } else {
            assert!(!cfg!(feature = "ide"));
        }
        c.finish();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_misspelt_error_name_is_a_warning_in_the_editor() {
        let mut c = Client::launch_with(&mut cli(), None);
        c.initialize();
        let found = c.open("file:///slip.kscript", "throw NotFuond \"No page\"");
        assert_eq!(found[0]["code"], "KS_ERROR_NAME", "{found}");
        assert_eq!(found[0]["severity"], 2, "{found}");
        assert_eq!(found[0]["range"], span(0, 6, 14), "{found}");
        c.finish();
    }

    // `through:` names a model like any other use, and a wrong `by:` is
    // reported at its word.
    #[test]
    fn relation_options_are_checked_and_navigable() {
        use std::fs;
        let (root, base) = block_workspace("relation-options");
        let uri = format!("{base}/main.kscript");
        fs::write(
            root.join("orm.kscript"),
            "export interface Relation { kind: string, by: string, to?: string, model?: Model, through?: Model }
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, relation?: Relation }
export type Id with [int] { min: 1 }
export struct HasMany<T> { items: list<T>, loaded: bool = false }
export struct ManyToMany<T> { items: list<T>, loaded: bool = false }
export interface Model { table: string }
export fn block(name: string): Model => {table: name}
export fn field(self: Model, name: string, type: FieldType): Model => self",
        )
        .unwrap();
        let main = "import './orm.kscript' as orm
orm User { id: orm.Id, wrote: orm.HasMany<Post>(by: .author) }
orm Post { id: orm.Id, author: User.Id, editor: User.Id, tags: orm.ManyToMany<Tag>(through: PostTag) }
orm Tag { id: orm.Id }
orm PostTag { id: orm.Id, post: Post.Id, tag: Tag.Id }";
        fs::write(root.join("main.kscript"), main).unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        if c.initialize()["workspaceSymbolProvider"] == true {
            assert_eq!(c.open(&uri, main), json!([]));
            let line = main.lines().nth(2).unwrap();
            let at = line.find("PostTag").unwrap() as u32;
            let found = c.request("textDocument/definition", point(&uri, 2, at + 1));
            assert_eq!(found["range"]["start"]["line"], 4, "{found}");
            let wrong = main.replace("by: .author", "by: .tags");
            c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":wrong}]}}));
            let found = c.read()["params"]["diagnostics"].clone();
            assert_eq!(found[0]["code"], "KS_RELATION", "{found}");
            let at = wrong.lines().nth(1).unwrap().find("tags").unwrap() as u32;
            assert_eq!(found[0]["range"], span(1, at, at + 4), "{found}");
        } else {
            assert!(!cfg!(feature = "ide"));
        }
        c.finish();
        fs::remove_dir_all(root).unwrap();
    }

    // Each word of `.books.notes` is a field of its own model, for hover,
    // definition and rename. One from another file shows its type.
    #[test]
    fn a_relation_path_leads_to_each_models_field() {
        use std::fs;
        let (root, base) = block_workspace("relation-path");
        let uri = format!("{base}/main.kscript");
        fs::write(
            root.join("orm.kscript"),
            "export interface Relation { kind: string, by: string, to?: string, model?: Model, through?: Model }
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, relation?: Relation }
export type Id with [int] { min: 1 }
export struct HasMany<T> { items: list<T>, loaded: bool = false }
export struct ManyToMany<T> { items: list<T>, loaded: bool = false }
export interface Model { table: string }
export fn block(name: string): Model => {table: name}
export fn field(self: Model, name: string, type: FieldType): Model => self
export fn load(self: Model, relations: list<Self.Path>): Model => self",
        )
        .unwrap();
        fs::write(
            root.join("tags.kscript"),
            "import './orm.kscript' as orm
export orm Tag { id: orm.Id, marks: orm.HasMany<Mark> }
export orm Mark { id: orm.Id, tag: Tag.Id }",
        )
        .unwrap();
        let main = "import './orm.kscript' as orm
import './tags.kscript' as tags
orm User { id: orm.Id, books: orm.HasMany<Book> }
orm Book { id: orm.Id, owner: User.Id, notes: orm.ManyToMany<tags.Tag> }
let one = User->load([.books.notes.marks])
fn two(): orm.Model => User()->load([.books])";
        fs::write(root.join("main.kscript"), main).unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        if c.initialize()["workspaceSymbolProvider"] == true {
            assert_eq!(c.open(&uri, main), json!([]));
            let lines: Vec<_> = main.lines().collect();
            let at = |line: usize, word: &str| lines[line].find(word).unwrap() as u32;
            for (word, declared) in [("books", 2), ("notes", 3)] {
                let place = point(&uri, 4, at(4, word) + 1);
                let found = c.request("textDocument/definition", place.clone());
                let start = at(declared, word);
                let field = span(declared as u32, start, start + 5);
                assert_eq!(found["range"], field, "{word} {found}");
                assert!(c.request("textDocument/hover", place)["contents"].is_object());
            }
            let marks = c.request("textDocument/hover", point(&uri, 4, at(4, "marks") + 1));
            assert_eq!(marks["range"], span(4, at(4, "marks"), at(4, "marks") + 5));
            let text = marks["contents"]["value"].as_str().unwrap();
            assert!(text.contains("HasMany<Mark>"), "{marks}");
            let uses = c.request("textDocument/references", {
                let mut place = point(&uri, 2, at(2, "books") + 1);
                place["context"] = json!({"includeDeclaration": false});
                place
            });
            assert_eq!(uses.as_array().map(Vec::len), Some(2), "{uses}");
        } else {
            assert!(!cfg!(feature = "ide"));
        }
        c.finish();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn renamed_context_offers_a_fix_and_injectable_names_complete() {
        use std::fs;
        let (root, base) = block_workspace("injectable");
        let uri = format!("{base}/main.kscript");
        let library = "export interface State { path: string }
export interface Context { path: string }
export interface Request { path: string }
export fn block(): State => {path: ''}
export fn get(self: State, path: string): State => self
export fn matches(self: State): bool => true
export fn request(self: State): Request => {path: ''}
export fn param(self: State, name: string): string? => null
export fn reject(self: State, name: string): bool => true
export fn handle(self: State, value: string): bool => true
export fn finish(self: State): bool => false";
        let old = "import './routes.kscript' as routes
fn show(ctx: routes.Context): string => 'x'
routes {
    get('/books/:id', show)
}";
        // The workspace loads clean; the older shape arrives as an edit.
        let good = old.replace("ctx: routes.Context", "id: string");
        fs::write(root.join("main.kscript"), &good).unwrap();
        fs::write(root.join("routes.kscript"), library).unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        if c.initialize()["workspaceSymbolProvider"] == true {
            assert_eq!(c.open(&uri, &good), json!([]));
            c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":old}]}}));
            let diagnostics = c.read()["params"]["diagnostics"].clone();
            assert_eq!(diagnostics[0]["code"], "KS_RENAMED", "{diagnostics}");
            let actions = c.request(
                "textDocument/codeAction",
                json!({"textDocument":{"uri":uri},"range":span(1, 9, 10),"context":{"only":["quickfix"]}}),
            );
            assert_eq!(
                actions[0]["edit"]["changes"][&uri][0]["newText"], "request: http.Request",
                "{actions}"
            );
            let typing = old.replace("ctx: routes.Context", "");
            c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":3},"contentChanges":[{"text":typing}]}}));
            c.read();
            let items = c.request("textDocument/completion", point(&uri, 1, 8));
            let labels: Vec<_> = items["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|i| i["label"].as_str())
                .collect();
            assert!(labels.contains(&"id: "), "{items}");
            assert!(labels.contains(&"request: "), "{items}");
        } else {
            assert!(!cfg!(feature = "ide"));
        }
        c.finish();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_match_fix_adds_any_and_a_rule_match_fix_refuses() {
        for (uri, source, line, added) in [
            (
                "file:///match.kscript",
                "fn f(on: Color?): int => match on {\n    Color.red => 1\n}\nenum Color { red }",
                2,
                "    any => null\n",
            ),
            (
                "file:///rule.kscript",
                "struct R {\n    on: bool\n    rule match (on) {\n        where on == true => []\n    }\n}",
                4,
                "        where on == false => refuse\n",
            ),
        ] {
            let mut client = Client::start();
            client.initialize();
            let found = client.open(uri, source);
            assert_eq!(found[0]["code"], "KS_MATCH", "{found}");
            let at = found[0]["range"]["start"].clone();
            let actions = client.request(
                "textDocument/codeAction",
                json!({"textDocument":{"uri":uri},"range":{"start":at,"end":at},"context":{"only":["quickfix"]}}),
            );
            let edit = &actions[0]["edit"]["changes"][uri][0];
            assert_eq!(edit["newText"], added, "{actions}");
            assert_eq!(edit["range"]["start"], json!({"line":line,"character":0}));
            client.finish();
        }
    }

    #[test]
    fn route_names_complete_offline_in_a_module_the_entry_imports() {
        use std::fs;
        let (root, base) = block_workspace("named-routes");
        let main_uri = format!("{base}/main.kscript");
        let links_uri = format!("{base}/links.kscript");
        let library = "export enum RouteName { unnamed }
export interface State { path: string }
export fn block(): State => {path: ''}
export fn get(self: State, path: string): State => self
export fn modifyName(self: State, name: RouteName): State => self
export fn matches(self: State): bool => true
export fn handle(self: State, value: string): bool => true
export fn finish(self: State): bool => false
export fn index(): map => {}
export fn url(name: RouteName, values?: map): string => ''";
        let links = "import './routes.kscript' as routes
export fn book(id: int): string => routes.url(bookPage, id: id)";
        let main = "import './routes.kscript' as routes
import './links.kscript' as links
fn show(): string => 'book'
routes {
    get('/books/:id', show)->name(bookPage)
}";
        fs::write(root.join("main.kscript"), main).unwrap();
        fs::write(root.join("routes.kscript"), library).unwrap();
        fs::write(root.join("links.kscript"), links).unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        if c.initialize()["workspaceSymbolProvider"] == true {
            assert_eq!(c.open(&main_uri, main), json!([]));
            assert_eq!(c.open(&links_uri, links), json!([]));
            let edited = links.replace("url(bookPage, id: id)", "url(b)");
            c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":links_uri,"version":2},"contentChanges":[{"text":edited}]}}));
            c.read();
            let items = c.request("textDocument/completion", point(&links_uri, 1, 47));
            let labels: Vec<_> = items["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|i| i["label"].as_str())
                .collect();
            assert!(labels.contains(&"bookPage"), "{items}");
            assert!(!labels.contains(&"unnamed"), "{items}");
            let missing = links.replace("bookPage, id: id", "bookPage");
            c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":links_uri,"version":3},"contentChanges":[{"text":missing}]}}));
            let diagnostics = c.read()["params"]["diagnostics"].clone();
            assert_eq!(diagnostics[0]["code"], "KS_ROUTE_PARAM", "{diagnostics}");
        } else {
            assert!(!cfg!(feature = "ide"));
        }
        c.finish();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn deferred_policy_follows_the_factory_and_its_contract() {
        use std::fs;
        let (root, base) = block_workspace("policy");
        let source = format!("{base}/main.kscript");
        let lib = format!("{base}/policy.kscript");
        let policies = format!("{base}/guards.kscript");
        let library = "export interface Policy { name: string }
export fn block(name: string): Policy => {name: name}
export fn requiredAllowed(self: Policy, verified: bool): bool => false";
        let guards = "import './policy.kscript' as policy
export policy SignedIn {
    fn allowed(verified: bool) => verified
}";
        let main = "import './policy.kscript' as policy
import './guards.kscript' as guards
let guard = guards.SignedIn()
echo guard->allowed(true)";
        fs::write(root.join("main.kscript"), main).unwrap();
        fs::write(root.join("policy.kscript"), library).unwrap();
        fs::write(root.join("guards.kscript"), guards).unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        if c.initialize()["workspaceSymbolProvider"] == true {
            assert_eq!(c.open(&source, main), json!([]));
            assert_eq!(c.open(&policies, guards), json!([]));
            for (uri, line, col, target, range) in [
                (&source, 2, 20, &policies, span(1, 14, 22)),
                (&policies, 2, 9, &lib, span(2, 10, 25)),
                (&policies, 2, 37, &policies, span(2, 15, 23)),
                (&source, 3, 14, &lib, span(2, 10, 25)),
            ] {
                let pos = point(uri, line, col);
                assert_eq!(
                    c.request("textDocument/definition", pos.clone()),
                    json!({"uri":target,"range":range}),
                    "{pos}"
                );
            }
            let help = c.request("textDocument/signatureHelp", point(&source, 3, 21));
            assert_eq!(
                help["signatures"][0]["label"], "allowed(verified: bool)",
                "{help}"
            );
            let refs = c.request("textDocument/references", point(&lib, 2, 13));
            assert_eq!(refs.as_array().unwrap().len(), 3, "{refs}");
            let bad = guards.replace("verified: bool", "verified: string");
            c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":policies,"version":2},"contentChanges":[{"text":bad}]}}));
            let diagnostics = c.read()["params"]["diagnostics"].clone();
            assert_eq!(diagnostics[0]["code"], "KS_SIGNATURE", "{diagnostics}");
            assert_eq!(diagnostics[0]["range"]["start"]["line"], 2);
        } else {
            assert!(!cfg!(feature = "ide"));
        }
        c.finish();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn block_contracts_follow_edits_and_nested_scopes() {
        use std::fs;
        let (root, base) = block_workspace("contracts");
        let source = format!("{base}/main.kscript");
        let lib = format!("{base}/config.kscript");
        let library = "export interface Setup { name: string }
export enum Mode { readOnly, edit }
export fn block(name: string, mode: Mode): Setup => {name: name}
export fn optionalOnReady(self: Setup) {}
export fn section(self: Setup, path: string): Setup => self
export fn leaveSection(self: Setup): Setup => self
export fn get(self: Setup, path: string, active: bool = false): Setup => self
export fn modifyUse(self: Setup, mode: Mode): Setup => self
export fn field(self: Setup, name: string, kind: string): Setup => self";
        let main = "import './config.kscript' as config
let value = 'hello'
config Site(readOnly) {
    title: string,
    fn onReady() { echo value }
    section('/') {
        section('/api') {
            get('/home', active: true)->use(edit)
        }
    }
}
echo Site.name";
        fs::write(root.join("main.kscript"), main).unwrap();
        fs::write(root.join("config.kscript"), library).unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        if c.initialize()["workspaceSymbolProvider"] != true {
            assert!(!cfg!(feature = "ide"), "workspace capabilities absent");
            c.finish();
            fs::remove_dir_all(root).unwrap();
            return;
        }
        assert_eq!(c.open(&source, main), json!([]));
        for (line, col, target, range) in [
            (2, 2, &lib, span(2, 10, 15)),
            (3, 6, &lib, span(8, 10, 15)),
            (4, 8, &lib, span(3, 10, 25)),
            (4, 26, &source, span(1, 4, 9)),
            (6, 10, &lib, span(4, 10, 17)),
            (7, 13, &lib, span(6, 10, 13)),
            (7, 42, &lib, span(7, 10, 19)),
            (11, 6, &source, span(2, 7, 11)),
        ] {
            let p = point(&source, line, col);
            assert_eq!(
                c.request("textDocument/definition", p.clone()),
                json!({"uri":target,"range":range}),
                "{p}"
            );
            if target == &lib {
                assert_eq!(c.request("textDocument/prepareRename", p), Value::Null);
            }
        }
        for (line, col, name) in [(3, 11, "onReady"), (7, 11, "use"), (8, 11, "title")] {
            let refs = c.request("textDocument/references", point(&lib, line, col));
            assert_eq!(refs.as_array().unwrap().len(), 2, "{name}: {refs}");
        }
        let help = c.request("textDocument/signatureHelp", point(&source, 7, 34));
        assert_eq!(help["activeParameter"], 1, "{help}");
        assert_eq!(
            help["signatures"][0]["parameters"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        let change = |c: &mut Client, version: u32, text: &str| {
            c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":source,"version":version},"contentChanges":[{"text":text}]}}));
            c.read()["params"]["diagnostics"].clone()
        };
        for (version, bad, line, start, end) in [(2, "OnReady", 4, 7, 14), (3, "Use", 7, 40, 43)] {
            let text = main.replace(if version == 2 { "onReady" } else { "use" }, bad);
            let diagnostics = change(&mut c, version, &text);
            assert_eq!(diagnostics[0]["code"], "KS_CALL", "{diagnostics}");
            assert_eq!(diagnostics[0]["range"], span(line, start, end));
            assert_eq!(
                c.request("textDocument/definition", point(&source, line, start + 1)),
                Value::Null
            );
        }
        for (i, (prefix, expected)) in [
            ("config Site(re", "readOnly"),
            ("config Site(edit) { fn onR", "onReady()"),
            (
                "config Site(edit) { section('/') { section('/') { ge",
                "get()",
            ),
            ("config Site(edit) { section('/') { get('/', ac", "active"),
            ("config Site(edit) { section('/') { get('/')->u", "use()"),
            (
                "config Site(edit) { section('/') { get('/')->use(re",
                "readOnly",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let text = format!("{}\n{prefix}", main.lines().next().unwrap());
            assert!(
                !change(&mut c, 4 + i as u32, &text)
                    .as_array()
                    .unwrap()
                    .is_empty()
            );
            let p = point(&source, 1, prefix.len() as u32);
            let items = c.request("textDocument/completion", p.clone());
            assert_eq!(
                items["items"][0]["textEdit"]["newText"], expected,
                "{prefix}: {items}"
            );
            if prefix.ends_with("re") {
                let help = c.request("textDocument/signatureHelp", p);
                assert_eq!(
                    help["signatures"][0]["parameters"].as_array().map(Vec::len),
                    Some(1),
                    "{prefix}: {help}"
                );
                assert!(
                    help["signatures"][0]["label"]
                        .as_str()
                        .unwrap()
                        .contains("mode: Mode")
                );
            }
        }
        assert_eq!(change(&mut c, 10, main), json!([]));
        c.finish();
        fs::remove_dir_all(root).unwrap();
    }

    // F11: hover on a query verb shows the SQL shape from the library's
    // `<verb>Sql` string constants. No library code runs and no value prints.
    #[test]
    fn query_chain_hover_shows_sql_from_library_templates() {
        use std::fs;
        let (root, base) = block_workspace("query-sql");
        let source = format!("{base}/main.kscript");
        let library = "export interface Query { table: string }
export fn table(name: string): Query => {table: name}
export const tableSql: string = 'FROM {name}'
export fn where(self: Query, match: map): Query => self
export const whereSql: string = 'WHERE {match}'
export fn sortBy(self: Query, column: string, descending: bool = false): Query => self
export const sortBySql: string = 'ORDER BY {column} {descending?DESC}'
export fn take(self: Query, count: int): Query => self
export const takeSql: string = 'LIMIT {count}'
export fn skip(self: Query, count: int): Query => self
export fn rows(self: Query): list => []
export const rowsSql: string = 'SELECT *'
export fn forged(self: Query): Query => self
export const forgedSql: string = 'WHERE x ``` [a](http://example.invalid)'
export fn unknown(self: Query): Query => self
export const unknownSql: string = 'WHERE {secret}'";
        let main = "import './query.kscript' as q
let owner = 'secret-owner-value'
let recent = q.table('books')->where({owner: owner, gone: null})->sortBy('id', descending)->skip(5)->take(10)->rows()
let odd = q.table('books')->forged()->unknown()->rows()
let plain = q.table('books')->rows()
echo recent
echo odd
echo plain";
        fs::write(root.join("main.kscript"), main).unwrap();
        fs::write(root.join("query.kscript"), library).unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        if c.initialize()["workspaceSymbolProvider"] != true {
            assert!(!cfg!(feature = "ide"), "workspace capabilities absent");
            c.finish();
            fs::remove_dir_all(root).unwrap();
            return;
        }
        assert_eq!(c.open(&source, main), json!([]));
        // The position of the first `needle` on `line`, as UTF-16 columns.
        let at = |line: usize, needle: &str| {
            let text = main.lines().nth(line).unwrap();
            point(
                &source,
                line as u32,
                (text.find(needle).unwrap() + 2) as u32,
            )
        };
        let mut sql = |line: usize, needle: &str| -> Vec<String> {
            let hover = c.request("textDocument/hover", at(line, needle));
            let text = hover["contents"]["value"].as_str().unwrap_or("").to_owned();
            text.lines()
                .filter(|l| {
                    ["SELECT ", "WHERE ", "ORDER BY ", "LIMIT ", "OFFSET "]
                        .iter()
                        .any(|k| l.starts_with(k))
                })
                .map(String::from)
                .collect()
        };
        assert_eq!(
            sql(2, "->rows"),
            [
                "SELECT * FROM books",
                "WHERE owner = ? AND gone IS NULL",
                "ORDER BY id DESC",
                "LIMIT ?"
            ]
        );
        // A verb shows the chain up to itself. `skip` has no template.
        assert_eq!(
            sql(2, "->where"),
            ["SELECT * FROM books", "WHERE owner = ? AND gone IS NULL"]
        );
        assert_eq!(sql(2, "->skip"), sql(2, "->sortBy"));
        // A forged template is ignored and an unknown placeholder is `…`.
        assert_eq!(sql(3, "->rows"), ["SELECT * FROM books", "WHERE …"]);
        assert_eq!(sql(4, "->rows"), ["SELECT * FROM books"]);
        let lib = format!("{base}/query.kscript");
        let target = c.request("textDocument/definition", at(2, "->sortBy"));
        assert_eq!(target["uri"], lib.as_str(), "{target}");
        assert_eq!(target["range"]["start"]["line"], 5);
        let all = c.request("textDocument/hover", at(2, "->rows"));
        let text = all["contents"]["value"].as_str().unwrap();
        assert!(!text.contains("secret-owner-value") && !text.contains("```"));
        c.finish();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn workspace_rejects_unselected_links_parent_imports_and_stale_locks() {
        use std::fs;
        let parent = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-lsp-deny-{}", std::process::id()));
        let root = parent.join("app");
        fs::create_dir_all(root.join("lib")).unwrap();
        let main = root.join("main.kscript");
        let library = root.join("lib/math.kscript");
        fs::write(&main, "import './lib/math.kscript' as m\necho m.answer()").unwrap();
        fs::write(&library, "export fn answer(): int => 42").unwrap();
        fs::write(
            parent.join("outside.kscript"),
            "export fn secret(): int => 99",
        )
        .unwrap();
        fs::write(
            root.join("bad.kscript"),
            "import '../outside.kscript' as o\necho o.secret()",
        )
        .unwrap();
        fs::write(
            root.join("lib/unused.kscript"),
            "export fn secretUnused(): int => 4",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            fs::hard_link(parent.join("outside.kscript"), root.join("alias.kscript")).unwrap();
            fs::hard_link(
                parent.join("outside.kscript"),
                root.join("lib/alias.kscript"),
            )
            .unwrap();
            fs::write(
                root.join("alias-import.kscript"),
                "import './lib/alias.kscript' as o\necho o.secret()",
            )
            .unwrap();
            symlink(parent.join("outside.kscript"), root.join("link.kscript")).unwrap();
            symlink(&parent, root.join("linked")).unwrap();
            fs::write(
                root.join("indirect.kscript"),
                "import './linked/outside.kscript' as o\necho o.secret()",
            )
            .unwrap();
            let denied = cli()
                .args(["lsp", "--workspace"])
                .arg(root.join("linked"))
                .args(["--env", "dev"])
                .output()
                .unwrap();
            assert!(!denied.status.success());
        }
        let mut c = Client::start();
        let uri = format!("file://{}", root.display());
        c.send(json!({"id":1,"method":"initialize","params":{"rootUri":uri,"workspaceFolders":[{"uri":uri}],"initializationOptions":{"workspace":uri}}}));
        if c.read()["result"]["capabilities"]["workspaceSymbolProvider"] != true {
            c.finish();
            fs::remove_dir_all(parent).unwrap();
            return;
        }
        let query = json!({"query":""});
        assert_eq!(c.request("workspace/symbol", query.clone()), json!([]));
        c.finish();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        c.initialize();
        let matches = c.request("workspace/symbol", query.clone());
        assert_eq!(matches.as_array().unwrap().len(), 1, "{matches}");
        assert_eq!(matches[0]["name"], "answer");
        let target = &matches[0]["location"]["uri"];
        assert_eq!(
            c.request(
                "textDocument/references",
                point(target.as_str().unwrap(), 0, 11)
            )
            .as_array()
            .unwrap()
            .len(),
            2
        );
        c.finish();
        assert!(
            cli()
                .arg("lock")
                .arg(&main)
                .args(["--env", "dev"])
                .output()
                .unwrap()
                .status
                .success()
        );
        // The application's own files are not pinned, so an edit stays visible.
        fs::write(library, "export fn answer(): int => 1").unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        c.initialize();
        let edited = c.request("workspace/symbol", query);
        assert_eq!(edited.as_array().unwrap().len(), 1, "{edited}");
        c.finish();
        fs::write(root.join("kscript.json"), r#"{"schemaVersion":1}"#).unwrap();
        assert!(
            cli()
                .current_dir(&root)
                .args(["lib", "get", "--omit=dev"])
                .output()
                .unwrap()
                .status
                .success()
        );
        let denied = cli()
            .args(["lsp", "--workspace"])
            .arg(&root)
            .args(["--env", "dev"])
            .output()
            .unwrap();
        let result: Value = serde_json::from_slice(&denied.stdout).unwrap();
        assert_eq!(result["diagnostics"][0]["code"], "KS_LSP_OMITTED");
        fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn workspace_reads_tests_in_folders_and_not_a_program_that_only_a_lock_saw() {
        use std::fs;
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-lsp-folders-{}", std::process::id()));
        let write = |file: &str, source: &str| {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, source).unwrap();
        };
        let library = r#"{"schemaVersion":1,"name":"acme/math","version":"1.0.0","kind":"library","exports":{".":"index.kscript"}}"#;
        write(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"acme/math":{"path":"math"}}}"#,
        );
        write("math/kscript.json", library);
        write("math/index.kscript", "export fn inLibrary(): int => 1");
        write("math/own.test.kscript", "fn testNotTheProjects() { }");
        write("lib/a.kscript", "export fn inTest(): int => 1");
        write("lib/b.kscript", "export fn inProgram(): int => 1");
        write("lib/c.kscript", "export fn inNothing(): int => 1");
        write("main.kscript", "echo 1");
        write(
            "tests/a.test.kscript",
            "import '../lib/a.kscript' as a\nimport 'acme/math' as m\nfn testA() { assert(a.inTest() == m.inLibrary()) }",
        );
        write(
            "scripts/b.kscript",
            "import '../lib/b.kscript' as b\necho b.inProgram()",
        );
        for file in ["main.kscript", "scripts/b.kscript", "--tests"] {
            if file == "--tests" && !cfg!(feature = "testing") {
                continue;
            }
            let lock = cli()
                .args(["lock", file, "--env", "dev"])
                .current_dir(&root)
                .output()
                .unwrap();
            assert!(lock.status.success(), "{lock:?}");
        }
        let names = |folder: &str| {
            let mut c = Client::launch_with(&mut cli(), Some(&root.join(folder)));
            let supported = c.initialize()["workspaceSymbolProvider"] == true;
            let found = c.request("workspace/symbol", json!({"query":""}));
            c.finish();
            let mut names: Vec<String> = found
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| s["name"].as_str().unwrap().to_owned())
                .collect();
            names.sort();
            supported.then_some(names)
        };
        if let Some(found) = names(".") {
            let mut expected: Vec<&str> = vec![];
            if cfg!(feature = "testing") {
                expected = vec!["inLibrary", "inTest", "testA"];
            }
            assert_eq!(found, expected);
            // The project above a folder that was granted stays unread.
            assert_eq!(names("tests").unwrap(), Vec::<String>::new());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn workspace_uses_checked_imports_real_part_locations_and_unsaved_overlays() {
        use std::fs;
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks workspace {}", std::process::id()));
        fs::create_dir_all(root.join("math/src")).unwrap();
        fs::create_dir_all(root.join("shared/src")).unwrap();
        let path = root
            .to_str()
            .unwrap()
            .trim_start_matches(r"\\?\")
            .replace('\\', "/")
            .replace(' ', "%20");
        let base = format!("file:///{}", path.trim_start_matches('/'));
        let source = format!("{base}/main.kscript");
        let lib = format!("{base}/math/src/index.kscript");
        let part = format!("{base}/math/src/types.kscript");
        let shared = format!("{base}/shared/src/index.kscript");
        let main = "import 'acme/math' as m\r\necho '🧭'; echo m.price(2)\r\necho m.limit\r\n";
        let library = "import 'acme/shared' as shared\nexport fn price(n: int): Count => shared.cost(n)\nfn hidden(): int => 7";
        fs::write(
            root.join("kscript.json"),
            r#"{"schemaVersion":1,"dependencies":{"acme/math":{"path":"math"},"acme/shared":{"path":"shared"}}}"#,
        )
        .unwrap();
        fs::write(root.join("math/kscript.json"),r#"{"schemaVersion":1,"name":"acme/math","version":"1.0.0","kind":"library","exports":{".":"src/index.kscript"},"parts":["src/types.kscript"],"dependencies":{"acme/shared":{"shared":true}}}"#).unwrap();
        fs::write(root.join("shared/kscript.json"),r#"{"schemaVersion":1,"name":"acme/shared","version":"1.0.0","kind":"library","exports":{".":"src/index.kscript"}}"#).unwrap();
        fs::write(
            root.join("shared/src/index.kscript"),
            "export fn cost(n: int): int => n",
        )
        .unwrap();
        fs::write(root.join("math/src/index.kscript"), library).unwrap();
        fs::write(
            root.join("math/src/types.kscript"),
            "/* 🧭 */ export type Count with [int] { min: 0 }\nexport const limit: Count = 7",
        )
        .unwrap();
        fs::write(root.join("main.kscript"), main).unwrap();
        fs::write(
            root.join("other.kscript"),
            "import 'acme/math' as m\necho m.price(3) // m.price(2)",
        )
        .unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        if c.initialize()["workspaceSymbolProvider"] != true {
            c.finish();
            fs::remove_dir_all(root).unwrap();
            return;
        }
        let query = json!({"query":"price"});
        let location = json!({"uri":lib,"range":span(1,10,15)});
        assert_eq!(
            c.request("workspace/symbol", query.clone())[0]["location"],
            location
        );
        assert_eq!(c.open(&source, main), json!([]));
        assert_eq!(
            c.request("textDocument/definition", point(&lib, 1, 42)),
            json!({"uri":shared,"range":span(0,10,14)})
        );
        assert_eq!(
            c.request("textDocument/definition", point(&source, 2, 9)),
            json!({"uri":part,"range":span(1,13,18)})
        );
        let p = point(&source, 1, 20);
        assert_eq!(c.request("textDocument/definition", p.clone()), location);
        assert_eq!(
            c.request("textDocument/typeDefinition", p.clone()),
            json!({"uri":part,"range":span(0,21,26)})
        );
        let edit = c.request("textDocument/completion", p.clone());
        assert_eq!(
            edit["items"][0]["textEdit"],
            json!({"newText":"price","range":span(1,18,23)})
        );
        let refs = c.request("textDocument/references", p.clone());
        assert_eq!(refs.as_array().unwrap().len(), 3, "{refs}");
        assert!(
            refs.as_array()
                .unwrap()
                .contains(&json!({"uri":source,"range":span(1,18,23)}))
        );
        let prepared = c.request("textDocument/prepareRename", p.clone());
        assert_eq!(
            prepared,
            json!({"placeholder":"price","range":span(1,18,23)})
        );
        let mut change = p.clone();
        change["newName"] = json!("quote");
        let edits = c.request("textDocument/rename", change.clone());
        let other = format!("{base}/other.kscript");
        assert_eq!(
            edits["changes"],
            json!({
                (source.clone()):[{"range":span(1,18,23),"newText":"quote"}],
                (lib.clone()):[{"range":span(1,10,15),"newText":"quote"}],
                (other):[{"range":span(1,7,12),"newText":"quote"}]
            })
        );
        let mut from_declaration = point(&lib, 1, 12);
        from_declaration["newName"] = json!("quote");
        assert_eq!(c.request("textDocument/rename", from_declaration), edits);
        change["newName"] = json!("hidden");
        c.send(json!({"method":"textDocument/rename","params":change,"id":101}));
        assert_eq!(c.read()["error"]["code"], -32803);
        let contract = point(&lib, 1, 28);
        assert_eq!(
            c.request("textDocument/definition", contract.clone()),
            json!({"uri":part,"range":span(0,21,26)})
        );
        let mut rename_contract = contract.clone();
        rename_contract["newName"] = json!("Amount");
        let types = c.request("textDocument/rename", rename_contract);
        assert_eq!(types["changes"][&part].as_array().unwrap().len(), 2);
        assert_eq!(types["changes"][&lib].as_array().unwrap().len(), 1);
        let errors = c.open(
            &part,
            "export type Count with [int] { min: 0 }\nexport const limit: Count = -1",
        );
        assert_eq!(errors[0]["code"], "KS_REFINEMENT", "{errors}");
        assert_eq!(errors[0]["range"], span(1, 28, 30));
        c.send(json!({"method":"textDocument/didClose","params":{"textDocument":{"uri":part}}}));
        c.read();
        assert_eq!(c.open(&lib, library), json!([]));
        let edited = library.replace("price(", "priced(");
        c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":lib,"version":2},"contentChanges":[{"text":edited}]}}));
        assert_eq!(
            c.read()["params"],
            json!({"uri":lib,"version":2,"diagnostics":[]})
        );
        assert_eq!(c.request("textDocument/definition", p.clone()), Value::Null);
        assert_eq!(
            c.request("textDocument/completion", p.clone())["items"][0]["label"],
            "priced"
        );
        assert_eq!(c.request("workspace/symbol", query)[0]["name"], "priced");
        c.send(json!({"method":"textDocument/didClose","params":{"textDocument":{"uri":lib}}}));
        c.read();
        assert_eq!(c.request("textDocument/definition", p), location);
        c.finish();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn app_listed_paths_navigate_to_their_files() {
        use std::fs;
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-app-lsp-{}", std::process::id()));
        fs::create_dir_all(root.join("routes")).unwrap();
        let path = root
            .to_str()
            .unwrap()
            .trim_start_matches(r"\\?\")
            .replace('\\', "/")
            .replace(' ', "%20");
        let base = format!("file:///{}", path.trim_start_matches('/'));
        let entry = format!("{base}/app.kscript");
        let target = format!("{base}/routes/web.kscript");
        fs::write(
            root.join("app.kscript"),
            "bootstrap {\n    policies(\"routes/web.kscript\")\n}\n",
        )
        .unwrap();
        fs::write(
            root.join("routes/web.kscript"),
            "export fn home(): int => 1\n",
        )
        .unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        if c.initialize()["workspaceSymbolProvider"] != true {
            c.finish();
            fs::remove_dir_all(root).unwrap();
            return;
        }
        // On the path string inside `policies("…")`.
        assert_eq!(
            c.request("textDocument/definition", point(&entry, 1, 18))["uri"],
            target
        );
        assert_eq!(
            c.request("textDocument/documentLink", point(&entry, 0, 0))[0]["target"],
            target
        );
        c.finish();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_bootstrap_project_renames_across_its_listed_files() {
        use std::fs;
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-app-rename-{}", std::process::id()));
        fs::create_dir_all(root.join("routes")).unwrap();
        let path = root
            .to_str()
            .unwrap()
            .trim_start_matches(r"\\?\")
            .replace('\\', "/")
            .replace(' ', "%20");
        let base = format!("file:///{}", path.trim_start_matches('/'));
        let entry = format!("{base}/main.kscript");
        let listed = format!("{base}/routes/web.kscript");
        let main = "bootstrap {\n    policies(\"routes/web.kscript\")\n}\n";
        let file = "fn one(): int => 1\nexport fn home(): int => one()\n";
        fs::write(root.join("main.kscript"), main).unwrap();
        fs::write(root.join("routes/web.kscript"), file).unwrap();
        fs::write(root.join("routes/other.kscript"), file).unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        if c.initialize()["workspaceSymbolProvider"] != true {
            c.finish();
            fs::remove_dir_all(root).unwrap();
            return;
        }
        assert_eq!(c.open(&listed, file), json!([]));
        let mut rename = point(&listed, 0, 3);
        rename["newName"] = json!("first");
        let changes = c.request("textDocument/rename", rename.clone());
        assert_eq!(changes["changes"][&listed].as_array().unwrap().len(), 2);
        // A file that only unsaved text lists is not read.
        c.open(&entry, main);
        let edited = main.replace("routes/web", "routes/other");
        c.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":entry,"version":2},"contentChanges":[{"text":edited}]}}));
        c.read();
        c.send(json!({"id":2,"method":"textDocument/rename","params":rename}));
        assert_eq!(c.answer()["error"]["code"], -32803);
        c.finish();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn workspace_edits_follow_checked_aliases_and_refuse_stale_or_partial_changes() {
        use std::fs;
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-project-{}", std::process::id()));
        fs::create_dir_all(root.join("parts")).unwrap();
        let path = root
            .to_str()
            .unwrap()
            .trim_start_matches(r"\\?\")
            .replace('\\', "/")
            .replace(' ', "%20");
        let base = format!("file:///{}", path.trim_start_matches('/'));
        let entry = format!("{base}/main.kscript");
        let target = format!("{base}/parts/item.kscript");
        let second = format!("{base}/second.kscript");
        let main = "import './parts/item.kscript' as m\necho m.price()";
        let other = "import './parts/item.kscript' as other\necho \"🧭{other.price()}\" // other.price()\necho 'other.price()'";
        let lib = "export fn price(): int => 25\nfn collision(): int => 0";
        fs::write(root.join("main.kscript"), main).unwrap();
        fs::write(root.join("second.kscript"), other).unwrap();
        fs::write(root.join("parts/item.kscript"), lib).unwrap();
        fs::write(
            root.join("parts/unused.kscript"),
            "export fn price(): int => 7",
        )
        .unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        if c.initialize()["workspaceSymbolProvider"] != true {
            c.finish();
            fs::remove_dir_all(root).unwrap();
            return;
        }
        let files = c.request("kscript/workspaceFiles", json!({}));
        assert_eq!(files.as_object().unwrap().len(), 3, "{files}");
        assert_eq!(files[&target].as_str().unwrap().len(), 64);
        assert_eq!(
            c.request("textDocument/definition", point(&entry, 0, 10))["uri"],
            target
        );
        assert_eq!(
            c.request("textDocument/documentLink", point(&entry, 0, 0))[0]["target"],
            target
        );
        assert_eq!(
            c.request("textDocument/definition", point(&second, 1, 17))["uri"],
            target
        );
        let mut call = point(&entry, 1, 9);
        call["context"] = json!({"includeDeclaration":false});
        let refs = c.request("textDocument/references", call.clone());
        assert_eq!(refs.as_array().unwrap().len(), 2, "{refs}");
        call["newName"] = json!("total");
        let edits = c.request("textDocument/rename", call.clone());
        assert_eq!(
            edits["changes"][&second],
            json!([{"range":span(1,15,20),"newText":"total"}])
        );
        let rename = c.request(
            "workspace/willRenameFiles",
            json!({"files":[{"oldUri":target,"newUri":format!("{base}/parts/new.kscript")}]}),
        );
        assert_eq!(rename["changes"].as_object().unwrap().len(), 2);
        assert_eq!(
            rename["changes"][&second][0]["newText"],
            "./parts/new.kscript"
        );
        // An open file joins the index, and so does what it imports from now on.
        let other_file = format!("{base}/parts/unused.kscript");
        assert_eq!(
            c.open(&other_file, "export fn price(): int => 7"),
            json!([])
        );
        assert_eq!(
            c.request("workspace/symbol", json!({"query":"price"}))
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(c.open(&entry, &main.replace("item", "unused")), json!([]));
        assert_eq!(
            c.request("textDocument/definition", call.clone())["uri"],
            other_file
        );
        assert_eq!(
            c.request("textDocument/documentLink", call.clone())[0]["target"],
            other_file
        );
        let mut from = point(&target, 0, 11);
        from["newName"] = json!("total");
        let denied = |c: &mut Client| {
            c.send(json!({"id":2,"method":"textDocument/rename","params":from}));
            let response = c.read();
            assert_eq!(response["error"]["code"], -32803);
            assert!(response.get("result").is_none());
        };
        let edits = c.request("textDocument/rename", from.clone());
        assert!(edits["changes"].get(&entry).is_none());
        assert!(edits["changes"][&second].is_array());
        c.send(json!({"method":"textDocument/didClose","params":{"textDocument":{"uri":entry}}}));
        c.read();
        assert_eq!(c.open(&entry, &format!("// unsaved\n{main}")), json!([]));
        let applied = c.request("textDocument/rename", from.clone());
        assert_eq!(applied["changes"][&entry][0]["range"], span(2, 7, 12));
        assert_eq!(fs::read_to_string(root.join("main.kscript")).unwrap(), main);
        #[cfg(unix)]
        {
            // A second name appears after indexing. The bytes and hashes still
            // match, but both edits must be refused in their entirety.
            let alias = root.join("parts/late-alias.kscript");
            fs::hard_link(root.join("second.kscript"), &alias).unwrap();
            denied(&mut c);
            c.send(
                json!({"id":3,"method":"workspace/willRenameFiles","params":{
                    "files":[{"oldUri":target,"newUri":format!("{base}/parts/new.kscript")}]
                }}),
            );
            let response = c.read();
            assert!(response.get("result").is_none());
            assert_eq!(response["error"]["code"], -32602);
            fs::remove_file(alias).unwrap();
            assert_eq!(c.request("textDocument/rename", from.clone()), applied);
        }
        for control in ["kscript.dev.lock", "kscript.libs.lock", "kscript.json"] {
            let path = root.join(control);
            fs::write(&path, "{}").unwrap();
            denied(&mut c);
            fs::remove_file(path).unwrap();
        }
        fs::write(root.join("second.kscript"), other.replace("🧭", "🌀")).unwrap();
        denied(&mut c);
        #[cfg(unix)]
        {
            fs::remove_file(root.join("second.kscript")).unwrap();
            std::os::unix::fs::symlink(root.join("main.kscript"), root.join("second.kscript"))
                .unwrap();
            denied(&mut c);
        }
        c.finish();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn long_lines_split_utf8_at_checkpoint_boundaries_without_rounding_positions() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:long";
        let source = format!("let x = 1\recho '{}🦀'; echo x", "a".repeat(239));
        assert_eq!(c.open(uri, &source), json!([]));
        let at = source.split_once('\r').unwrap().1.encode_utf16().count() as u32 - 1;
        let p = point(uri, 1, at);
        assert_eq!(
            c.request("textDocument/hover", p.clone())["range"],
            span(1, at, at + 1)
        );
        let tokens = c.request("textDocument/semanticTokens/full", p);
        let mut line = 0;
        let mut col = 0;
        for item in tokens["data"].as_array().unwrap().chunks_exact(5) {
            let delta = item[0].as_u64().unwrap();
            line += delta;
            if delta != 0 {
                col = 0;
            }
            col += item[1].as_u64().unwrap();
        }
        assert_eq!((line, col), (1, u64::from(at)));
        c.finish();
    }

    // The column of `needle` on a line of `source`, in characters.
    fn column(source: &str, line: usize, needle: &str, shift: usize) -> u32 {
        (source.lines().nth(line).unwrap().find(needle).unwrap() + shift) as u32
    }

    fn labels(answer: &Value) -> Vec<String> {
        answer["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["label"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn view_slots_hover_navigate_and_complete_from_the_declaration() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let main = "file:///folder/app.kscript";
        let source = "import './view.kscript' as view\ninterface Book { id: int, title: string }\nview BookPage(book: Book, note: string) {\n    ```html\n    <h1 class=\"b-{book.id}\">{book.title}</h1><p>{note}</p>\n    ```\n}\n";
        c.open(main, source);
        let hover = |c: &mut Client, col| {
            c.request("textDocument/hover", point(main, 4, col))["contents"]["value"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        };
        // The root is the parameter, a field is the interface's field.
        assert!(hover(&mut c, column(source, 4, "book.title", 1)).contains("book: Book"));
        assert!(hover(&mut c, column(source, 4, "title}", 1)).contains("title: string"));
        assert!(hover(&mut c, column(source, 4, "note}", 1)).contains("note: string"));
        // Definition reaches the parameter, and references include the markup.
        let at = column(source, 2, "book:", 0);
        assert_eq!(
            c.request(
                "textDocument/definition",
                point(main, 4, column(source, 4, "book.title", 1))
            )["range"],
            span(2, at, at + 4)
        );
        let refs = c.request("textDocument/references", point(main, 2, at + 1));
        assert_eq!(refs.as_array().unwrap().len(), 3, "{refs}");
        // A slot and its parameters are not top-level symbols.
        let outline = c.request("textDocument/documentSymbol", point(main, 0, 0));
        assert!(!outline.to_string().contains("\"note\""), "{outline}");
        // Completion names the parameters, then the fields of a slot's type.
        let edited = source
            .replace("{book.id}", "{b}")
            .replace("{book.title}", "{book.}");
        let main = "file:///folder/edited.kscript";
        c.open(main, &edited);
        let slots = c.request(
            "textDocument/completion",
            point(main, 4, column(&edited, 4, "{b}", 2)),
        );
        assert_eq!(labels(&slots), ["book"], "{slots}");
        let fields = c.request(
            "textDocument/completion",
            point(main, 4, column(&edited, 4, "{book.}", 6)),
        );
        assert_eq!(labels(&fields), ["id", "title"], "{fields}");
        // Outside a reference nothing is offered by the fence.
        let none = c.request(
            "textDocument/completion",
            point(main, 4, column(&edited, 4, "<p>", 3)),
        );
        assert!(
            labels(&none).iter().all(|l| l != "book" && l != "note"),
            "{none}"
        );
        c.finish();
    }

    #[test]
    fn view_directives_and_expressions_reach_parameters_and_locals() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let main = "file:///folder/app.kscript";
        let source = "import './view.kscript' as view\nview List(items: list, done: bool = false, note: string?) {\n    ```html\n    <k:if done>{note ?? \"none\"}</k:if><k:for item in items><p title={note}>{item}</p></k:for>\n    ```\n}\n";
        c.open(main, source);
        let at = column(source, 1, "note:", 0);
        let refs = c.request("textDocument/references", point(main, 1, at + 1));
        assert_eq!(refs.as_array().unwrap().len(), 3, "{refs}");
        let done = column(source, 1, "done:", 0);
        let definition = c.request(
            "textDocument/definition",
            point(main, 3, column(source, 3, "done>", 1)),
        );
        assert_eq!(definition["range"], span(1, done, done + 4));
        // A loop variable is declared by its directive.
        let item = column(source, 3, "item in", 0);
        let definition = c.request(
            "textDocument/definition",
            point(main, 3, column(source, 3, "{item}", 2)),
        );
        assert_eq!(definition["range"], span(3, item, item + 4));
        c.finish();
    }

    /// A view in a file with Windows line ends: what is offered inside the
    /// block stands at the column of the file.
    #[test]
    fn a_view_with_crlf_line_ends_completes_at_the_column_of_the_file() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let main = "file:///folder/app.kscript";
        let source = "import './view.kscript' as view\r\nview List(items: list) {\r\n    ```html\r\n    <p>{}</p>\r\n    <di\r\n    ```\r\n}\r\n";
        c.open(main, source);
        let at = column(source, 3, "{}", 1);
        let slot = c.request("textDocument/completion", point(main, 3, at));
        assert_eq!(labels(&slot), ["items"], "{slot}");
        let at = column(source, 4, "<di", 3);
        let tags = c.request("textDocument/completion", point(main, 4, at));
        assert!(labels(&tags).iter().any(|l| l == "div"), "{tags}");
        assert_eq!(
            tags["items"][0]["textEdit"]["range"],
            span(4, at - 2, at),
            "{tags}"
        );
        c.finish();
    }

    #[test]
    fn view_locals_before_the_fence_resolve_and_complete() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let main = "file:///folder/app.kscript";
        let source = "import './view.kscript' as view\ninterface Book { id: int, title: string }\nview Card(book: Book, note: string?) {\n    let name = book.title\n    let long = name\n    ```html\n    <p>{name}{long}</p>\n    ```\n}\nfn row(book: Book): view.Html {\n    let name = book.title\n    return ```html\n    <p>{name}</p>\n    ```\n}\n";
        c.open(main, source);
        let mut references = |line, needle: &str, shift| {
            let at = point(main, line, column(source, line as usize, needle, shift));
            let refs = c.request("textDocument/references", at);
            let lines = refs.as_array().unwrap().iter();
            let mut lines: Vec<_> = lines
                .map(|r| r["range"]["start"]["line"].as_u64().unwrap())
                .collect();
            lines.sort_unstable();
            lines
        };
        // A local from its slot, a parameter from its use in a local.
        assert_eq!(references(6, "{name}", 1), [3, 4, 6]);
        assert_eq!(references(3, "book.title", 1), [2, 3]);
        assert_eq!(references(12, "{name}", 1), [10, 12]);
        let mut complete = |name: &str, edited: &str, line, needle: &str| {
            let main = format!("file:///folder/{name}.kscript");
            c.open(&main, edited);
            let at = column(edited, line as usize, needle, needle.len());
            labels(&c.request("textDocument/completion", point(&main, line, at)))
        };
        let slot = source.replace("{name}{long}", "{na");
        assert_eq!(complete("slot", &slot, 6, "{na"), ["name"]);
        let field = source.replacen("= book.title", "= book.", 1);
        let fields = complete("field", &field, 3, "= book.");
        assert!(fields.contains(&"title".to_owned()), "{fields:?}");
        c.finish();
    }

    // A nested function that is one html fence is a view too, so its slots are
    // uses of the names around it.
    #[test]
    fn slots_of_nested_views_share_the_symbol_model() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let fence = "```html\n<p title=\"{title}\">{n}</p>\n```\n";
        for (i, (nested, call)) in [
            (format!("fn card(n: int) => {fence}"), "card(1)"),
            (format!("let card = fn(n: int) => {fence}"), "card(1)"),
            (
                format!("let cards = [1]->map(fn(n: int) => {fence})\n"),
                "cards[0]",
            ),
        ]
        .iter()
        .enumerate()
        {
            let uri = format!("file:///folder/nested{i}.kscript");
            let source = format!(
                "import './view.kscript' as view\nfn page(title: string): view.Html {{\n{nested}return {call}\n}}\n"
            );
            c.open(&uri, &source);
            let mut references = |line: u32, needle: &str| {
                let at = point(&uri, line, column(&source, line as usize, needle, 0));
                let refs = c.request("textDocument/references", at);
                let lines = refs.as_array().unwrap().iter();
                let mut lines: Vec<_> = lines
                    .map(|r| r["range"]["start"]["line"].as_u64().unwrap())
                    .collect();
                lines.sort_unstable();
                lines
            };
            assert_eq!(references(1, "title"), [1, 3], "{nested}");
            assert_eq!(references(2, "n: int"), [2, 3], "{nested}");
            // Completion in a slot offers the names around the function.
            let partial = source.replace("{n}", "{ti");
            let uri = format!("file:///folder/partial{i}.kscript");
            c.open(&uri, &partial);
            let at = column(&partial, 3, "{ti", 3);
            let found = labels(&c.request("textDocument/completion", point(&uri, 3, at)));
            assert_eq!(found, ["title"], "{nested}");
        }
        c.finish();
    }

    #[test]
    fn view_k_tags_pair_complete_and_highlight_as_code() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let main = "file:///folder/app.kscript";
        let source = "import './view.kscript' as view\nview List(items: list, done: bool = false) {\n    ```html\n    <k:for item in items>\n    <k:if done>{item}</k:if>\n    </k:for><k:raw>{done}</k:raw><p>caf\u{e9}</p><k:raw>\n    ```\n}\n";
        c.open(main, source);
        let pair = c.request(
            "textDocument/documentHighlight",
            point(main, 3, column(source, 3, "k:for", 1)),
        );
        assert_eq!(pair.as_array().unwrap().len(), 2, "{pair}");
        assert_eq!(pair[0]["range"]["start"]["line"], 3, "{pair}");
        assert_eq!(pair[1]["range"]["start"]["line"], 5, "{pair}");
        let folds = c.request(
            "textDocument/foldingRange",
            json!({"textDocument":{"uri":main}}),
        );
        assert!(
            folds
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["startLine"] == 3 && f["endLine"] == 5),
            "{folds}"
        );
        // Code in a header or brace gets tokens; HTML and `k:raw` get none.
        let tokens = c.request(
            "textDocument/semanticTokens/full",
            json!({"textDocument":{"uri":main}}),
        );
        let data = tokens["data"].as_array().unwrap();
        let mut line = 0;
        let lines: Vec<u64> = data
            .chunks(5)
            .map(|t| {
                line += t[0].as_u64().unwrap();
                line
            })
            .collect();
        assert!(lines.contains(&3) && lines.contains(&4), "{tokens}");
        assert!(!lines.contains(&6), "{tokens}");
        assert!(lines.iter().filter(|&&l| l == 5).count() == 0, "{tokens}");
        let mut version = 1;
        let mut labels_at = |c: &mut Client, edit: &str| {
            let edited = source.replace("<k:if done>{item}</k:if>", edit);
            version += 1;
            c.send(json!({"method":"textDocument/didChange","params":{
                "textDocument":{"uri":main,"version":version},
                "contentChanges":[{"text":&edited}]
            }}));
            c.read();
            let found = c.request(
                "textDocument/completion",
                point(main, 4, column(&edited, 4, edit, edit.len())),
            );
            labels(&found)
        };
        // A header, a brace with an expression, a tag name and a closing tag.
        assert!(labels_at(&mut c, "<k:if do").contains(&"done".to_owned()));
        assert!(labels_at(&mut c, "{it").contains(&"item".to_owned()));
        assert!(labels_at(&mut c, "<k:ma").contains(&"match".to_owned()));
        assert_eq!(labels_at(&mut c, "</"), ["k:for>"]);
        assert!(labels_at(&mut c, "<k:pa").contains(&"page".to_owned()));
        assert_eq!(labels_at(&mut c, "<k:page done></"), ["k:page>"]);
        // A page pairs with its end, and its header is code.
        let page = "file:///folder/page.kscript";
        let source = "import './view.kscript' as view\nview Site(p: view.Page) {\n    ```html\n    <k:page p>\n    <main></main>\n    </k:page>\n    ```\n}\n";
        c.open(page, source);
        let pair = c.request(
            "textDocument/documentHighlight",
            point(page, 3, column(source, 3, "k:page", 1)),
        );
        assert_eq!(pair[1]["range"]["start"]["line"], 5, "{pair}");
        let at = column(source, 1, "p:", 0);
        let definition = c.request(
            "textDocument/definition",
            point(page, 3, column(source, 3, "p>", 0)),
        );
        assert_eq!(definition["range"], span(1, at, at + 1));
        c.finish();
    }

    #[test]
    fn component_fields_and_actions_hover_and_complete_in_the_fence() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let main = "file:///folder/app.kscript";
        let source = "import './component.kscript' as component\ncomponent Counter {\n    count: int = 0\n    action add(by: int) => {count: count + by}\n    fn reset() => {count: 0}\n    ```html\n    <p>{count}</p><button on={add}>+</button>\n    ```\n}\n";
        c.open(main, source);
        let hover = |c: &mut Client, col| {
            c.request("textDocument/hover", point(main, 6, col))["contents"]["value"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        };
        assert!(hover(&mut c, column(source, 6, "count}", 1)).contains("count: int"));
        let action = hover(&mut c, column(source, 6, "add}", 1));
        assert!(
            action.contains("add") && action.contains("by: int"),
            "{action}"
        );
        let at = column(source, 3, "add", 0);
        assert_eq!(
            c.request(
                "textDocument/definition",
                point(main, 6, column(source, 6, "add}", 1))
            )["range"],
            span(3, at, at + 3)
        );
        let edited = source
            .replace("on={add}", "on={}")
            .replace("<p>{count}</p>", "<p>{}</p>");
        let main = "file:///folder/edited.kscript";
        c.open(main, &edited);
        let actions = c.request(
            "textDocument/completion",
            point(main, 6, column(&edited, 6, "on={}", 4)),
        );
        // `reset` is a helper, which no page can call.
        assert_eq!(labels(&actions), ["add"], "{actions}");
        let form = edited.replace("<button on={}>+</button>", "<form on:submit={}></form>");
        let submit = "file:///folder/submit.kscript";
        c.open(submit, &form);
        let actions = c.request(
            "textDocument/completion",
            point(submit, 6, column(&form, 6, "on:submit={}", 11)),
        );
        assert_eq!(labels(&actions), ["add"], "{actions}");
        let slots = c.request(
            "textDocument/completion",
            point(main, 6, column(&edited, 6, "{}</p>", 1)),
        );
        assert_eq!(labels(&slots), ["count"], "{slots}");
        c.finish();
    }

    #[test]
    fn bound_inputs_and_computed_values_resolve_in_the_fence() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let main = "file:///folder/bind.kscript";
        let source = "import './component.kscript' as component\ncomponent Counter {\n    count: int = 0\n    computed caption(): string => \"n {count}\"\n    action add(by: int) => {count: count + by}\n    ```html\n    <form on:submit={add}><input bind={by}></form><button on:click={add}>{caption()}</button>\n    ```\n}\n";
        c.open(main, source);
        for (used, nth, declared) in [
            ("by}", 1, "by: int"),
            ("add}", 1, "add(by"),
            ("caption()}", 0, "caption()"),
        ] {
            let (line, column) = find(source, used, nth, 1);
            let found = c.request("textDocument/definition", point(main, line, column));
            let (line, column) = find(source, declared, 0, 0);
            assert_eq!(
                found["range"]["start"],
                json!({"line":line,"character":column}),
                "{used}"
            );
        }
        let edited = source
            .replace("bind={by}", "bind={}")
            .replace("on:click={add}", "on:click={}");
        let main = "file:///folder/bind-edited.kscript";
        c.open(main, &edited);
        for (needle, skip, expected) in [("bind={}", 6, "by"), ("on:click={}", 10, "add")] {
            let (line, column) = find(&edited, needle, 0, skip);
            let answer = c.request("textDocument/completion", point(main, line, column));
            assert_eq!(labels(&answer), [expected], "{answer}");
        }
        c.finish();
    }

    #[test]
    fn a_look_navigates_completes_and_renames_across_files() {
        let ui = "export struct Element { label: string, press?: function }\nexport fn button(label: string, press: fn(): any): Element => Element(label: label, press: press)\nexport fn look(value: Element): Element => value\n";
        let cards = "import './component.kscript' as component\nimport './ui.kscript' as ui\nexport component Card {\n    title: string\n    computed line(): string => \"{title}!\"\n    action clear() => {title: \"\"}\n    look ui => ui.button(line() + title, clear)\n}\nfn own(c: Card): ui.Element => Card.ui(c)\n";
        let main = "import './cards.kscript' as cards\nlet s: cards.Card = {title: \"Tea\"}\necho cards.Card.ui(s).label\n";
        let parts = [
            ("component.kscript", COMPONENT),
            ("ui.kscript", ui),
            ("cards.kscript", cards),
        ];
        let Some(mut p) = Project::open("component-look", main, &parts) else {
            return;
        };
        let found = p.ask("textDocument/definition", "Card.ui", 0, 5);
        assert_eq!(found["uri"], p.uri("cards.kscript"), "{found}");
        let (line, column) = find(cards, "ui => ui", 0, 0);
        assert_eq!(
            found["range"]["start"],
            json!({"line":line,"character":column})
        );
        let members = p.ask("textDocument/completion", "Card.ui", 0, 5);
        assert!(labels(&members).iter().any(|l| l == "ui"), "{members}");
        p.finish();
        let parts = [("component.kscript", COMPONENT), ("ui.kscript", ui)];
        let Some(mut p) = Project::open("component-look-body", cards, &parts) else {
            return;
        };
        for (used, skip, declared) in [
            ("line() +", 0, "line(): string"),
            ("+ title,", 2, "title: string"),
            ("clear)", 0, "clear() =>"),
            ("Card.ui(c)", 5, "ui => ui"),
        ] {
            let found = p.ask("textDocument/definition", used, 0, skip);
            let (line, column) = find(cards, declared, 0, 0);
            let start = json!({"line":line,"character":column});
            assert_eq!(found["range"]["start"], start, "{used}");
        }
        assert_eq!(
            p.renamed("line() +", 0, 0, "label"),
            Some(cards.replace("line()", "label()"))
        );
        p.finish();
    }

    #[test]
    fn a_look_reads_its_own_methods_before_a_function_of_the_file() {
        let ui = "export fn text(value: string): string => value\nexport fn look(value: string): string => value\n";
        let main = "import './component.kscript' as component\nimport './ui.kscript' as ui\ncomponent Card {\n    title: string\n    computed line(): string => \"{title}!\"\n    action clear() => {title: \"\"}\n    look ui => ui.text(line() + clear().title)\n}\nfn clear(n: int): int => n\nlet s: Card = {title: \"Tea\"}\necho Card.ui(s)\necho clear(3)\n";
        let parts = [("component.kscript", COMPONENT), ("ui.kscript", ui)];
        let Some(mut p) = Project::open("component-look-methods", main, &parts) else {
            return;
        };
        for (used, declared) in [
            ("clear().title", "clear() =>"),
            ("clear(3)", "clear(n: int)"),
        ] {
            let found = p.ask("textDocument/definition", used, 0, 0);
            let (line, column) = find(main, declared, 0, 0);
            let start = json!({"line":line,"character":column});
            assert_eq!(found["range"]["start"], start, "{used}");
        }
        // The next state has the component's fields, so a rename finds them.
        let found = p.ask("textDocument/definition", "clear().title", 0, 8);
        let (line, column) = find(main, "title: string", 0, 0);
        assert_eq!(
            found["range"]["start"],
            json!({"line":line,"character":column})
        );
        assert_eq!(
            p.renamed("line() +", 0, 0, "label"),
            Some(main.replace("line()", "label()"))
        );
        // A look has the name of its import, which is not renamed here.
        for (needle, skip) in [("ui => ui", 0), ("Card.ui(s)", 5)] {
            let answer = p.ask("textDocument/prepareRename", needle, 0, skip);
            assert_eq!(answer, Value::Null, "{needle}");
        }
        p.finish();
    }

    const ROUTES: &str = include_str!("fixtures/route_literals.kscript");

    // The position `skip` bytes into the `nth` match of `needle`.
    fn find(source: &str, needle: &str, nth: usize, skip: usize) -> (u32, u32) {
        let at = source.match_indices(needle).nth(nth).unwrap().0 + skip;
        let line = source[..at].matches('\n').count();
        let start = source[..at].rfind('\n').map_or(0, |i| i + 1);
        let col = source[start..at].encode_utf16().count();
        (line as u32, col as u32)
    }

    fn word(source: &str, needle: &str, nth: usize, len: u32) -> Value {
        let (line, col) = find(source, needle, nth, 0);
        span(line, col, col + len)
    }

    /// A checked project on disk, with `main.kscript` open. Rename across
    /// imports needs one.
    struct Project {
        client: Client,
        root: std::path::PathBuf,
        base: String,
        source: String,
    }

    impl Project {
        fn open(name: &str, source: &str, others: &[(&str, &str)]) -> Option<Self> {
            let (root, base) = block_workspace(name);
            for (file, text) in [("main.kscript", source), ("routes.kscript", ROUTES)]
                .iter()
                .chain(others)
            {
                let path = root.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
            // A project with packages is indexed from its two locks.
            if root.join("kscript.json").is_file() {
                for env in [&[][..], &["--env", "dev"]] {
                    let output = cli()
                        .current_dir(&root)
                        .args(["lock", "main.kscript"])
                        .args(env)
                        .output()
                        .unwrap();
                    assert!(output.status.success(), "{output:?}");
                }
            }
            let mut client = Client::launch_with(&mut cli(), Some(&root));
            if client.initialize()["workspaceSymbolProvider"] != true {
                assert!(!cfg!(feature = "ide"), "workspace capabilities absent");
                client.finish();
                let _ = std::fs::remove_dir_all(root);
                return None;
            }
            let mut project = Self {
                client,
                root,
                base,
                source: source.to_owned(),
            };
            let uri = project.uri("main.kscript");
            assert_eq!(project.client.open(&uri, source), json!([]));
            Some(project)
        }

        fn uri(&self, file: &str) -> String {
            format!("{}/{file}", self.base)
        }

        fn ask(&mut self, method: &str, needle: &str, nth: usize, skip: usize) -> Value {
            let (line, col) = find(&self.source, needle, nth, skip);
            let p = point(&self.uri("main.kscript"), line, col);
            self.client.request(method, p)
        }

        /// `main.kscript` after a rename at the position.
        fn renamed(&mut self, needle: &str, nth: usize, skip: usize, name: &str) -> Option<String> {
            let uri = self.uri("main.kscript");
            let (line, col) = find(&self.source, needle, nth, skip);
            let mut params = point(&uri, line, col);
            params["newName"] = json!(name);
            self.client
                .send(json!({"id":12,"method":"textDocument/rename","params":params}));
            let reply = self.client.read();
            let mut edits = reply["result"]["changes"][&uri].as_array()?.clone();
            edits.sort_by_key(|e| {
                let p = &e["range"]["start"];
                (p["line"].as_u64(), p["character"].as_u64())
            });
            let mut lines: Vec<Vec<u16>> = self
                .source
                .split('\n')
                .map(|l| l.encode_utf16().collect())
                .collect();
            for e in edits.iter().rev() {
                let n = |end: &str, key: &str| e["range"][end][key].as_u64().unwrap() as usize;
                lines[n("start", "line")].splice(
                    n("start", "character")..n("end", "character"),
                    e["newText"].as_str().unwrap().encode_utf16(),
                );
            }
            let lines: Vec<_> = lines
                .iter()
                .map(|l| String::from_utf16(l).unwrap())
                .collect();
            Some(lines.join("\n"))
        }

        fn finish(self) {
            self.client.finish();
            std::fs::remove_dir_all(self.root).unwrap();
        }
    }

    const COMPONENT: &str = "export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }\nexport interface Comp { members: int }\nexport fn block(name: string): Comp => {members: 0}\nexport fn field(self: Comp, name: string, type: FieldType): Comp => self\nexport fn member(self: Comp, name: string): Comp => self\n";
    const HTML: &str = "export sealed type Html with [string] {}\nexport fn escapeValue(value: any): string => \"{value}\"\nexport fn escapeUrl(value: any, attribute: string, next: string): string => \"{value}\"\nexport fn escapePath(value: any): string => \"{value}\"\nexport fn control(action: string): string => action\n";
    const CARD: &str = "import './component.kscript' as component\nimport './view.kscript' as view\ntype Step with [int] { min: 1 }\nexport component Card {\n    count: int\n    computed caption(): string => \"n {count}\"\n    computed twice(): string => caption() + caption()\n    action add(by: Step) => {count: count + by}\n    fn reset() => {count: 0}\n    ```html\n    <p>{twice()}</p><button on={add}>+</button>\n    ```\n}\nfn one(c: Card): Card => Card.apply(c, Card.Action.add, {by: 1})\nfn two(c: Card): Card => Card.reset(c)\ncomponent Draft { n: int }\nview Note(n: int) {\n    ```html\n<i>{n}</i>\n```\n}\n";

    #[test]
    fn component_bodies_navigate_and_rename_only_what_is_not_data() {
        let parts = [("component.kscript", COMPONENT), ("view.kscript", HTML)];
        let Some(mut p) = Project::open("component-rename", CARD, &parts) else {
            return;
        };
        for (used, skip, declared) in [
            ("count + by", 0, "count: int"),
            ("+ by}", 2, "by: Step"),
            ("caption() +", 0, "caption(): string"),
            ("Step)", 0, "Step with"),
            ("Action.add", 7, "add(by"),
            ("reset(c)", 0, "reset() =>"),
        ] {
            let found = p.ask("textDocument/definition", used, 0, skip);
            let (line, column) = find(CARD, declared, 0, 0);
            let start = json!({"line":line,"character":column});
            assert_eq!(found["range"]["start"], start, "{used}");
        }
        for (name, to) in [("caption", "label"), ("Step", "Jump"), ("Card", "Tile")] {
            let expected = CARD.replace(name, to);
            assert_eq!(p.renamed(name, 0, 0, to), Some(expected), "{name}");
        }
        // The state's keys, a posted name and an input are data elsewhere.
        for (needle, skip) in [
            ("count: int", 0),
            ("count + by", 0),
            ("add(by", 0),
            ("by: Step", 0),
            ("reset()", 0),
        ] {
            let answer = p.ask("textDocument/prepareRename", needle, 0, skip);
            assert_eq!(answer, Value::Null, "{needle}");
        }
        p.finish();
    }

    #[test]
    fn an_exported_component_navigates_completes_and_renames_across_files() {
        let parts = [
            ("component.kscript", COMPONENT),
            ("view.kscript", HTML),
            ("cards.kscript", CARD),
        ];
        let main = "import './cards.kscript' as cards\nlet s: cards.Card = {count: 1}\necho cards.Card.add(s, 2).count\necho cards.Card.apply(s, cards.Card.Action.add, {by: 3}).count\n";
        let Some(mut p) = Project::open("component-export", main, &parts) else {
            return;
        };
        let cards = p.uri("cards.kscript");
        for (used, skip, declared) in [
            ("Card =", 0, "Card {"),
            ("Card.add", 5, "add(by"),
            ("Action.add", 7, "add(by"),
        ] {
            let found = p.ask("textDocument/definition", used, 0, skip);
            assert_eq!(found["uri"], cards, "{used}");
            let (line, column) = find(CARD, declared, 0, 0);
            let start = json!({"line":line,"character":column});
            assert_eq!(found["range"]["start"], start, "{used}");
        }
        // Not the helper, nor a generated part.
        let members = p.ask("textDocument/completion", "Card.add", 0, 5);
        assert_eq!(
            labels(&members),
            ["Action", "add", "apply", "view", "dispatch", "Field"]
        );
        let actions = p.ask("textDocument/completion", "Action.add", 0, 7);
        assert_eq!(labels(&actions), ["add", "values"]);
        let used = p.ask("textDocument/references", "Card.add", 0, 5);
        assert_eq!(used.as_array().unwrap().len(), 5, "{used}");
        let renamed = p.renamed("Card =", 0, 0, "Tile");
        assert_eq!(renamed, Some(main.replace("Card", "Tile")));
        p.finish();
        let listed = "import './cards.kscript' { Card }\nlet s: Card = {count: 1}\necho Card.apply(s, Card.Action.add, {by: 3}).count\n";
        let Some(mut p) = Project::open("component-listed", listed, &parts) else {
            return;
        };
        let found = p.ask("textDocument/definition", "Action.add", 0, 7);
        assert_eq!(found["uri"], p.uri("cards.kscript"));
        let renamed = p.renamed("Card =", 0, 0, "Tile");
        assert_eq!(renamed, Some(listed.replace("Card", "Tile")));
        p.finish();
    }

    #[cfg(feature = "host")]
    #[test]
    fn a_route_segment_links_to_the_page_of_a_refused_form() {
        use crate::typed_forms::{HTTP, ROUTES, VIEW};
        let source = "import './routes.kscript' as routes\nimport './view.kscript' as view\nstruct New { pages: int }\nview Shown(id: int) {\n    ```html\n<p>{id}</p>\n```\n}\nfn store(input: New, id: int): string => \"{id}\"\nfn page(form: routes.Form, id: int): view.Html => Shown(id)\nlet book = New.fromForm({pages: \"4\"})\necho routes('/books/7') {\n    post(/books/:id<int>, store)->refused(page)\n}\n";
        let parts = [
            ("routes.kscript", ROUTES),
            ("http.kscript", HTTP),
            ("view.kscript", VIEW),
        ];
        let Some(mut p) = Project::open("refused", source, &parts) else {
            return;
        };
        let found = p.ask("textDocument/definition", "refused(page)", 0, 9);
        assert_eq!(found["range"], word(source, "page(form", 0, 4));
        let found = p.ask("textDocument/definition", "refused(page)", 0, 2);
        assert_eq!(found["uri"], p.uri("routes.kscript"));
        assert_eq!(
            p.renamed("page(form", 0, 0, "again"),
            Some(
                source
                    .replace("page(", "again(")
                    .replace("(page)", "(again)")
            )
        );
        // The page reads the segment, so a rename reaches its parameter too.
        let renamed = p.renamed(":id<", 0, 1, "key").unwrap();
        assert!(renamed.contains("form: routes.Form, key: int): view.Html => Shown(key)"));
        // A struct is one name, also where it reads a form.
        assert_eq!(
            p.renamed("New {", 0, 0, "Added"),
            Some(source.replace("New", "Added"))
        );
        p.finish();
    }

    #[test]
    fn route_segments_link_to_handler_and_guard_parameters() {
        // The astral name makes UTF-16 and byte offsets differ on the line.
        let source = "import './routes.kscript' as routes\ntype Slug with [string] { max: 9 }\nfn allowed(𝑡eam: Slug): bool => true\nfn member(𝑡eam: Slug): bool => true\nfn show(𝑡eam: Slug, user: int): string->can(allowed) { return \"{𝑡eam} {user}\" }\necho routes('', {}) {\n    group(/𝑡/:𝑡eam<Slug>) { get(/users/:user<int>, [member, show])->use(member, failure: routes.denied) }\n}\n";
        let Some(mut p) = Project::open("link", source, &[]) else {
            return;
        };
        let definition = p.ask("textDocument/definition", ":user<", 0, 2);
        assert_eq!(definition["range"], word(source, "user: int", 0, 4));
        // The handler's parameter comes before the guards'.
        let definition = p.ask("textDocument/definition", ":𝑡eam<", 0, 1);
        assert_eq!(definition["range"], word(source, "𝑡eam: Slug", 2, 5));
        let ty = p.ask("textDocument/definition", "<Slug>", 0, 2);
        assert_eq!(ty["range"], word(source, "Slug with", 0, 4));
        for (name, nth) in [("member", 1), ("show]", 0)] {
            let found = p.ask("textDocument/definition", name, nth, 1);
            assert!(found["range"].is_object(), "{name}: {found}");
        }
        let hover = p.ask("textDocument/hover", ":user<", 0, 2);
        let text = hover["contents"]["value"].as_str().unwrap();
        assert!(text.contains("user: int"), "{hover}");

        // Renaming from the literal or a parameter changes every reader.
        let expected = Some(source.replace("𝑡eam", "crew"));
        assert_eq!(p.renamed(":𝑡eam<", 0, 1, "crew"), expected);
        assert_eq!(p.renamed("𝑡eam: Slug", 0, 0, "crew"), expected);
        assert_eq!(
            p.renamed(":user<", 0, 2, "person"),
            Some(
                source
                    .replace(":user<", ":person<")
                    .replace("user: int", "person: int")
                    .replace("{user}", "{person}")
            )
        );
        assert_eq!(
            p.renamed("<Slug>", 0, 1, "Name"),
            Some(source.replace("Slug", "Name"))
        );
        assert_eq!(
            p.renamed("show]", 0, 0, "page"),
            Some(source.replace("show", "page"))
        );
        // A second segment of the same name would not compile.
        assert_eq!(p.renamed(":user<", 0, 2, "𝑡eam"), None);
        p.finish();
    }

    #[test]
    fn a_union_and_its_arms_navigate_and_rename() {
        let source = "struct Cat { name: string }\nstruct Dog { name: string }\ntype Pet = Cat | Dog\nfn say(p: Pet): string => match p {\n    Cat => p.name\n    Dog => \"dog\"\n}\n";
        let Some(mut p) = Project::open("union", source, &[]) else {
            return;
        };
        for nth in [1, 2] {
            let found = p.ask("textDocument/definition", "Dog", nth, 1);
            assert_eq!(found["range"], word(source, "Dog", 0, 3), "{found}");
        }
        for (old, new) in [("Dog", "Hound"), ("Pet", "Animal")] {
            assert_eq!(
                p.renamed(old, 0, 1, new),
                Some(source.replace(old, new)),
                "{old}"
            );
        }
        p.finish();
    }

    #[test]
    fn an_ask_line_navigates() {
        let orm = "export type Id with [int] { min: 1 }\nexport interface FieldType { name: string, nullable: bool, refinement: string?, default: any }\nexport interface Model { name: string }\nexport fn block(name: string): Model => {name: name}\nexport fn field(self: Model, name: string, type: FieldType): Model => self\nexport fn askFree(self: Model, column: Self.Field?, values: list, except: any): bool => true\n";
        let source = "import './orm.kscript' as orm\norm User { id: orm.Id, mail: string }\nstruct Signup {\n    address: string\n    ask address free in User.mail\n}\necho \"done\"\n";
        let Some(mut p) = Project::open("ask", source, &[("orm.kscript", orm)]) else {
            return;
        };
        for (needle, len) in [("address", 7), ("User", 4), ("mail", 4)] {
            let found = p.ask("textDocument/definition", needle, 1, 1);
            assert_eq!(found["range"], word(source, needle, 0, len), "{found}");
        }
        p.finish();
    }

    #[test]
    fn a_nested_struct_navigates_and_renames() {
        let source = "struct Wait {\n    email: string\n    struct Api { source: string }\n}\nstruct Other {\n    id: int\n    struct Api { note: string }\n}\nlet e: Wait.Api = Wait.Api(email: \"a\", source: \"b\")\nfn f(x: Wait.Api): Wait.Api => x\nstruct View { source from Wait.Api\n    from_ from Wait.Api.source\n    mail from Wait.email }\necho f(e)->toJson(View, {from_: \"c\"})\nlet o: Other.Api = Other.Api(id: 1, note: \"n\")\n";
        let Some(mut p) = Project::open("nested", source, &[]) else {
            return;
        };
        let declared = word(source, "Api {", 0, 3);
        for nth in 0..source.matches("Wait.Api").count() {
            let found = p.ask("textDocument/definition", "Wait.Api", nth, 6);
            assert_eq!(found["range"], declared, "{nth}: {found}");
            let found = p.ask("textDocument/definition", "Wait.Api", nth, 1);
            assert_eq!(
                found["range"],
                word(source, "Wait {", 0, 4),
                "{nth}: {found}"
            );
        }
        let found = p.ask("textDocument/definition", "Wait.email", 0, 6);
        assert_eq!(found["range"], word(source, "email: string", 0, 5));
        let found = p.ask("textDocument/typeDefinition", "e: Wait", 0, 0);
        assert_eq!(found["range"], declared);
        let found = p.ask("textDocument/prepareRename", "Wait.Api", 0, 6);
        assert_eq!(found["placeholder"], "Api");

        // The other struct's `Api` is another type.
        let renamed =
            source
                .replace("Wait.Api", "Wait.Web")
                .replacen("struct Api", "struct Web", 1);
        for (needle, nth, skip) in [("Wait.Api", 0, 6), ("Wait.Api", 1, 6), ("Api {", 0, 0)] {
            assert_eq!(
                p.renamed(needle, nth, skip, "Web").as_deref(),
                Some(renamed.as_str()),
                "{needle} {nth}"
            );
        }
        p.finish();
    }

    #[test]
    fn a_mapping_is_renamed_wherever_it_is_named() {
        let routes = concat!(
            "export interface State { sent: map? }\n",
            "export fn block(sent: map?): State => {sent: sent}\n",
            "export fn post(self: State, path: string): State => self\n",
            "export fn matches(self: State): bool => true\n",
            "export fn param(self: State, name: string): string? => null\n",
            "export fn pathParam(self: State, name: string): string? => null\n",
            "export fn form(self: State): map? => null\n",
            "export fn input(self: State): map? => self.sent\n",
            "export fn reject(self: State, name: string): string => name\n",
            "export fn invalid(self: State, err: map): string => err.path\n",
            "export fn handle(self: State, value: string): string => value\n",
            "export fn finish(self: State): string => \"\"\n",
        );
        let source = concat!(
            "import './routes.kscript' as routes\n",
            "struct Owner { login: string }\n",
            "json OwnerApi for Owner { login: \"user.login\" }\n",
            "struct Repo { owner: Owner, all: list<Owner> }\n",
            "json RepoApi for Repo { owner: OwnerApi, all: \"a.b\" with OwnerApi }\n",
            "fn read(text: string): list<Owner> => text->parseJson([OwnerApi])\n",
            "fn store(owner: Owner): string => owner->toJson(OwnerApi)\n",
            "echo routes({}) { post(\"/\", store)->reads(OwnerApi) }\n",
        );
        let Some(mut p) = Project::open("mappings", source, &[("routes.kscript", routes)]) else {
            return;
        };
        let renamed = source.replace("OwnerApi", "PersonApi");
        for nth in 0..source.matches("OwnerApi").count() {
            let found = p.ask("textDocument/definition", "OwnerApi", nth, 1);
            assert_eq!(
                found["range"],
                word(source, "OwnerApi", 0, 8),
                "{nth}: {found}"
            );
            let found = p.renamed("OwnerApi", nth, 1, "PersonApi");
            assert_eq!(found.as_deref(), Some(renamed.as_str()), "{nth}");
        }
        // A key of a mapping is a field of its struct.
        let found = p.ask("textDocument/definition", "all: \"a.b\"", 0, 1);
        assert_eq!(found["range"], word(source, "all: list", 0, 3), "{found}");
        p.finish();
    }

    #[test]
    fn an_imported_nested_struct_navigates_and_renames() {
        let models =
            "export struct Wait {\n    email: string\n    struct Api { source: string }\n}\n";
        for (import, name) in [("as m", "m.Wait.Api"), ("{ Wait }", "Wait.Api")] {
            let source = format!(
                "import './models.kscript' {import}\nlet e: {name} = {name}(email: \"a\", source: \"b\")\nstruct View {{ source from {name} }}\necho e->toJson(View)\n"
            );
            let Some(mut p) =
                Project::open("nested-import", &source, &[("models.kscript", models)])
            else {
                return;
            };
            let last = name.len() - 2;
            for nth in 0..3 {
                let found = p.ask("textDocument/definition", name, nth, last);
                assert_eq!(found["range"], word(models, "Api", 0, 3), "{name} {nth}");
                assert_eq!(found["uri"], p.uri("models.kscript"));
                let found = p.ask("textDocument/definition", name, nth, last - 3);
                assert_eq!(found["range"], word(models, "Wait", 0, 4), "{name} {nth}");
            }
            let expected = source.replace(".Api", ".Web");
            assert_eq!(p.renamed(name, 0, last, "Web"), Some(expected), "{name}");
            p.finish();
        }
    }

    #[test]
    fn an_unimported_add_on_has_an_import_fix() {
        let library = "export modifier loud on fn(..): string => next()\n";
        let source = "fn g(): string->loud() => \"g\"\necho g()\n";
        let (root, base) = block_workspace("add-on-import");
        std::fs::write(root.join("lib.kscript"), library).unwrap();
        std::fs::write(root.join("main.kscript"), source).unwrap();
        let mut c = Client::launch_with(&mut cli(), Some(&root));
        if c.initialize()["workspaceSymbolProvider"] != true {
            c.finish();
            return;
        }
        let uri = format!("{base}/main.kscript");
        assert_eq!(c.open(&uri, source)[0]["code"], "KS_CALL");
        let actions = c.request(
            "textDocument/codeAction",
            json!({"textDocument":{"uri":uri},"range":span(0,16,20),"context":{"only":["quickfix"]}}),
        );
        assert_eq!(
            actions[0]["edit"]["changes"][&uri][0]["newText"],
            "import \"./lib.kscript\" { loud }\n\n",
            "{actions}"
        );
        c.finish();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn completion_lists_the_add_ons_that_fit() {
        let library = "export modifier again<T> on fn(..): T => next()\nexport modifier loud on fn(..): string => next()\n";
        let source = "import './lib.kscript' { again, loud }\nfn f(n: int): int->again() => n\nfn g(): string->loud() => \"g\"\n";
        let Some(mut p) = Project::open("add-on-list", source, &[("lib.kscript", library)]) else {
            return;
        };
        for (at, expected) in [("again()", &["again"][..]), ("loud()", &["again", "loud"])] {
            let found = p.ask("textDocument/completion", at, 0, 0);
            let labels: Vec<_> = found["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| item["label"].as_str().unwrap())
                .collect();
            assert_eq!(labels, expected, "{at}");
        }
        p.finish();
    }

    /// A package open in the editor keeps its own grants, not the entry's.
    #[test]
    fn a_package_is_offered_only_add_ons_it_has_the_grants_for() {
        use std::fs;
        for (host, expected) in [(json!(["clock"]), &[][..]), (json!(["read"]), &["keeps()"])] {
            let (root, base) = block_workspace(&format!("add-on-grants-{}", expected.len()));
            for name in ["keep", "pages"] {
                fs::create_dir(root.join(name)).unwrap();
            }
            let keep = "export modifier keeps<T> on fn(..): T {\n    let x = hostRead(\"a\")\n    return next()\n}\n";
            let pages = "import 'acme/keep' { keeps }\nexport fn page(): int => 1\n";
            let package = |name: &str, dependencies: Value| {
                json!({"schemaVersion":1,"kind":"library","name":name,"version":"1.0.0",
                    "exports":{".":"index.kscript"},"dependencies":dependencies})
                .to_string()
            };
            for (file, text) in [
                ("keep/index.kscript", keep.to_owned()),
                ("keep/kscript.json", package("acme/keep", json!({}))),
                ("pages/index.kscript", pages.to_owned()),
                (
                    "pages/kscript.json",
                    package("acme/pages", json!({"acme/keep":{"shared":true}})),
                ),
                (
                    "main.kscript",
                    "import 'acme/pages' as pages\necho pages.page()\n".to_owned(),
                ),
                (
                    "kscript.json",
                    json!({"schemaVersion":1,"dependencies":{
                    "acme/keep":{"path":"keep","host":["read"]},
                    "acme/pages":{"path":"pages","host":host}}})
                    .to_string(),
                ),
            ] {
                fs::write(root.join(file), text).unwrap();
            }
            for env in [&[][..], &["--env", "dev"]] {
                let output = cli()
                    .current_dir(&root)
                    .args(["lock", "main.kscript"])
                    .args(env)
                    .output()
                    .unwrap();
                assert!(output.status.success(), "{output:?}");
            }
            let mut c = Client::launch_with(&mut cli(), Some(&root));
            if c.initialize()["workspaceSymbolProvider"] == true {
                let uri = format!("{base}/pages/index.kscript");
                let edited = pages.replace("int =>", "int-> =>");
                c.open(&uri, &edited);
                let (line, col) = find(&edited, "int->", 0, 5);
                let found = c.request("textDocument/completion", point(&uri, line, col));
                let labels: Vec<_> = found["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|i| i["label"].as_str().unwrap())
                    .collect();
                assert_eq!(labels, expected);
            }
            c.finish();
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn rename_reaches_the_body_of_an_add_on() {
        let source = "fn wait(n: int): int => n\nmodifier slow<T> on fn(..): T {\n    let pause = wait(1)\n    echo pause\n    return next()\n}\nfn a(): int->slow() => wait(2)\necho a()\n";
        let Some(mut p) = Project::open("add-on", source, &[]) else {
            return;
        };
        assert_eq!(
            p.renamed("wait(2)", 0, 1, "sleep"),
            Some(source.replace("wait", "sleep"))
        );
        assert_eq!(
            p.renamed("pause =", 0, 1, "held"),
            Some(source.replace("pause", "held"))
        );
        p.finish();
    }

    #[test]
    fn rename_reaches_a_constant_an_add_on_takes() {
        let source = "export const often = 2\nmodifier again<T>(times: int = 1) on fn(..): T {\n    echo times\n    return next()\n}\nfn a(): int->again(often)->again(times: often) => 1\necho a()\n";
        let Some(mut p) = Project::open("add-on-constant", source, &[]) else {
            return;
        };
        assert_eq!(
            p.renamed("often =", 0, 1, "count"),
            Some(source.replace("often", "count"))
        );
        // A label could be written in another file, so nothing is renamed.
        assert_eq!(p.renamed("times: int", 0, 1, "count"), None);
        assert_eq!(p.renamed("times\n", 0, 1, "count"), None);
        p.finish();
    }

    #[test]
    fn a_segment_read_by_an_imported_handler_navigates_but_does_not_rename() {
        let pages = "export fn show(user: int): string => \"{user}\"\n";
        let source = "import './routes.kscript' as routes\nimport './pages.kscript' as pages\nfn member(user: int): bool => true\necho routes('', {}) {\n    get(/users/:user<int>, [member, pages.show])\n    get(/other/:user<int>, pages.show)\n}\n";
        let Some(mut p) = Project::open("imported", source, &[("pages.kscript", pages)]) else {
            return;
        };
        for (needle, skip) in [(":user<", 2), ("user: int", 0)] {
            let prepare = p.ask("textDocument/prepareRename", needle, 0, skip);
            assert_eq!(prepare, Value::Null, "{needle}");
            assert_eq!(p.renamed(needle, 0, skip, "person"), None, "{needle}");
        }
        let found = p.ask("textDocument/definition", ":user<", 1, 2);
        assert_eq!(found["uri"], p.uri("pages.kscript"));
        assert_eq!(found["range"], word(pages, "user: int", 0, 4));
        p.finish();
    }

    #[test]
    fn a_package_with_record_contract_files_does_not_block_route_rename() {
        let source = "import 'team/shared' as shared\nimport './routes.kscript' as routes\nfn show(user: int): string => \"{user}\"\necho routes('', {}) {\n    get(/users/:user<int>, show)\n}\n";
        let files = [
            (
                "kscript.json",
                r#"{"schemaVersion":1,"main":"main.kscript","dependencies":{"team/shared":{"path":"shared"}}}"#,
            ),
            (
                "shared/kscript.json",
                r#"{"schemaVersion":1,"name":"team/shared","kind":"library","version":"0.1.0","exports":{".":"src/index.kscript"},"parts":["src/types.kscript"],"dependencies":{},"capabilities":[]}"#,
            ),
            ("shared/src/index.kscript", "export fn one(): int => 1\n"),
            (
                "shared/src/types.kscript",
                "export interface Cookie { name: string }\n",
            ),
        ];
        let Some(mut p) = Project::open("package", source, &files) else {
            return;
        };
        assert_eq!(
            p.renamed(":user<", 0, 2, "person"),
            Some(
                source
                    .replace("user:", "person:")
                    .replace(":user<", ":person<")
                    .replace("{user}", "{person}")
            )
        );
        p.finish();
    }

    fn sha(data: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        format!("{:x}", Sha256::digest(data))
    }

    // A pin covers the entry alone, or the hashes of the entry and each part.
    fn package_sha(entry: &str, parts: &[&str]) -> String {
        if parts.is_empty() {
            return sha(entry.as_bytes());
        }
        let hashes: String = std::iter::once(&entry)
            .chain(parts)
            .map(|text| sha(text.as_bytes()))
            .collect();
        sha(hashes.as_bytes())
    }

    // An edit to a pinned package's source would break its pin.
    #[test]
    fn rename_never_edits_a_pinned_package_and_still_edits_the_project() {
        let record = "export interface Options { code: int = 200 }\n";
        for (name, part) in [
            ("pin-record", Some(record)),
            ("pin-plain", Some("export const code: int = 200\n")),
            ("pin-none", None),
        ] {
            let manifest = format!(
                r#"{{"schemaVersion":1,"name":"team/shared","kind":"library","version":"0.1.0","exports":{{".":"src/index.kscript"}},{}"dependencies":{{}},"capabilities":[]}}"#,
                part.map_or("", |_| r#""parts":["src/types.kscript"],"#)
            );
            let library =
                "import './helper.kscript' as helper\nexport fn greet(): string => helper.hi()\n";
            let source = "import 'team/shared' as demo\nimport './local.kscript' as local\nfn twice(text: string): string => text + text\necho twice(demo.greet() + local.shout())\n";
            let parts = part.map_or(vec![], |text| vec![text]);
            let pin = json!({
                "version": "0.1.0",
                "manifestSha256": sha(manifest.as_bytes()),
                "sourceSha256": package_sha(library, &parts),
            });
            let app = json!({
                "schemaVersion": 1,
                "main": "main.kscript",
                "dependencies": {"team/shared": {"path": "shared", "pin": pin}},
            })
            .to_string();
            let mut files = vec![
                ("kscript.json", app.as_str()),
                ("local.kscript", "export fn shout(): string => \"yo\"\n"),
                ("shared/kscript.json", manifest.as_str()),
                ("shared/src/index.kscript", library),
                (
                    "shared/src/helper.kscript",
                    "export fn hi(): string => \"hi\"\n",
                ),
            ];
            files.extend(part.map(|text| ("shared/src/types.kscript", text)));
            let Some(mut p) = Project::open(name, source, &files) else {
                return;
            };
            let at = p.ask("textDocument/prepareRename", "greet()", 0, 1);
            assert_eq!(at, Value::Null, "{name}");
            assert_eq!(p.renamed("greet()", 0, 1, "hello"), None, "{name}");
            assert_eq!(
                p.renamed("twice(text", 0, 1, "double"),
                Some(source.replace("twice", "double")),
                "{name}"
            );
            let (main, local) = (p.uri("main.kscript"), p.uri("local.kscript"));
            // Renaming a file must not rewrite the import inside the package.
            let moved = p.uri("shared/src/helper.kscript");
            let files =
                json!({"files":[{"oldUri":moved,"newUri":moved.replace("helper", "other")}]});
            p.client
                .send(json!({"method":"workspace/willRenameFiles","params":files,"id":900}));
            assert_eq!(p.client.read()["error"]["code"], -32602, "{name}");
            let (line, col) = find(source, "shout", 0, 1);
            let mut params = point(&main, line, col);
            params["newName"] = json!("call");
            let changes = p.client.request("textDocument/rename", params);
            for uri in [&main, &local] {
                assert_eq!(changes["changes"][uri][0]["newText"], "call", "{name}");
            }
            assert_eq!(changes["changes"].as_object().unwrap().len(), 2, "{name}");
            p.finish();
        }
    }

    // The symbol is editable, but one of its readers is inside the pin.
    #[test]
    fn rename_refuses_a_project_symbol_that_a_pinned_package_reads() {
        let manifest = r#"{"schemaVersion":1,"name":"team/shared","kind":"library","version":"0.1.0","exports":{".":"src/index.kscript"},"dependencies":{"team/base":{"shared":true}},"capabilities":[]}"#;
        let base = r#"{"schemaVersion":1,"name":"team/base","kind":"library","version":"0.1.0","exports":{".":"src/index.kscript"}}"#;
        let library = "import 'team/base' as base\nexport fn greet(): string => base.title()\n";
        let source = "import 'team/shared' as demo\nimport 'team/base' as base\necho demo.greet() + base.title()\n";
        let pin = json!({
            "version": "0.1.0",
            "manifestSha256": sha(manifest.as_bytes()),
            "sourceSha256": package_sha(library, &[]),
        });
        let app = json!({
            "schemaVersion": 1,
            "main": "main.kscript",
            "dependencies": {
                "team/shared": {"path": "shared", "pin": pin},
                "team/base": {"path": "base"},
            },
        })
        .to_string();
        let files = [
            ("kscript.json", app.as_str()),
            ("base/kscript.json", base),
            (
                "base/src/index.kscript",
                "export fn title(): string => \"t\"\n",
            ),
            ("shared/kscript.json", manifest),
            ("shared/src/index.kscript", library),
        ];
        let Some(mut p) = Project::open("pin-reader", source, &files) else {
            return;
        };
        assert_eq!(p.renamed("title()", 0, 1, "label"), None);
        p.finish();
    }

    const MAIN: &str = "file:///app/main.kscript";

    fn routes_client(source: &str) -> Option<Client> {
        let mut c = Client::editor()?;
        c.open("file:///app/routes.kscript", ROUTES);
        c.open(MAIN, source);
        Some(c)
    }

    #[test]
    fn a_group_of_literals_resolves_without_the_route_library() {
        let source = "import 'kscript/routes' as routes\nfn show(team: int, user: int): string => ''\nroutes {\n    group(/t/:team<int>) { get(/u/:user<int>, show) }\n}\n";
        let Some(mut c) = Client::editor() else {
            return;
        };
        c.open(MAIN, source);
        for (needle, param) in [(":team<", "team: int"), (":user<", "user: int")] {
            let (line, col) = find(source, needle, 0, 2);
            let found = c.request("textDocument/definition", point(MAIN, line, col));
            assert_eq!(
                found["range"],
                word(source, param, 0, param.len() as u32 - 5),
                "{needle}"
            );
        }
        c.finish();
    }

    #[test]
    fn route_segment_types_are_those_that_the_compiler_takes() {
        let head = "import './routes.kscript' as routes\nenum Color { Red, Green }\nenum Shape { Circle(size: int), Dot }\ntype Slug with [string] { max: 9 }\ntype Short with [Slug] { max: 3 }\ntype Numbers with [list<int>] { max: 3 }\nstruct Point { x: int }\nfn show(name: string): string => name\n";
        let Some(mut c) = routes_client(head) else {
            return;
        };
        let source = format!("{head}echo routes('', {{}}) {{ get(/a/:name<, show) }}\n");
        c.send(json!({"method":"textDocument/didChange","params":{
            "textDocument":{"uri":MAIN,"version":2},"contentChanges":[{"text":source}]
        }}));
        c.read();
        let (line, col) = find(&source, ":name<", 0, 6);
        let found = labels(&c.request("textDocument/completion", point(MAIN, line, col)));
        let offered = |name: &str| found.contains(&format!("{name}>"));
        for name in ["Color", "Slug", "Short", "int", "uuid"] {
            assert!(offered(name), "{name} {found:?}");
        }
        for name in ["Shape", "Numbers", "Point"] {
            assert!(!offered(name), "{name} {found:?}");
        }
        c.finish();
    }

    #[test]
    fn unfinished_route_literals_complete_names_and_types() {
        let head = "import './routes.kscript' as routes\ntype Slug with [string] { max: 9 }\nfn show(𝑡eam: Slug, user: int, form: map): string => ''\n";
        let Some(mut c) = routes_client(head) else {
            return;
        };
        let mut version = 1;
        let mut complete = |c: &mut Client, route: &str| {
            version += 1;
            let source = format!(
                "{head}echo routes('', {{}}) {{ {} }}\n",
                route.replace('|', "")
            );
            c.send(json!({"method":"textDocument/didChange","params":{
                "textDocument":{"uri":MAIN,"version":version},
                "contentChanges":[{"text":source}]
            }}));
            c.read();
            let marked = format!("{head}echo routes('', {{}}) {{ {route} }}\n");
            let (line, col) = find(&marked, "|", 0, 0);
            c.request("textDocument/completion", point(MAIN, line, col))
        };
        let names = complete(&mut c, "get(/𝑡/:|, show)");
        assert_eq!(labels(&names), ["𝑡eam<Slug>", "user<int>"]);
        let names = complete(&mut c, "get(/𝑡/:user<int>/:|, show)");
        assert_eq!(labels(&names), ["𝑡eam<Slug>"]);
        let names = complete(&mut c, "group(/a/:|) { get(/b, show) }");
        assert_eq!(labels(&names), ["𝑡eam<Slug>", "user<int>"]);
        let types = complete(&mut c, "get(/𝑡/:user<|, show)");
        let found = labels(&types);
        assert_eq!(found[0], "int>");
        assert!(
            found.iter().any(|l| l == "Slug>") && found.iter().any(|l| l == "uuid>"),
            "{found:?}"
        );
        // The replaced range counts UTF-16 units.
        let typed = complete(&mut c, "get(/𝑡/:x<Sl|>, show)");
        assert_eq!(labels(&typed), ["Slug"]);
        let line = "echo routes('', {}) { get(/𝑡/:x<".encode_utf16().count() as u32;
        assert_eq!(
            typed["items"][0]["textEdit"]["range"],
            span(3, line, line + 2)
        );
        // No unfinished spelling may stop the server.
        for route in [
            "get(/|",
            "get(/:|",
            "get(/:a<|",
            "get(/:a<b.|",
            "get(/:a*<|>/:|",
            "get(/:a<int>|",
            "get(/é/:é|",
            "get(/x/:|) {",
            "group(/:a<|",
            "get(/:a<<>|::|",
        ] {
            let route = if route.matches('|').count() > 1 {
                route.replacen('|', "", route.matches('|').count() - 1)
            } else {
                route.to_owned()
            };
            complete(&mut c, &route);
            let (line, col) = (
                3,
                "echo routes('', {}) { get(/".encode_utf16().count() as u32,
            );
            for method in [
                "textDocument/definition",
                "textDocument/hover",
                "textDocument/prepareRename",
                "textDocument/references",
            ] {
                c.request(method, point(MAIN, line, col));
            }
        }
        c.finish();
    }

    #[test]
    fn declared_names_and_declaration_words_answer_hover() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:hover";
        let source = "struct User {\n    a: private set int = 0\n}\njson Api for User strict {}\nerror Gone { id: int }\nfn ok(): bool => true\nfn f(): int->can(ok) => 1\ntry { f() } catch Gone as e { echo e }\nlet x = f() catch Gone => 2\nthrow Gone \"m\" { id: x }\n";
        assert_eq!(c.open(uri, source), json!([]));
        for (needle, occurrence, length) in [
            ("struct", 0, 6),
            ("private", 0, 7),
            ("set", 0, 3),
            ("json", 0, 4),
            ("strict", 0, 6),
            ("error", 0, 5),
            ("can", 0, 3),
            ("User strict", 0, 4),
            ("Gone as", 0, 4),
            ("Gone =>", 0, 4),
            ("Gone \"m", 0, 4),
        ] {
            let (line, col) = find(source, needle, occurrence, 1);
            let hover = c.request("textDocument/hover", point(uri, line, col));
            assert_eq!(
                hover["range"],
                span(line, col - 1, col - 1 + length),
                "{needle} {hover}"
            );
        }
        // A thrown or caught name leads to its declaration.
        for needle in ["Gone as", "Gone =>", "Gone \"m"] {
            let (line, col) = find(source, needle, 0, 1);
            let found = c.request("textDocument/definition", point(uri, line, col));
            assert_eq!(found["range"], span(4, 6, 10), "{needle}");
        }
        c.finish();
    }

    #[test]
    fn a_struct_is_listed_once_in_the_outline() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:outline";
        assert_eq!(c.open(uri, "struct User {\n    id: int\n}\n"), json!([]));
        let symbols = c.request(
            "textDocument/documentSymbol",
            json!({"textDocument":{"uri":uri}}),
        );
        assert_eq!(symbols.as_array().unwrap().len(), 1, "{symbols}");
        let found = c.request("workspace/symbol", json!({"query":"User"}));
        assert_eq!(found.as_array().unwrap().len(), 1, "{found}");
        c.finish();
    }

    #[test]
    fn a_parallel_field_shows_its_type() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:fields";
        let source = "let r = parallel { a: 1, b: \"x\" }\necho r.a\necho r.b\n";
        assert_eq!(c.open(uri, source), json!([]));
        for (line, text) in [(1, "a: int"), (2, "b: string")] {
            let hover = c.request("textDocument/hover", point(uri, line, 7));
            assert_eq!(hover["contents"]["value"], text);
        }
        let items = c.request("textDocument/completion", point(uri, 1, 7));
        let details: Vec<_> = items["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["detail"].clone())
            .collect();
        assert_eq!(details, [json!("a: int"), json!("b: string")], "{items}");
        c.finish();
    }

    // A `parallel` result has a type with no declaration behind it.
    #[test]
    fn a_parallel_result_answers_hover_completion_and_methods() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:parallel";
        let text = "let r = parallel { a: 1, b: parallel { c: 2 } }\necho r->toJson()\necho r.b->keys()\nlet all = [r]\necho all[0].a\n";
        assert_eq!(c.open(uri, text), json!([]));
        for (line, character) in [(0, 4), (1, 5), (1, 9), (2, 9), (3, 4), (4, 12)] {
            c.request("textDocument/hover", point(uri, line, character));
            c.request("textDocument/completion", point(uri, line, character));
        }
        let hover = c.request("textDocument/hover", point(uri, 1, 5));
        assert!(
            hover["contents"]["value"]
                .as_str()
                .unwrap()
                .starts_with("let r"),
            "{hover}"
        );
        c.finish();
    }
    // A list or struct constant is typed in a function as at the top.
    #[test]
    fn a_container_constant_is_shown_inside_a_function() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:containers";
        let text = "struct P { n: int }\nconst primes = [2, 3]\nconst origin = P(n: 1)\nfn show() {\n    echo primes\n    echo origin\n}\nshow()\necho primes\n";
        assert_eq!(c.open(uri, text), json!([]));
        let top = c.request("textDocument/hover", point(uri, 8, 7));
        for (line, declared, name) in [(4, 1, "primes"), (5, 2, "origin")] {
            let at = point(uri, line, 10);
            let hover = c.request("textDocument/hover", at.clone());
            if name == "primes" {
                assert_eq!(hover["contents"], top["contents"]);
            }
            let shown = hover["contents"]["value"].as_str().unwrap();
            assert!(
                shown.starts_with(&format!("const {name}: ")) && !shown.ends_with("any"),
                "{shown}"
            );
            let found = c.request("textDocument/definition", at.clone());
            assert_eq!(found["range"]["start"]["line"], declared, "{name}: {found}");
            let items = c.request("textDocument/completion", at);
            let items = items.get("items").unwrap_or(&items);
            let labels: Vec<_> = items
                .as_array()
                .unwrap()
                .iter()
                .map(|i| &i["label"])
                .collect();
            assert!(labels.contains(&&json!(name)), "{name}: {labels:?}");
        }
        c.finish();
    }

    // What `check` accepts inside a function, the editor shows there too.
    #[test]
    fn a_constant_of_any_literal_is_shown_inside_a_function() {
        let Some(mut c) = Client::editor() else {
            return;
        };
        let uri = "untitled:constants";
        let text = "const wait = 70ms\nconst price = GBP12.50\nconst owner = @ann\nconst banner = ```\n    two\n```\nfn show() {\n    echo wait\n    echo price\n    echo owner\n    echo banner\n    echo wait->type()\n}\nshow()\n";
        assert_eq!(c.open(uri, text), json!([]));
        for (line, declared, name, kind) in [
            (7, 0, "wait", "duration"),
            (8, 1, "price", "money"),
            (9, 2, "owner", "handle"),
            (10, 3, "banner", "string"),
        ] {
            let at = point(uri, line, 10);
            let hover = c.request("textDocument/hover", at.clone());
            assert_eq!(hover["contents"]["value"], format!("const {name}: {kind}"));
            let found = c.request("textDocument/definition", at.clone());
            assert_eq!(found["range"]["start"]["line"], declared, "{name}: {found}");
            let items = c.request("textDocument/completion", at);
            let items = items.get("items").unwrap_or(&items);
            let labels: Vec<_> = items
                .as_array()
                .unwrap()
                .iter()
                .map(|i| &i["label"])
                .collect();
            assert!(labels.contains(&&json!(name)), "{name}: {labels:?}");
        }
        c.finish();
    }

    mod editor_rows;
    mod projects;
}
