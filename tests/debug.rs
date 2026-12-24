use crate::support;
use serde_json::Value;
use std::process::Command;

fn cli() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript"));
    cmd.env_remove("KSCRIPT_ENV")
        .env_remove("KSCRIPT_HOME")
        .env(
            "KSCRIPT_CATALOG",
            support::catalogue_for(support::Catalogue::new().add(support::stand_in::debug())),
        );
    cmd
}

#[test]
fn optional_debug_adapter_requires_development() {
    let output = cli().arg("context").output().unwrap();
    let context: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        context["result"]["toolLibraries"]["kscript/debug"]["linked"],
        cfg!(feature = "debug")
    );
    let binary = std::fs::read(env!("CARGO_BIN_EXE_kscript")).unwrap();
    let handler = b"supportsConfigurationDoneRequest";
    // Both profiles keep the protocol handler in the separate library catalogue.
    assert!(!binary.windows(handler.len()).any(|w| w == handler));
    #[cfg(feature = "debug")]
    {
        let root = std::env::temp_dir().join(format!("ks-no-debug-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let exe = root.join(format!("kscript{}", std::env::consts::EXE_SUFFIX));
        support::copy_program(env!("CARGO_BIN_EXE_kscript"), &exe);
        let missing = Command::new(&exe)
            .env_remove("KSCRIPT_CATALOG")
            .args(["debug", "--env", "dev"])
            .output()
            .unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(missing.status.code(), Some(3));
        assert!(missing.stdout.is_empty());
        assert_eq!(
            String::from_utf8(missing.stderr).unwrap().trim(),
            "KS_DEBUG_IO"
        );
    }
    for env in ["prod", "ci", "dev", "local"] {
        let out = cli().args(["debug", "--env", env]).output().unwrap();
        if cfg!(feature = "debug") && matches!(env, "dev" | "local") {
            assert!(out.status.success() && out.stdout.is_empty(), "{out:?}");
        } else {
            let expected = if matches!(env, "dev" | "local") {
                "KS_DEBUG_UNAVAILABLE"
            } else {
                "KS_DEBUG_ENVIRONMENT"
            };
            let failure: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(failure["diagnostics"][0]["code"], expected);
        }
    }
}

#[cfg(feature = "debug")]
mod protocol {
    use super::*;
    use serde_json::json;
    use std::{
        fs,
        io::{BufRead, BufReader, Read, Write},
        path::PathBuf,
        process::{Child, Stdio},
        sync::mpsc,
        time::Duration,
    };

    struct Client {
        child: Child,
        replies: mpsc::Receiver<Value>,
        file: PathBuf,
        request_id: u32,
        sequence: u32,
    }

    impl Drop for Client {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = fs::remove_dir_all(self.file.parent().unwrap());
        }
    }

    impl Client {
        fn start(source: &str) -> Self {
            let mut child = cli()
                .args(["debug", "--env", "dev"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let root = std::env::temp_dir().join(format!("kscript-dap-{}", child.id()));
            fs::create_dir(&root).unwrap();
            let file = root.join("hello world.kscript");
            fs::write(&file, source).unwrap();
            let mut stdout = BufReader::new(child.stdout.take().unwrap());
            let (sender, replies) = mpsc::channel();
            std::thread::spawn(move || {
                let mut header = String::new();
                while stdout.read_line(&mut header).unwrap() > 0 {
                    let length = header
                        .trim()
                        .strip_prefix("Content-Length: ")
                        .unwrap()
                        .parse::<usize>()
                        .unwrap();
                    assert!(length <= 1 << 20);
                    let mut body = vec![0; length + 2];
                    stdout.read_exact(&mut body).unwrap();
                    assert_eq!(&body[..2], b"\r\n");
                    if sender
                        .send(serde_json::from_slice(&body[2..]).unwrap())
                        .is_err()
                    {
                        break;
                    }
                    header.clear();
                }
            });
            let mut client = Self {
                child,
                replies,
                file,
                request_id: 0,
                sequence: 0,
            };
            let caps = client.request("initialize", json!({"adapterID":"kscript"}));
            assert_eq!(caps["supportsConfigurationDoneRequest"], true);
            client
        }

        fn receive(&mut self) -> Value {
            let msg = self.replies.recv_timeout(Duration::from_secs(10)).unwrap();
            self.sequence += 1;
            assert_eq!(msg["seq"], self.sequence, "{msg}");
            msg
        }

        fn send(&mut self, command: &str, args: Value, success: bool) -> Value {
            self.request_id += 1;
            let body =
                json!({"type":"request","seq":self.request_id,"command":command,"arguments":args})
                    .to_string();
            write!(
                self.child.stdin.as_mut().unwrap(),
                "Content-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            let reply = self.receive();
            assert_eq!(reply["type"], "response", "{reply}");
            assert_eq!(reply["command"], command);
            assert_eq!(reply["request_seq"], self.request_id);
            assert_eq!(reply["success"], success, "{reply}");
            reply
        }

        fn request(&mut self, command: &str, args: Value) -> Value {
            self.send(command, args, true)["body"].take()
        }

        fn event(&mut self, expected: &str) -> Value {
            let event = self.receive();
            assert_eq!(event["type"], "event", "{event}");
            assert_eq!(event["event"], expected, "{event}");
            event["body"].clone()
        }

        fn launch(&mut self, stop: bool) {
            self.request("launch", json!({"program":self.file, "stopOnEntry":stop}));
            self.event("initialized");
        }

        fn stack(&mut self, reason: &str) -> Value {
            let stop = self.event("stopped");
            assert_eq!(stop["threadId"], 1);
            assert_eq!(stop["reason"], reason);
            self.request("stackTrace", json!({"threadId":1}))["stackFrames"].take()
        }

        fn locals(&mut self, frame: &Value) -> Value {
            let reply = self.request("scopes", json!({"frameId":frame["id"]}));
            let id = &reply["scopes"][0]["variablesReference"];
            self.request("variables", json!({"variablesReference":id}))["variables"].take()
        }

        fn exit(&mut self, code: i64) {
            assert_eq!(self.event("exited")["exitCode"], code);
            self.event("terminated");
            self.request("disconnect", json!({}));
            assert!(self.child.wait().unwrap().success());
        }
    }

    #[test]
    fn automatic_main_has_a_caller_location_even_without_top_level_statements() {
        let mut client = Client::start("fn main() {\n    echo 'once'\n}\n");
        client.launch(false);
        client.request(
            "setBreakpoints",
            json!({"source":{"path":client.file},"breakpoints":[{"line":2}]}),
        );
        client.request("configurationDone", json!({}));
        let frames = client.stack("breakpoint");
        assert_eq!(frames[0]["name"], "main");
        assert_eq!(frames[0]["line"], 2);
        assert_eq!(frames[1]["line"], 1);
        client.request("continue", json!({"threadId":1}));
        assert_eq!(client.event("output")["output"], "once\n");
        client.exit(0);
    }

    #[test]
    fn launch_arguments_are_the_words_of_the_script() {
        let mut client = Client::start(
            "fn main(name: string, code: int = 0): int {\n    echo name\n    if code == 0 { throw \"no {name}\" }\n    return code\n}\n",
        );
        let with = |args: Value| json!({"program":client.file, "args":args});
        let refused = [
            with(json!("Joan")),
            with(json!([1])),
            with(json!([])),
            with(json!(["Joan", "--code", "x"])),
            // An option of KScript in a launch grants nothing either.
            with(json!(["Joan", "--read", "."])),
        ];
        let good = with(json!(["Joan", "--code=9"]));
        for args in refused {
            client.send("launch", args, false);
        }
        client.request("launch", good);
        client.event("initialized");
        client.request("configurationDone", json!({}));
        assert_eq!(client.event("output")["output"], "Joan\n");
        client.exit(9);
    }

    #[test]
    fn block_methods_launch_and_stop_with_their_own_frame_name() {
        let mut client = Client::start(include_str!("../examples/blocks/main.kscript"));
        fs::write(
            client.file.with_file_name("model.kscript"),
            include_str!("../examples/blocks/model.kscript"),
        )
        .unwrap();
        client.launch(false);
        client.request(
            "setBreakpoints",
            json!({"source":{"path":client.file},"breakpoints":[{"line":9}]}),
        );
        client.request("configurationDone", json!({}));
        let frames = client.stack("breakpoint");
        assert_eq!(frames[0]["name"], "onLazyLoad");
        assert_eq!(frames[0]["line"], 9);
    }

    #[test]
    fn break_in_function_inspect_both_frames_and_step_to_completion() {
        let mut client = Client::start(
            "fn inc(n: int): int {\r\n    let x = n + 1\r\n    return x\r\n}\r\nlet start = 4\r\nlet answer = inc(start)\r\necho answer\r\n",
        );
        client.launch(false);
        let breaks = client.request(
            "setBreakpoints",
            json!({"source":{"path":client.file},"breakpoints":[{"line":2},{"line":4}]}),
        );
        assert_eq!(breaks["breakpoints"][0]["verified"], true);
        assert_eq!(breaks["breakpoints"][1]["verified"], false);
        client.request("configurationDone", json!({}));
        let frames = client.stack("breakpoint");
        assert_eq!(frames[0]["name"], "inc");
        assert_eq!(frames[0]["line"], 2);
        assert_eq!(frames[0]["source"]["path"], json!(client.file));
        assert_eq!(frames[1]["line"], 6);
        assert_eq!(
            client.locals(&frames[0]),
            json!([{"name":"n","type":"int","value":"4","variablesReference":0}])
        );
        let outer = client.locals(&frames[1]);
        assert_eq!(outer.as_array().unwrap().len(), 1);
        assert_eq!(outer[0]["name"], "start");
        client.request("next", json!({"threadId":1}));
        let step = client.stack("step");
        assert_eq!(step[0]["line"], 3);
        assert!(
            client
                .locals(&step[0])
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["name"] == "x" && v["value"] == "5")
        );
        client.send("scopes", json!({"frameId":frames[0]["id"]}), false);
        client.request("stepOut", json!({"threadId":1}));
        assert_eq!(client.stack("step")[0]["line"], 7);
        client.request("continue", json!({"threadId":1}));
        assert_eq!(
            client.event("output"),
            json!({"category":"stdout","output":"5\n"})
        );
        client.exit(0);
    }

    #[test]
    fn entry_and_step_into_an_import_then_over_another_call() {
        let mut client = Client::start(
            "import \"./math.kscript\" as math\nlet a = math.double(3)\nlet b = math.double(a)\necho b\n",
        );
        let math = client.file.with_file_name("math.kscript");
        fs::write(
            &math,
            "export fn double(x: int): int {\n    return x * 2\n}\n",
        )
        .unwrap();
        let lock = cli()
            .arg("lock")
            .arg(&client.file)
            .args(["--env", "dev"])
            .output()
            .unwrap();
        assert!(lock.status.success(), "{lock:?}");
        client.request(
            "launch",
            json!({"program":client.file,"locked":true,"stopOnEntry":true}),
        );
        client.event("initialized");
        client.request("configurationDone", json!({}));
        let entry = client.stack("entry");
        assert_eq!(entry[0]["line"], 2);
        assert_eq!(client.locals(&entry[0]), json!([]));
        client.request("stepIn", json!({"threadId":1}));
        let inner = client.stack("step");
        assert_eq!(
            inner[0]["source"]["path"],
            json!(math.canonicalize().unwrap())
        );
        assert_eq!(inner[0]["line"], 2);
        assert_eq!(client.locals(&inner[0])[0]["value"], "3");
        client.request("next", json!({"threadId":1}));
        assert_eq!(client.stack("step")[0]["line"], 3);
        client.request("next", json!({"threadId":1}));
        assert_eq!(client.stack("step")[0]["line"], 4);
        client.request("continue", json!({"threadId":1}));
        assert_eq!(client.event("output")["output"], "12\n");
        client.exit(0);
    }

    #[test]
    fn inspect_nested_collections_only_while_paused_in_import() {
        let mut c = Client::start(
            "import './items.kscript' as items\nlet answer = items.first({names: ['a','b']})\necho answer",
        );
        let items = c.file.with_file_name("items.kscript");
        fs::write(
            &items,
            "export fn first(data: map): any {\r\n    /* 🧭 */ return data.names[0]\r\n}",
        )
        .unwrap();
        let path = items.canonicalize().unwrap();
        c.launch(false);
        for (file, verified) in [
            (c.file.with_file_name("secret.kscript"), false),
            (path, true),
        ] {
            let result = c.request(
                "setBreakpoints",
                json!({"source":{"path":file},"breakpoints":[{"line":2}]}),
            );
            assert_eq!(result["breakpoints"][0]["verified"], verified);
        }
        c.request("configurationDone", json!({}));
        let stack = c.stack("breakpoint");
        assert_eq!(stack[0]["column"], 14);
        let vars = c.locals(&stack[0]);
        assert_eq!(vars[0]["namedVariables"], 1);
        let children = c.request(
            "variables",
            json!({"variablesReference":vars[0]["variablesReference"], "filter":"named"}),
        );
        let names = &children["variables"][0];
        assert_eq!(names["name"], "names");
        assert_eq!(names["indexedVariables"], 2);
        let args = json!({"variablesReference":names["variablesReference"], "filter":"indexed", "start":1,"count":1});
        assert_eq!(
            c.request("variables", args.clone())["variables"],
            json!([{"name":"[1]","type":"string","value":"b","variablesReference":0}])
        );
        c.request("next", json!({"threadId":1}));
        c.stack("step");
        c.send("variables", args, false);
        c.request("continue", json!({"threadId":1}));
        assert_eq!(c.event("output")["output"], "a\n");
        c.exit(0);
    }

    #[test]
    fn loops_reuse_slots_and_breakpoint_changes_apply_to_live_execution() {
        let mut client = Client::start(
            "let x = 9\nfor i in 1..=3 {\n    let x = i + 1\n    echo x\n}\nlet z = 0\necho x\n",
        );
        client.launch(false);
        client.request(
            "setBreakpoints",
            json!({"source":{"path":client.file},"breakpoints":[{"line":4}]}),
        );
        client.send(
            "setBreakpoints",
            json!({"source":{"path":client.file},"breakpoints":[{"line":"wrong"}]}),
            false,
        );
        client.request("configurationDone", json!({}));
        for i in 1..=2 {
            let stack = client.stack("breakpoint");
            let vars = client.locals(&stack[0]);
            assert_eq!(vars.as_array().unwrap().len(), 2);
            assert_eq!(vars[0]["name"], "i");
            assert_eq!(vars[0]["value"], i.to_string());
            assert_eq!(vars[1]["name"], "x");
            assert_eq!(vars[1]["value"], (i + 1).to_string());
            if i == 2 {
                client.request(
                    "setBreakpoints",
                    json!({"source":{"path":client.file},"breakpoints":[{"line":7}]}),
                );
            }
            client.request("continue", json!({"threadId":1}));
            assert_eq!(
                client.event("output")["output"],
                if i == 1 { "2\n" } else { "3\n4\n" }
            );
        }
        let stack = client.stack("breakpoint");
        let vars = client.locals(&stack[0]);
        assert_eq!(vars.as_array().unwrap().len(), 2);
        assert_eq!(vars[0]["name"], "x");
        assert_eq!(vars[0]["value"], "9");
        assert_eq!(vars[1]["name"], "z");
        client.request("disconnect", json!({}));
        assert!(client.child.wait().unwrap().success());
        assert!(client.replies.recv().is_err());
    }

    #[test]
    fn unicode_previews_and_paged_locals_do_not_truncate_program_output() {
        let value = format!("a{}", "🧭".repeat(17_000));
        let mut client = Client::start(&format!("let n = 2\nlet text = '{value}'\necho text\n"));
        client.launch(false);
        client.request(
            "setBreakpoints",
            json!({"source":{"path":client.file},"breakpoints":[{"line":3}]}),
        );
        client.request("configurationDone", json!({}));
        let frames = client.stack("breakpoint");
        let scope = client.request("scopes", json!({"frameId":frames[0]["id"]}));
        let vars = client.request(
            "variables",
            json!({
                "variablesReference":scope["scopes"][0]["variablesReference"],"start":1,"count":1
            }),
        );
        let text = vars["variables"][0]["value"].as_str().unwrap();
        assert!(text.len() <= 512 && text.ends_with('…'));
        client.request("continue", json!({"threadId":1}));
        let first = client.event("output");
        let second = client.event("output");
        let both = format!(
            "{}{}",
            first["output"].as_str().unwrap(),
            second["output"].as_str().unwrap()
        );
        assert_eq!(both, format!("{value}\n"));
        client.exit(0);
    }

    #[test]
    fn launch_and_inspection_reject_bad_requests_without_running_code() {
        let mut client = Client::start("echo missing\n");
        client.send("threads", json!({}), false);
        client.send("launch", json!({"program":"relative.kscript"}), false);
        client.send(
            "launch",
            json!({"program":client.file.with_extension("other")}),
            false,
        );
        let invalid = client.send("launch", json!({"program":client.file}), false);
        assert_eq!(invalid["message"], "KS_NAME");
        fs::write(
            &client.file,
            "echo 'first'\nthrow Unexpected 'Debug failure'\n",
        )
        .unwrap();
        let missing = client.send(
            "launch",
            json!({"program":client.file,"locked":true}),
            false,
        );
        assert_eq!(missing["message"], "KS_LOCK_MISSING");
        client.launch(true);
        let threads = client.request("threads", json!({}));
        assert_eq!(threads["threads"][0]["id"], 1);
        client.send("continue", json!({"threadId":1}), false);
        client.send("stackTrace", json!({"threadId":1}), false);
        client.request("configurationDone", json!({}));
        client.stack("entry");
        client.send("configurationDone", json!({}), false);
        client.send("continue", json!({"threadId":2}), false);
        client.send("variables", json!({"variablesReference":999}), false);
        client.send("evaluate", json!({"expression":"echo 'injected'"}), false);
        client.request("continue", json!({"threadId":1}));
        assert_eq!(client.event("output")["output"], "first\n");
        let error = client.event("output");
        assert_eq!(error["category"], "stderr");
        let told = error["output"].as_str().unwrap();
        assert!(told.contains(":2: KS_THROW"), "{told}");
        assert!(told.contains("Debug failure"), "{told}");
        client.exit(3);
    }

    #[cfg(feature = "host")]
    #[test]
    fn a_program_has_its_settings_and_no_step_shows_a_secret() {
        const SECRET: &str = "zq-made-up-9";
        let mut client = Client::start(
            "import \"acme/settings\" as settings\nsettings App {\n    port: int = 1\n    \
             token: hidden string\n}\nlet port = App.port\nlet token = App.token\n\
             echo [port, token->reveal().length, token]\n",
        );
        let root = client.file.parent().unwrap();
        fs::create_dir(root.join("settings")).unwrap();
        for (file, text) in [
            (
                "settings/index.kscript",
                include_str!("support/stand_ins/settings.kscript").to_owned(),
            ),
            (
                "settings/kscript.json",
                json!({"schemaVersion":1,"name":"acme/settings","kind":"library",
                    "version":"1.0.0","exports":{".":"index.kscript"}})
                .to_string(),
            ),
            (
                "kscript.json",
                json!({"schemaVersion":1,"dependencies":{
                    "acme/settings":{"path":"settings","host":["settings"]}}})
                .to_string(),
            ),
            (".env", format!("PORT=7\nTOKEN={SECRET}\n")),
        ] {
            fs::write(root.join(file), text).unwrap();
        }
        let lock = cli()
            .arg("lock")
            .arg(&client.file)
            .args(["--env", "dev"])
            .output()
            .unwrap();
        assert!(lock.status.success(), "{lock:?}");
        client.launch(true);
        client.request("configurationDone", json!({}));
        let mut frames = client.stack("entry");
        assert_eq!(frames[0]["line"], 2);
        // Every step, also into the library.
        loop {
            for frame in frames.as_array().unwrap().clone() {
                let locals = client.locals(&frame).to_string();
                assert!(!locals.contains(SECRET), "{locals}");
            }
            client.request("stepIn", json!({"threadId":1}));
            let event = client.receive();
            if event["event"] == "output" {
                assert_eq!(event["body"]["output"], "[7, 12, <hidden>]\n");
                break;
            }
            assert_eq!(event["event"], "stopped", "{event}");
            frames = client.request("stackTrace", json!({"threadId":1}))["stackFrames"].take();
        }
    }

    #[cfg(feature = "host")]
    #[test]
    fn launch_never_grants_file_access() {
        let mut client = Client::start("import \"kscript/io\" as io\necho io.readText('secret')\n");
        let root = client.file.parent().unwrap();
        crate::support::needs_released_catalogue!();
        crate::support::adapter("io", &root.join("io"));
        fs::write(
            root.join("kscript.json"),
            r#"{"schemaVersion":1,"dependencies":{"kscript/io":{"path":"io"}}}"#,
        )
        .unwrap();
        let failure = client.send("launch", json!({"program":client.file,"read":root}), false);
        assert_eq!(failure["message"], "KS_DEBUG_HOST");
        client.request("disconnect", json!({}));
    }

    #[test]
    fn malformed_or_oversized_transport_fails_without_protocol_pollution() {
        for bad in [
            "Content-Length: 2\r\n\r\n{}",
            "Content-Length: 1048577\r\n\r\n",
            "Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}",
            "Content-Length: 1\r\n\r\n{",
        ] {
            let mut proc = cli()
                .args(["debug", "--env", "dev"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            proc.stdin
                .take()
                .unwrap()
                .write_all(bad.as_bytes())
                .unwrap();
            let output = proc.wait_with_output().unwrap();
            assert!(
                !output.status.success() && output.stdout.is_empty(),
                "{output:?}"
            );
        }
    }
}
