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
        collections::VecDeque,
        fs,
        io::{BufRead, BufReader, Read, Write},
        path::{Path, PathBuf},
        process::{Child, Stdio},
        sync::{
            atomic::{AtomicU32, Ordering},
            mpsc,
        },
        time::Duration,
    };

    struct Client {
        child: Child,
        replies: mpsc::Receiver<Value>,
        file: PathBuf,
        request_id: u32,
        sequence: u32,
        /// Events that came before a reply that was waited for.
        early: VecDeque<Value>,
    }

    static CLIENTS: AtomicU32 = AtomicU32::new(0);

    impl Drop for Client {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = fs::remove_dir_all(self.file.parent().unwrap());
        }
    }

    impl Client {
        fn start(source: &str) -> Self {
            Self::with(source, |_| {}, &[])
        }

        /// A debugger that a person started in the folder of the program,
        /// with these rights.
        fn with(source: &str, prepare: impl FnOnce(&Path), flags: &[&str]) -> Self {
            let temp = std::env::temp_dir().canonicalize().unwrap();
            // On Windows the canonical form starts with `\\?\`, which an
            // editor does not send.
            let temp = match temp.to_str().and_then(|path| path.strip_prefix(r"\\?\")) {
                Some(plain) => PathBuf::from(plain),
                None => temp,
            };
            let root = temp.join(format!(
                "kscript-dap-{}-{}",
                std::process::id(),
                CLIENTS.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir(&root).unwrap();
            let file = root.join("hello world.kscript");
            fs::write(&file, source).unwrap();
            prepare(&root);
            let place = root.to_str().unwrap();
            let mut child = cli()
                .args(["debug", "--env", "dev"])
                .args(flags.iter().map(|flag| flag.replace("ROOT", place)))
                .current_dir(&root)
                .env("DEBUG_SECRET", "of the person")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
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
                early: VecDeque::new(),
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
            let reply = loop {
                let message = self.receive();
                if message["type"] == "response" {
                    break message;
                }
                self.early.push_back(message);
            };
            assert_eq!(reply["command"], command);
            assert_eq!(reply["request_seq"], self.request_id);
            assert_eq!(reply["success"], success, "{reply}");
            reply
        }

        fn request(&mut self, command: &str, args: Value) -> Value {
            self.send(command, args, true)["body"].take()
        }

        fn event(&mut self, expected: &str) -> Value {
            let event = match self.early.pop_front() {
                Some(event) => event,
                None => self.receive(),
            };
            assert_eq!(event["type"], "event", "{event}");
            assert_eq!(event["event"], expected, "{event}");
            event["body"].clone()
        }

        /// What the program prints, in as many parts as it comes.
        fn prints(&mut self, expected: &str) {
            let mut all = String::new();
            while all.len() < expected.len() {
                let part = self.event("output");
                assert_eq!(part["category"], "stdout", "{part}");
                all += part["output"].as_str().unwrap();
            }
            assert!(all.starts_with(expected), "{all:?} {expected:?}");
            // Prints of one moment may come together.
            let rest = all[expected.len()..].to_owned();
            if !rest.is_empty() {
                let body = json!({"category":"stdout","output":rest});
                self.early
                    .push_front(json!({"type":"event","event":"output","body":body}));
            }
        }

        fn breaks(&mut self, points: Value) -> Vec<Value> {
            let reply = self.request(
                "setBreakpoints",
                json!({"source":{"path":self.file},"breakpoints":points}),
            );
            reply["breakpoints"].as_array().unwrap().clone()
        }

        fn go(&mut self) {
            self.request("configurationDone", json!({}));
        }

        fn on(&mut self) {
            self.request("continue", json!({"threadId":1}));
        }

        fn ask(&mut self, frame: &Value, context: &str, text: &str) -> Value {
            let args = json!({"expression":text,"frameId":frame["id"],"context":context});
            self.request("evaluate", args)
        }

        /// The code that a question is refused with.
        fn refused(&mut self, frame: &Value, context: &str, text: &str) -> String {
            let args = json!({"expression":text,"frameId":frame["id"],"context":context});
            let reply = self.send("evaluate", args, false);
            reply["message"].as_str().unwrap().to_owned()
        }

        fn scope(&mut self, frame: &Value, name: &str) -> Option<Value> {
            let scopes = self.request("scopes", json!({"frameId":frame["id"]}));
            let scopes = scopes["scopes"].as_array().unwrap().clone();
            let id = &scopes.iter().find(|s| s["name"] == name)?["variablesReference"];
            let variables = self.request("variables", json!({"variablesReference":id}));
            Some(variables["variables"].clone())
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
        client.prints("Joan\n");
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
            json!({"source":{"path":client.file},"breakpoints":[{"line":2}]}),
        );
        assert_eq!(breaks["breakpoints"][0]["verified"], true);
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
            client.prints(if i == 1 { "2\n" } else { "3\n4\n" });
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
    fn a_launch_that_asks_for_a_right_gets_the_command_to_type() {
        let mut client = Client::start("echo 1\n");
        let root = client.file.parent().unwrap().to_owned();
        for (right, words) in [
            (json!({"read":root}), "--read"),
            (
                json!({"grants":["--read","my data","--exec","/bin/ls"]}),
                "--read 'my data' --exec /bin/ls",
            ),
            (json!({"readEnv":"TOKEN"}), "--read-env TOKEN"),
            (json!({"listen":"127.0.0.1:0"}), "--listen 127.0.0.1:0"),
            (json!({"serve":true}), "--serve"),
        ] {
            let mut args = right;
            args["program"] = json!(client.file);
            let failure = client.send("launch", args, false);
            assert_eq!(failure["message"], "KS_GRANT");
            let shown = failure["body"]["error"]["variables"]["text"]
                .as_str()
                .unwrap();
            assert!(
                shown.contains(&format!("kscript debug --env dev {words}")),
                "{shown}"
            );
        }
        client.request("disconnect", json!({}));
    }

    /// Gives the program a settings library, these lines of `.env` and a lock.
    #[cfg(feature = "host")]
    fn with_settings(client: &Client, values: String) {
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
            (".env", values),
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
        with_settings(&client, format!("PORT=7\nTOKEN={SECRET}\n"));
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
    fn a_setting_takes_a_value_of_the_launch_only_with_the_right_to_read_it() {
        for (flags, output) in [
            (&["--read-env", "PORT"][..], "[8, launch]\n"),
            (&[], "[7, file]\n"),
        ] {
            let mut client = Client::with(
                "import \"acme/settings\" as settings\nsettings App {\n    port: int\n    \
                 host: string\n}\necho [App.port, App.port == 8 ? \"launch\" : App.host]\n",
                |_| {},
                flags,
            );
            with_settings(&client, "PORT=7\nHOST=file\n".into());
            let launch = json!({"program":client.file,"env":{"PORT":"8","HOST":"no"}});
            client.send("launch", launch, true);
            client.event("initialized");
            client.go();
            client.prints(output);
        }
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

    // Row by row of plans/parity/devtools.md, from here on.

    #[test]
    fn a_breakpoint_on_an_empty_line_moves_to_the_next_statement() {
        let mut client = Client::start(
            "\n// a comment\nlet a = 1\n\nfn f(): int {\n    return 2\n}\nlet b = f()\necho a + b\n// end\n",
        );
        client.launch(false);
        let points = client
            .breaks(json!([{"line":1},{"line":3},{"line":4},{"line":7},{"line":9},{"line":10}]));
        let lines: Vec<_> = points.iter().map(|p| p["line"].as_u64().unwrap()).collect();
        assert_eq!(lines, [3, 3, 6, 8, 9, 10]);
        // Two on one line are one.
        assert_eq!(points[0]["id"], points[1]["id"]);
        assert!(points[..5].iter().all(|p| p["verified"] == true));
        assert_eq!(points[5]["verified"], false);
        assert!(points[5]["message"].is_string());
        client.go();
        for line in [3, 8, 6, 9] {
            assert_eq!(client.stack("breakpoint")[0]["line"], line);
            client.on();
        }
        client.prints("3\n");
        client.exit(0);
    }

    #[test]
    fn locals_and_globals_are_apart() {
        let mut client = Client::start(
            "const LIMIT = 5\nlet total = 9\nvar names = ['a']\nfn add(n: int): int {\n    let next = n + LIMIT\n    return next\n}\nfor i in 0..1 {\n    let inside = add(i)\n    echo inside\n}\n",
        );
        client.launch(false);
        client.breaks(json!([{"line":6},{"line":8},{"line":10}]));
        client.go();
        let named = |values: &Value| -> Vec<String> {
            let values = values.as_array().unwrap().iter();
            values
                .map(|v| v["name"].as_str().unwrap().to_owned())
                .collect()
        };
        let top = client.stack("breakpoint");
        assert_eq!(client.scope(&top[0], "Locals"), None);
        let globals = client.scope(&top[0], "Globals").unwrap();
        assert_eq!(named(&globals), ["LIMIT", "names", "total"]);
        client.on();
        let inner = client.stack("breakpoint");
        assert_eq!(inner[0]["line"], 6);
        let locals = client.scope(&inner[0], "Locals").unwrap();
        assert_eq!(named(&locals), ["n", "next"]);
        let globals = client.scope(&inner[0], "Globals").unwrap();
        assert_eq!(named(&globals), ["LIMIT", "names", "total"]);
        assert_eq!(globals[2]["value"], "9");
        // Its caller stands in the loop.
        let locals = client.scope(&inner[1], "Locals").unwrap();
        assert_eq!(named(&locals), ["i"]);
        client.on();
        let after = client.stack("breakpoint");
        let locals = client.scope(&after[0], "Locals").unwrap();
        assert_eq!(named(&locals), ["i", "inside"]);
        client.on();
        client.prints("5\n");
        client.exit(0);
    }

    const ORDERS: &str = r#"struct Order {
    id: int
    price: money
    note?: string
}
fn save(order: Order): bool => order.id > 0
fn total(orders: list<Order>, limit: int?, name: string?): int {
    var count = 0
    for order in orders {
        count += order.id
    }
    return count
}
let orders: list<Order> = [Order(id: 4, price: GBP2.50), Order(id: 7, price: GBP1.00, note: 'gift')]
echo total(orders, 3, null)
"#;

    #[test]
    fn a_paused_program_answers_what_a_person_asks() {
        let mut client = Client::start(ORDERS);
        client.launch(false);
        client.breaks(json!([{"line":10}]));
        client.go();
        let frames = client.stack("breakpoint");
        let here = frames[0].clone();
        for (text, ty, value) in [
            ("order.id", "int", "4"),
            ("orders[1].note", "string", "gift"),
            ("limit + 1", "int", "4"),
            ("name ?? 'nobody'", "string", "nobody"),
            (
                "orders->map(fn(o) => o.id * 2)->join('-')",
                "string",
                "8-14",
            ),
            ("orders->filter(fn(o) => o.id > 5).length", "int", "1"),
            ("count == 0 and order.id != 7", "bool", "true"),
            ("limit > 2 ? 'many' : 'few'", "string", "many"),
            ("\"{order.id}/{orders.length}\"", "string", "4/2"),
        ] {
            for context in ["watch", "repl"] {
                let answer = client.ask(&here, context, text);
                assert_eq!(answer["result"], value, "{text}");
                assert_eq!(answer["type"], ty, "{text}");
                assert_eq!(answer["variablesReference"], 0);
            }
        }
        // A list opens like a variable.
        let all = client.ask(&here, "watch", "orders");
        assert_eq!(all["indexedVariables"], 2);
        let of = json!({"variablesReference":all["variablesReference"],"filter":"indexed"});
        assert_eq!(
            client.request("variables", of)["variables"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        // Hovering names a value, and asks nothing else.
        assert_eq!(client.ask(&here, "hover", "orders[1].id")["result"], "7");
        client.refused(&here, "hover", "order.id + 1");
        // Another frame has other names.
        client.ask(&frames[1], "watch", "orders[0].id");
        assert_eq!(client.refused(&frames[1], "watch", "count"), "KS_NAME");
        client.request("disconnect", json!({}));
        assert!(client.child.wait().unwrap().success());
    }

    #[test]
    fn nothing_that_acts_is_worked_out_while_paused() {
        let mut client = Client::start(&format!(
            "{ORDERS}let apply = fn(n: int): int => n + 1\nvar items = [1]\nfn run(f: fn(int): int, items: list<int>) {{\n    fn own(n: int): int => n\n    echo items\n}}\nrun(apply, items)\n"
        ));
        client.launch(false);
        client.breaks(json!([{"line":10},{"line":20}]));
        client.go();
        let frames = client.stack("breakpoint");
        for text in [
            "count = 5",
            "count += 1",
            "let x = 1",
            "echo 'injected'",
            "orders->push(order)",
            "throw 'x'",
        ] {
            assert_eq!(
                client.refused(&frames[0], "repl", text),
                "KS_DEBUG_EFFECT",
                "{text}"
            );
        }
        for (text, code) in [
            ("missing", "KS_NAME"),
            ("order.missing", "KS_FIELD"),
            ("order.", "KS_SYNTAX"),
            (&"1 + ".repeat(300), "KS_LIMIT"),
        ] {
            assert_eq!(client.refused(&frames[0], "watch", text), code, "{text}");
        }
        // Loops of an expression end.
        let long = "(0..10000)->map(fn(a) => (0..10000)->map(fn(b) => a * b).length).length";
        client.refused(&frames[0], "repl", long);
        client.on();
        client.stack("breakpoint");
        client.breaks(json!([{"line":20}]));
        client.on();
        client.prints("11\n");
        let frames = client.stack("breakpoint");
        // A function that is a value of the program, and one of its own.
        for text in ["f(1)", "items->map(f)", "own(1)", "items->map(own)"] {
            assert_eq!(
                client.refused(&frames[0], "watch", text),
                "KS_DEBUG_EFFECT",
                "{text}"
            );
        }
        client.on();
        client.prints("[1]\n");
        client.exit(0);
    }

    const FUNCTIONS: &str = r#"struct Login {
    name: string
    key: hidden string
}
fn twice(n: int): int => n * 2
fn deep(n: int): int => n == 0 ? 0 : 1 + deep(n - 1)
fn each(items: list<int>, f: fn(int): int): int {
    var sum = 0
    for item in items { sum += f(item) }
    return sum
}
fn more(items: list<int>): list<int> {
    var own = items
    own->push(9)
    return own
}
fn picky(n: int): int {
    if n > 1 => throw TooMany "{n} is too many"
    return n
}
fn safe(n: int): int => picky(n) catch TooMany => 0
fn who(login: Login): string => login.name
fn right(login: Login): bool => login.key->reveal() == "x"
fn open(loose: any): bool => loose.key == "sesame"
fn tells(loose: any): int => loose.key.length
fn quiet(): string {
    let pin: hidden string = "sesame"
    return pin->reveal()
}
fn loud(n: int): int {
    echo n
    return n
}
fn calls(n: int): int => loud(n) + 1
fn makes(items: list<int>): list<int> => items->map(loud)
fn endless(): int {
    var n = 0
    while true { n = 1 - n }
    return n
}
fn huge(): int {
    var all = [""]
    var text = "x"->repeat(1000000)
    for i in 0..5000 { all->push(text + "{i}") }
    return all.length
}
fn slow(): int {
    var n = 0
    let text = "x"->repeat(1000000)
    for i in 0..9000 { n += text->replace("x", "y")->replace("y", "z").length }
    return n
}
let items = [1, 2, 3]
let login = Login(name: 'Joan', key: 'sesame')
let kept = fn(n: int): int => n + 1
echo items
echo "end"
"#;

    /// 14-047: what a person types also calls a function value of the program
    /// and a function written inside the paused one. They still only read.
    #[test]
    fn a_typed_question_calls_function_values_and_inner_functions() {
        const SOURCE: &str = r#"fn each(items: list<int>, f: fn(int): int): int {
    var sum = 0
    let base = 10
    fn plus(n: int): int => n + base
    for item in items { sum += f(plus(item)) }
    return sum
}
let step = 1
let kept = fn(n: int): int => n + step
fn say(n: int): int {
    echo n
    return n
}
let noisy = fn(n: int): int => say(n)
let items = [1, 2, 3]
echo each(items, fn(n) => n)
echo "end"
"#;
        let mut client = Client::start(SOURCE);
        client.launch(false);
        let line = 1 + SOURCE[..SOURCE.find("    for item").unwrap()]
            .matches('\n')
            .count();
        client.breaks(json!([{"line":line}]));
        client.go();
        let here = client.stack("breakpoint")[0].clone();
        assert_eq!(client.ask(&here, "repl", "f(5)")["result"], "5");
        assert_eq!(
            client.ask(&here, "repl", "plus(1) + f(plus(2))")["result"],
            "23"
        );
        // A watch and a hover run by themselves.
        for text in ["f(5)", "plus(1)"] {
            assert_eq!(
                client.refused(&here, "watch", text),
                "KS_DEBUG_EFFECT",
                "{text}"
            );
        }
        client.on();
        client.prints("36\n");
        client.prints("end\n");
        client.exit(0);
    }

    #[test]
    fn a_function_value_that_acts_is_not_called() {
        const SOURCE: &str = r#"fn say(n: int): int {
    echo n
    return n
}
let noisy = fn(n: int): int => say(n)
let calm = fn(n: int): int => n + 1
echo "here"
"#;
        let mut client = Client::start(SOURCE);
        client.launch(false);
        client.breaks(json!([{"line":7}]));
        client.go();
        let here = client.stack("breakpoint")[0].clone();
        assert_eq!(client.ask(&here, "repl", "calm(1)")["result"], "2");
        assert_eq!(client.refused(&here, "repl", "noisy(1)"), "KS_DEBUG_EFFECT");
        client.on();
        client.prints("here\n");
        client.exit(0);
    }

    /// Function values that a map holds are checked while they run too.
    #[test]
    fn a_function_value_in_a_map_that_acts_is_not_called() {
        const SOURCE: &str = r#"fn say(n: int): int {
    echo n
    return n
}
modifier cache on fn(..): int {
    let kept = slot.get(call.key)
    if kept != null { return kept }
    let value = next()
    slot.put(call.key, value, 1h)
    return value
}
fn kept(n: int): int->cache() => n
struct Login { key: hidden string }
let login = Login(key: "sesame")
let held = {say: fn(n: int): int => say(n), kept: fn(n: int): int => kept(n), fail: fn(n: int): int => throw Unexpected "no", peek: fn(n: int): int => login.key->reveal().length}
echo "here"
"#;
        let mut client = Client::start(SOURCE);
        client.launch(false);
        client.breaks(json!([{"line":16}]));
        client.go();
        let here = client.stack("breakpoint")[0].clone();
        assert_eq!(
            client.refused(&here, "repl", "held.peek(1)"),
            "KS_DEBUG_HIDDEN"
        );
        for text in ["held.say(1)", "held.kept(1)"] {
            assert_eq!(
                client.refused(&here, "repl", text),
                "KS_DEBUG_EFFECT",
                "{text}"
            );
        }
        assert_eq!(
            client.refused(&here, "repl", "held.fail(1)"),
            "KS_DEBUG_EFFECT"
        );
        client.on();
        client.prints("here\n");
        client.exit(0);
    }

    /// An inner function of the same name in a function above is not taken for
    /// the paused one.
    #[test]
    fn an_inner_function_is_the_paused_functions_own() {
        const SOURCE: &str = r#"fn first(): int {
    fn plus(n: int): int => n + 1
    return plus(0)
}
let second = fn(): int {
    fn plus(n: int): int => n + 2
    return plus(0)
}
echo first() + second()
"#;
        let mut client = Client::start(SOURCE);
        client.launch(false);
        client.breaks(json!([{"line":7}]));
        client.go();
        let here = client.stack("breakpoint")[0].clone();
        assert_eq!(client.ask(&here, "repl", "plus(0)")["result"], "2");
        client.on();
        client.prints("3\n");
        client.exit(0);
    }

    /// A function that only reads gives its value, and nothing of the program
    /// is different after it.
    #[test]
    fn a_function_that_only_reads_is_called_while_paused() {
        let mut client = Client::start(FUNCTIONS);
        client.launch(false);
        let line = 1 + FUNCTIONS[..FUNCTIONS.find("echo items").unwrap()]
            .matches('\n')
            .count();
        let points = client.breaks(json!([
            {"line":line,"condition":"twice(items.length) == 6"},
            {"line":line + 1,"logMessage":"{twice(4)} for {who(login)}"},
        ]));
        assert_eq!(points[0]["verified"], true, "{points:?}");
        assert_eq!(points[1]["verified"], true, "{points:?}");
        client.go();
        let here = client.stack("breakpoint")[0].clone();
        for (text, value) in [
            ("twice(4)", "8"),
            ("items->map(twice)->join('-')", "2-4-6"),
            ("items->map(fn(n) => twice(n) + 1)->join('-')", "3-5-7"),
            ("each(items, twice)", "12"),
            ("each(items, fn(n) => n + items.length)", "15"),
            ("deep(40)", "40"),
            ("more(items)->join('-')", "1-2-3-9"),
            ("items->join('-')", "1-2-3"),
            ("safe(5)", "0"),
            ("who(login)", "Joan"),
        ] {
            assert_eq!(client.ask(&here, "repl", text)["result"], value, "{text}");
        }
        for (text, code) in [
            // One that acts, or calls or hands on one that does.
            ("loud(1)", "KS_DEBUG_EFFECT"),
            ("calls(1)", "KS_DEBUG_EFFECT"),
            ("makes(items)", "KS_DEBUG_EFFECT"),
            ("items->map(loud)", "KS_DEBUG_EFFECT"),
            ("each(items, loud)", "KS_DEBUG_EFFECT"),
            ("items.length > 9 ? loud(1) : 0", "KS_DEBUG_EFFECT"),
            // A function that the running program made.
            ("kept(1)", "KS_DEBUG_EFFECT"),
            ("each(items, kept)", "KS_DEBUG_EFFECT"),
            // Hidden values, also inside the function.
            ("right(login)", "KS_DEBUG_HIDDEN"),
            ("open(login)", "KS_DEBUG_HIDDEN"),
            ("tells(login)", "KS_DEBUG_HIDDEN"),
            ("quiet()", "KS_DEBUG_HIDDEN"),
            // It ends, whatever the function does.
            ("endless()", "KS_STEP_LIMIT"),
            ("huge()", "KS_MEMORY"),
            ("slow()", "KS_STEP_LIMIT"),
            ("deep(2000)", "KS_RESOURCE_LIMIT"),
            ("picky(3)", "KS_THROW"),
        ] {
            assert_eq!(client.refused(&here, "watch", text), code, "{text}");
        }
        assert_eq!(client.ask(&here, "watch", "twice(5)")["result"], "10");
        client.on();
        client.prints("[1, 2, 3]\n");
        assert_eq!(client.event("output")["output"], "8 for Joan\n");
        client.prints("end\n");
        client.exit(0);
    }

    #[test]
    fn a_hidden_value_stays_hidden_everywhere() {
        let mut client = Client::start(
            "struct Login {\n    name: string\n    key: hidden string\n}\nfn open(login: Login, pin: hidden int, loose: any): string {\n    return login.name\n}\nlet login = Login(name: 'Joan', key: 'sesame')\necho open(login, 1234, {deep: login})\n",
        );
        client.launch(false);
        let points = client.breaks(json!([
            {"line":6,"logMessage":"{login.name} has {login.key} and {pin}"},
            {"line":6,"condition":"pin == 1234"},
        ]));
        assert_eq!(points[0]["verified"], true);
        assert_eq!(points[1]["verified"], false);
        client.breaks(json!([
            {"line":6,"logMessage":"{login.name} has {login.key} and {pin}"},
            {"line":6},
        ]));
        client.go();
        let log = client.event("output");
        assert_eq!(log["output"], "Joan has <hidden> and <hidden>\n");
        let frames = client.stack("breakpoint");
        let locals = client.scope(&frames[0], "Locals").unwrap();
        assert!(!locals.to_string().contains("1234"), "{locals}");
        for text in ["pin", "login.key"] {
            for context in ["hover", "watch", "repl"] {
                let answer = client.ask(&frames[0], context, text);
                assert_eq!(answer["result"], "<hidden>");
            }
        }
        for text in [
            "pin == 1234",
            "pin > 1000",
            "login.key.length",
            "login.key->reveal()",
            "\"{login.key}\"",
            "[pin]->contains(1234)",
            "loose.deep.key == 'sesame'",
            "loose.deep.key.length",
            "loose.deep.key->reveal()",
            "loose.deep.key->startsWith('s')",
            "[loose.deep.key]->contains('sesame')",
            "loose == {deep: {name: 'Joan', key: 'sesame'}}",
            "[login]->map(fn(l) => l.key == 'sesame')",
            "loose->withHidden()->toJson()",
        ] {
            let code = client.refused(&frames[0], "repl", text);
            assert_eq!(code, "KS_DEBUG_HIDDEN", "{text}");
        }
        client.on();
        client.prints("Joan\n");
        client.exit(0);
    }

    #[test]
    fn bytes_and_a_form_show_what_they_are() {
        let mut client = Client::start(
            "struct Photo {\n    name: string\n    data: bytes\n}\nstruct Signup {\n    email: email\n    age: int\n    password: hidden string\n}\nfn save(photo: Photo, form: Signup, all: list<bytes>): int {\n    return photo.data.length\n}\nlet data = 'abc'->toBytes()\nlet form = Signup.fromForm({email: 'a@example.test', age: '30', password: 'sesame'})\necho save(Photo(name: 'cat', data: data), form, [data, data])\n",
        );
        client.launch(false);
        let points = client.breaks(json!([
            {"line":11,"logMessage":"{photo.data} {photo} {all} {form}"},
            {"line":11},
        ]));
        assert_eq!(points[0]["verified"], true, "{points:?}");
        client.go();
        let log = client.event("output");
        let log = log["output"].as_str().unwrap();
        assert!(log.starts_with("bytes (3) {"), "{log}");
        assert_eq!(log.matches("bytes (3)").count(), 4, "{log}");
        assert!(log.contains("cat") && log.contains("30") && log.contains("<hidden>"));
        assert!(!log.contains("sesame"), "{log}");
        let here = client.stack("breakpoint")[0].clone();
        for (text, ty, value) in [
            ("photo.data", "bytes", "bytes (3)"),
            ("photo.data.length", "int", "3"),
            ("photo.data->slice(0, 1)", "bytes", "bytes (1)"),
            ("photo.data == all[0]", "bool", "true"),
            ("all[1]->utf8Text()", "string", "abc"),
            ("form.age", "int", "30"),
            ("form.password", "string", "<hidden>"),
        ] {
            let answer = client.ask(&here, "watch", text);
            assert_eq!(answer["result"], value, "{text}");
            if text != "form.password" {
                assert_eq!(answer["type"], ty, "{text}");
            }
        }
        // As in the program itself, bytes are no text.
        assert_eq!(
            client.refused(&here, "watch", "'x' + photo.data"),
            "KS_TYPE"
        );
        let all = client.ask(&here, "watch", "all");
        let of = json!({"variablesReference":all["variablesReference"]});
        let inside = client.request("variables", of);
        assert_eq!(inside["variables"][1]["value"], "bytes (3)");
        client.on();
        client.prints("3\n");
        client.exit(0);
    }

    #[test]
    fn conditions_and_hit_counts_choose_when_to_stop() {
        let source = "var sum = 0\nfor i in 1..=12 {\n    sum += i\n}\necho sum\n";
        // The values of `i` it stops at.
        for (point, stops) in [
            (json!({"condition":"i % 5 == 0"}), vec![5, 10]),
            (json!({"condition":"sum > 60"}), vec![12]),
            (json!({"hitCondition":"11"}), vec![11, 12]),
            (json!({"hitCondition":">= 11"}), vec![11, 12]),
            (json!({"hitCondition":"== 3"}), vec![3]),
            (json!({"hitCondition":"> 10"}), vec![11, 12]),
            (json!({"hitCondition":"%6"}), vec![6, 12]),
            // Counted only when the condition holds.
            (
                json!({"condition":"i % 2 == 0","hitCondition":"== 3"}),
                vec![6],
            ),
        ] {
            let mut client = Client::start(source);
            client.launch(false);
            let mut asked = point.clone();
            asked["line"] = json!(3);
            let set = client.breaks(json!([asked]));
            assert_eq!(set[0]["verified"], true, "{point}");
            client.go();
            for i in &stops {
                let frames = client.stack("breakpoint");
                assert_eq!(
                    client.ask(&frames[0], "watch", "i")["result"],
                    i.to_string(),
                    "{point}"
                );
                // Setting it again counts on.
                assert_eq!(client.breaks(json!([asked]))[0]["id"], set[0]["id"]);
                client.on();
            }
            client.prints("78\n");
            client.exit(0);
        }
    }

    #[test]
    fn a_condition_that_cannot_be_asked_says_why() {
        let mut client = Client::start(
            "fn each(n: int, loose: any): int {\n    return n\n}\necho each(1, {a: 'x'})\nfn loud(n: int): int {\n    echo n\n    return n\n}\n",
        );
        client.launch(false);
        for point in [
            json!({"condition":"n +"}),
            json!({"condition":"missing == 1"}),
            json!({"condition":"n"}),
            json!({"condition":"loud(n) == 1"}),
            json!({"hitCondition":"< 5"}),
            json!({"hitCondition":"0"}),
            json!({"hitCondition":"often"}),
            json!({"logMessage":"n is {missing}"}),
            json!({"logMessage":"n is {n"}),
        ] {
            let mut asked = point.clone();
            asked["line"] = json!(2);
            let set = client.breaks(json!([asked]));
            assert_eq!(set[0]["verified"], false, "{point}");
            assert!(set[0]["message"].is_string(), "{point}");
        }
        // Only running tells that this is no number.
        let set = client.breaks(json!([{"line":2,"condition":"loose.a > 3"}]));
        assert_eq!(set[0]["verified"], true);
        client.go();
        assert_eq!(client.event("output")["category"], "console");
        let stop = client.event("stopped");
        assert_eq!(stop["reason"], "breakpoint");
        assert!(stop["text"].as_str().unwrap().contains("KS_"), "{stop}");
        client.on();
        client.prints("1\n");
        client.exit(0);
    }

    #[test]
    fn log_points_write_and_never_stop() {
        let mut client = Client::start(
            "for i in 1..=4 {\n    let user = {name: \"n{i}\"}\n    echo i\n}\necho 'end'\n",
        );
        client.launch(false);
        let set = client.breaks(json!([
            {"line":3,"logMessage":"at {i}: {user.name} { {a: i}.a }","condition":"i > 2"},
        ]));
        assert_eq!(set[0]["verified"], true, "{set:?}");
        client.go();
        client.prints("1\n2\n");
        for i in 3..=4 {
            let log = client.event("output");
            assert_eq!(log["category"], "console");
            assert_eq!(log["output"], format!("at {i}: n{i} {i}\n"));
            assert_eq!(log["line"], 3);
            assert_eq!(log["source"]["path"], json!(client.file));
            client.prints(&format!("{i}\n"));
        }
        client.prints("end\n");
        client.exit(0);
    }

    #[test]
    fn log_points_end_after_a_megabyte() {
        let mut client = Client::start("for i in 0..600 {\n    let a = i\n}\necho 'end'\n");
        client.launch(false);
        let text = "x".repeat(6000);
        client.breaks(json!([{"line":2,"logMessage":text}]));
        client.go();
        let mut logged = 0;
        loop {
            let part = client.event("output");
            if part["category"] == "stdout" {
                break;
            }
            let length = part["output"].as_str().unwrap().len();
            assert!(length <= 4097, "{length}");
            logged += length;
        }
        assert!((1_000_000..1 << 20).contains(&logged), "{logged}");
        client.exit(0);
    }

    #[test]
    fn thrown_errors_pause_where_they_are_thrown() {
        let source = "fn check(n: int): int {\n    if n > 2 {\n        throw TooMany \"{n} is too many\"\n    }\n    return n\n}\nfn safe(n: int): int => check(n) catch TooMany => 0\necho safe(3)\ntry {\n    let c = check(4)\n} catch Other as e {\n    echo 'no'\n} finally {\n    echo 'cleaned'\n}\n";
        for (filters, stops) in [
            (json!([]), vec![]),
            (json!(["uncaught"]), vec![("unhandled", "4")]),
            (json!(["thrown"]), vec![("always", "3"), ("unhandled", "4")]),
        ] {
            let mut client = Client::start(source);
            client.launch(false);
            client.send("setExceptionBreakpoints", json!({"filters":["all"]}), false);
            client.request("setExceptionBreakpoints", json!({"filters":filters}));
            client.go();
            let caught = stops.len() == 2;
            for (mode, n) in stops {
                if n == "4" {
                    client.prints("0\n");
                }
                let frames = client.stack("exception");
                assert_eq!(frames[0]["line"], 3);
                assert_eq!(frames[0]["name"], "check");
                assert_eq!(client.ask(&frames[0], "hover", "n")["result"], n);
                let info = client.request("exceptionInfo", json!({"threadId":1}));
                assert_eq!(info["breakMode"], mode);
                assert_eq!(info["exceptionId"], "KS_THROW");
                let message = info["details"]["message"].as_str().unwrap();
                assert!(message.contains(&format!("{n} is too many")), "{message}");
                client.on();
            }
            client.prints(match (&filters, caught) {
                (f, _) if *f == json!([]) => "0\ncleaned\n",
                _ => "cleaned\n",
            });
            let error = client.event("output");
            assert_eq!(error["category"], "stderr");
            client.exit(3);
        }
    }

    #[test]
    fn a_mistake_in_a_value_counts_as_caught_only_where_its_name_is() {
        for (handler, stops) in [
            ("let n = [1, 2][9 + 0] catch Index => 0\necho n", false),
            (
                "try {\n    echo [1, 2][9 + 0]\n} catch {\n    echo 0\n}",
                true,
            ),
            (
                "try {\n    echo [1, 2][9 + 0]\n} catch Key {\n    echo 0\n}",
                true,
            ),
        ] {
            let mut client = Client::start(&format!("{handler}\n"));
            client.launch(false);
            client.request("setExceptionBreakpoints", json!({"filters":["uncaught"]}));
            client.go();
            if stops {
                client.stack("exception");
                let info = client.request("exceptionInfo", json!({"threadId":1}));
                assert_eq!(info["breakMode"], "unhandled", "{handler}");
                assert_eq!(info["exceptionId"], "KS_INDEX", "{handler}");
                client.on();
                client.event("output");
                client.exit(3);
            } else {
                client.prints("0\n");
                client.exit(0);
            }
        }
    }

    #[test]
    fn a_failure_of_the_language_pauses_with_its_help() {
        for (failing, code) in [
            ("n * 9223372036854775807", "KS_OVERFLOW"),
            ("[1, 2][n]", "KS_INDEX"),
            ("n / (n - 5)", "KS_DIV_ZERO"),
        ] {
            let mut client = Client::start(&format!(
                "fn f(n: int): any {{\n    let before = n\n    return {failing}\n}}\necho f(5)\n"
            ));
            client.launch(false);
            client.request("setExceptionBreakpoints", json!({"filters":["uncaught"]}));
            client.go();
            let frames = client.stack("exception");
            assert_eq!(frames[0]["line"], 3, "{code}");
            assert_eq!(frames[1]["line"], 5);
            assert_eq!(client.ask(&frames[0], "watch", "before + 1")["result"], "6");
            let info = client.request("exceptionInfo", json!({"threadId":1}));
            assert_eq!(info["exceptionId"], code);
            assert!(info["description"].is_string());
            client.on();
            assert_eq!(client.event("output")["category"], "stderr");
            client.exit(3);
        }
    }

    #[test]
    fn each_entry_of_a_parallel_block_pauses() {
        let mut client = Client::start(
            "fn work(n: int): int {\n    let m = n * 2\n    return m\n}\nlet r = parallel { a: work(1), b: work(2) }\necho r.a + r.b\n",
        );
        client.launch(false);
        client.breaks(json!([{"line":3}]));
        client.go();
        for m in ["2", "4"] {
            let frames = client.stack("breakpoint");
            assert_eq!(client.ask(&frames[0], "watch", "m")["result"], m);
            client.on();
        }
        client.prints("6\n");
        client.exit(0);
    }

    #[test]
    fn a_running_script_pauses_and_takes_new_breakpoints() {
        let mut client = Client::start(
            "var n = 0\nvar on = true\nwhile on {\n    n = n + 1\n    if n < 0 { on = false } else if n == 1 { echo 'loops' }\n}\necho n\n",
        );
        client.launch(false);
        client.go();
        // A pause asked for before this could stop on a line before the loop.
        client.prints("loops\n");
        client.request("threads", json!({}));
        client.send("stackTrace", json!({"threadId":1}), false);
        client.request("pause", json!({"threadId":1}));
        let frames = client.stack("pause");
        assert!((3..=5).contains(&frames[0]["line"].as_u64().unwrap()));
        client.on();
        // While it runs.
        assert_eq!(client.breaks(json!([{"line":5}]))[0]["verified"], true);
        assert_eq!(client.stack("breakpoint")[0]["line"], 5);
        client.breaks(json!([]));
        client.on();
        client.request("terminate", json!({}));
        client.event("terminated");
        client.request("disconnect", json!({}));
        assert!(client.child.wait().unwrap().success());
    }

    #[test]
    fn a_loop_without_statements_pauses_and_a_client_that_leaves_ends_it() {
        let mut client = Client::start(
            "fn spin(n: int): int {\n    for i in 0..n { }\n    return n\n}\nfor i in 0..1000 { for j in 0..1000 { let r = spin(1000000000) } }\n",
        );
        client.launch(false);
        client.go();
        // The first pause can come before the first call.
        let inside = (0..100).any(|_| {
            client.request("pause", json!({"threadId":1}));
            let frames = client.stack("pause");
            client.on();
            frames[0]["name"] == "spin"
        });
        assert!(inside);
        drop(client.child.stdin.take());
        assert!(client.child.wait().unwrap().success());
    }

    /// The program fills the way to the editor, and nothing takes it.
    #[test]
    fn an_editor_that_stopped_reading_leaves_no_program_behind() {
        let file =
            std::env::temp_dir().join(format!("kscript-dap-deaf-{}.kscript", std::process::id()));
        for source in [
            "while true { echo \"a line that nobody reads\" }\n",
            // It ends by itself, with its last words still to be told.
            "for i in 1..5000 { echo \"a line that nobody reads\" }\n",
        ] {
            fs::write(&file, source).unwrap();
            for leaves in [None, Some("disconnect"), Some("terminate")] {
                let mut child = cli()
                    .args(["debug", "--env", "dev"])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .spawn()
                    .unwrap();
                let mut input = child.stdin.take().unwrap();
                let mut send = |id: u32, command: &str, args: Value| {
                    let body =
                        json!({"type":"request","seq":id,"command":command,"arguments":args})
                            .to_string();
                    write!(input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
                };
                send(1, "initialize", json!({"adapterID":"kscript"}));
                send(2, "launch", json!({"program":file}));
                send(3, "configurationDone", json!({}));
                std::thread::sleep(Duration::from_secs(2));
                if let Some(command) = leaves {
                    send(4, command, json!({}));
                }
                if leaves != Some("disconnect") {
                    drop(input);
                }
                let mut left = None;
                for _ in 0..200 {
                    left = child.try_wait().unwrap();
                    if left.is_some() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                let _ = child.kill();
                let _ = child.wait();
                assert!(
                    left.is_some_and(|status| status.success()),
                    "{leaves:?} {left:?}"
                );
            }
        }
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_launch_names_only_what_the_adapter_was_given() {
        let mut client = Client::start("echo 1\n");
        let folder = client.file.parent().unwrap().to_owned();
        for wrong in [
            json!({"cwd":folder.parent().unwrap()}),
            json!({"cwd":folder.join("missing")}),
            json!({"environment":"local"}),
            json!({"environment":"prod"}),
            json!({"env":{"KSCRIPT_ENV":"prod"}}),
            json!({"env":{"lower":"x"}}),
            json!({"env":{"BIG":"x".repeat(4097)}}),
            json!({"env":{"NUMBER":3}}),
            json!({"env":(0..65).map(|i| (format!("N{i}"), json!("x"))).collect::<serde_json::Map<_, _>>()}),
        ] {
            let mut args = wrong.clone();
            args["program"] = json!(client.file);
            assert_eq!(
                client.send("launch", args, false)["message"],
                "KS_USAGE",
                "{wrong}"
            );
        }
        client.request(
            "launch",
            json!({"program":client.file,"cwd":folder,"environment":"dev","env":{"NAME":"x"}}),
        );
        client.event("initialized");
        client.go();
        client.prints("1\n");
        client.exit(0);
    }

    #[test]
    fn the_command_line_refuses_what_no_debugger_gives() {
        for flags in [
            &["--listen-public", "0.0.0.0:0"][..],
            &["--port", "0", "--workers", "2"],
            &["--read", "missing-folder"],
            &["--deploy", "x"],
            &["extra.kscript"],
        ] {
            let out = cli()
                .args(["debug", "--env", "dev", "--json"])
                .args(flags)
                .output()
                .unwrap();
            assert!(!out.status.success(), "{flags:?}");
        }
    }

    #[cfg(feature = "host")]
    mod host {
        use super::*;
        use std::net::{SocketAddr, TcpStream};

        const LIBRARY: &str = r#"
export fn text(name: string): string => hostRead(name)
export fn given(): string? => hostEnv("GIVEN")
export fn gone(): string? => hostEnv("GONE")
export fn own(): string? => hostEnv("DEBUG_SECRET")
export fn secret(): string? => hostEnv("SECRET")
export fn ask(fields: list<string>): any => hostService(fields)
export fn head(): string => hostReceive("\r\n\r\n")
export fn answer(text: string): bool => hostSend("HTTP/1.1 200 OK\r\nContent-Length: {hostByteLength(text)}\r\nConnection: close\r\n\r\n" + text)
"#;

        /// A program with a library that may do what `grants` name.
        /// `ROOT` in a flag is the folder of the program.
        fn program(
            grants: &[&str],
            main: &str,
            prepare: impl FnOnce(&Path),
            flags: &[&str],
        ) -> Client {
            let set = |root: &Path| {
                fs::create_dir(root.join("lib")).unwrap();
                fs::create_dir(root.join("data")).unwrap();
                fs::write(root.join("data/note.txt"), "from the file").unwrap();
                fs::write(
                    root.join("lib/kscript.json"),
                    r#"{"schemaVersion":1,"name":"acme/lib","kind":"library","version":"1.0.0",
                    "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
                )
                .unwrap();
                fs::write(root.join("lib/index.kscript"), LIBRARY).unwrap();
                let manifest = json!({"schemaVersion":1,"dependencies":{
                    "acme/lib":{"path":"lib","host":grants}}});
                fs::write(root.join("kscript.json"), manifest.to_string()).unwrap();
                prepare(root);
            };
            let mut client =
                Client::with(&format!("import \"acme/lib\" as lib\n{main}"), set, flags);
            let locked = cli()
                .arg("lock")
                .arg(&client.file)
                .args(["--env", "dev"])
                .output()
                .unwrap();
            assert!(locked.status.success(), "{locked:?}");
            client.request(
                "launch",
                json!({"program":client.file,"env":{
                "GIVEN":"by the launch","SECRET":"never read","GONE":null}}),
            );
            client.event("initialized");
            client.request("setExceptionBreakpoints", json!({"filters":["uncaught"]}));
            client
        }

        const ALL: [&str; 7] = [
            "read",
            "service",
            "listen",
            "env:GIVEN",
            "env:GONE",
            "env:SECRET",
            "env:DEBUG_SECRET",
        ];

        #[test]
        fn a_program_with_a_file_right_reads_it() {
            // The second line holds functions that read, one of them in a
            // later entry of `parallel`.
            let main = "let note = lib.text('note.txt')\nlet held = {read: fn(): string => lib.text('note.txt'), both: fn(): any => parallel { a: 1, b: lib.text('note.txt') }}\necho note\n";
            let mut client = program(&ALL, main, |_| {}, &["--read", "data"]);
            client.breaks(json!([{"line":4,"condition":"note->startsWith('from')"}]));
            client.go();
            let frames = client.stack("breakpoint");
            assert_eq!(
                client.ask(&frames[0], "hover", "note")["result"],
                "from the file"
            );
            // The right is the program's, and not of what a person types.
            for text in [
                "lib.text('note.txt')",
                "hostRead('note.txt')",
                "held.read()",
                "held.both()",
            ] {
                let code = client.refused(&frames[0], "repl", text);
                assert!(
                    ["KS_DEBUG_EFFECT", "KS_CALL"].contains(&&*code),
                    "{text}: {code}"
                );
            }
            client.on();
            client.prints("from the file\n");
            client.exit(0);
        }

        #[test]
        fn a_missing_right_pauses_at_the_call_and_names_the_flag() {
            let main = "echo 'start'\necho lib.text('note.txt')\n";
            let mut client = program(&ALL, main, |_| {}, &[]);
            client.go();
            client.prints("start\n");
            let frames = client.stack("exception");
            assert_eq!(frames[1]["line"], 3);
            let info = client.request("exceptionInfo", json!({"threadId":1}));
            assert_eq!(info["exceptionId"], "KS_GRANT");
            assert!(
                info["details"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("--read")
            );
            client.on();
            client.event("output");
            client.exit(3);
        }

        #[test]
        fn variables_of_a_launch_need_the_right_to_be_read() {
            let main =
                "echo lib.given()\necho lib.gone() ?? 'none'\necho lib.own()\necho lib.secret()\n";
            let flags = [
                "--read-env",
                "GIVEN",
                "--read-env",
                "GONE",
                "--read-env",
                "DEBUG_SECRET",
            ];
            let mut client = program(&ALL, main, |_| {}, &flags);
            client.go();
            client.prints("by the launch\nnone\nof the person\n");
            client.stack("exception");
            let info = client.request("exceptionInfo", json!({"threadId":1}));
            assert_eq!(info["exceptionId"], "KS_GRANT");
            client.on();
            client.event("output");
            client.exit(3);
        }

        /// It answers with the names of the variables it has.
        const PROVIDER: &str = r#"
use std::io::{Read, Write};
fn main() {
    let mut input = std::io::stdin();
    let mut size = [0; 4];
    while input.read_exact(&mut size).is_ok() {
        let mut frame = vec![0; u32::from_le_bytes(size) as usize];
        input.read_exact(&mut frame).unwrap();
        let names: Vec<_> = std::env::vars().map(|(name, _)| name).collect();
        // No failure, then the values.
        let mut reply = 0u32.to_le_bytes().to_vec();
        for name in names {
            reply.extend((name.len() as u32).to_le_bytes());
            reply.extend(name.as_bytes());
        }
        let mut output = std::io::stdout();
        output.write_all(&(reply.len() as u32).to_le_bytes()).unwrap();
        output.write_all(&reply).unwrap();
        output.flush().unwrap();
    }
}
"#;

        #[test]
        fn a_program_with_a_service_calls_it_and_gives_it_no_variables() {
            let provider = format!("data/provider{}", std::env::consts::EXE_SUFFIX);
            let build = |root: &Path| {
                fs::write(root.join("provider.rs"), PROVIDER).unwrap();
                let built = Command::new("rustc")
                    .current_dir(root)
                    .args(["--edition=2024", "provider.rs", "-o", &provider])
                    .output()
                    .unwrap();
                assert!(built.status.success(), "{built:?}");
            };
            let main =
                "let first = lib.ask(['names'])\nlet second = lib.ask(['names'])\necho 'done'\n";
            let mut client = program(
                &ALL,
                main,
                build,
                &["--service", &format!("ROOT/{provider}")],
            );
            client.breaks(json!([{"line":3},{"line":4}]));
            client.go();
            let frames = client.stack("breakpoint");
            // The one name tells a provider what its standard input carries.
            let names = client.ask(&frames[0], "watch", "first.values->join(',')");
            assert_eq!(names["result"], "KSCRIPT_STDIN");
            client.on();
            client.stack("breakpoint");
            client.on();
            client.prints("done\n");
            client.exit(0);
        }

        const PAGES: &str = "fn page(path: string): string {\n    let text = \"<h1>{path}</h1>\"\n    if path == '/broken' { throw \"no {path}\" }\n    return text\n}\nlet head = lib.head()\nlib.answer(page(head->after(' ')->before(' ')))\n";

        /// Where the program listens, from what it tells.
        fn address(client: &mut Client) -> SocketAddr {
            let mut told = String::new();
            while !told.contains("Serving") {
                let part = client.event("output");
                assert_eq!(part["category"], "console");
                told += part["output"].as_str().unwrap();
            }
            let at = told.split_once("LISTENING ").unwrap().1;
            at.lines().next().unwrap().parse().unwrap()
        }

        fn get(at: SocketAddr, path: &str) -> std::thread::JoinHandle<String> {
            let path = path.to_owned();
            std::thread::spawn(move || {
                let mut stream = TcpStream::connect(at).unwrap();
                write!(stream, "GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
                let mut reply = String::new();
                stream.read_to_string(&mut reply).unwrap();
                reply
            })
        }

        #[test]
        fn a_web_request_waits_while_its_page_is_paused() {
            let mut client = program(&ALL, PAGES, |_| {}, &["--listen", "127.0.0.1:0"]);
            client.breaks(json!([{"line":4}]));
            client.go();
            let at = address(&mut client);
            let reply = get(at, "/shop");
            let frames = client.stack("breakpoint");
            assert_eq!(frames[0]["name"], "page");
            assert_eq!(client.ask(&frames[0], "watch", "path")["result"], "/shop");
            // Longer than a request may take, which is five seconds.
            std::thread::sleep(Duration::from_secs(6));
            client.request("next", json!({"threadId":1}));
            let step = client.stack("step");
            assert_eq!(
                client.ask(&step[0], "watch", "text")["result"],
                "<h1>/shop</h1>"
            );
            assert!(!reply.is_finished());
            client.breaks(json!([]));
            client.on();
            let reply = reply.join().unwrap();
            assert!(
                reply.starts_with("HTTP/1.1 200") && reply.ends_with("<h1>/shop</h1>"),
                "{reply}"
            );
            // It serves the next one, and an error pauses where it is thrown.
            let other = get(at, "/other").join().unwrap();
            assert!(other.ends_with("/other</h1>"), "{other}");
            let broken = get(at, "/broken");
            let frames = client.stack("exception");
            assert_eq!(frames[0]["line"], 4);
            client.on();
            assert!(broken.join().unwrap().starts_with("HTTP/1.1 500"));
            assert_eq!(client.event("output")["category"], "stderr");
            client.request("disconnect", json!({}));
            assert!(client.child.wait().unwrap().success());
            assert!(TcpStream::connect(at).is_err());
        }

        #[test]
        fn a_program_that_waits_for_a_request_still_hears_the_editor() {
            let mut client = program(&ALL, PAGES, |_| {}, &["--port", "0"]);
            client.go();
            let at = address(&mut client);
            // Both reach a program that stands in the host.
            assert_eq!(client.breaks(json!([{"line":5}]))[0]["verified"], true);
            client.request("pause", json!({"threadId":1}));
            let reply = get(at, "/a");
            client.stack("pause");
            client.on();
            assert_eq!(client.stack("breakpoint")[0]["line"], 5);
            client.on();
            assert!(reply.join().unwrap().ends_with("/a</h1>"));
            let since = std::time::Instant::now();
            client.request("terminate", json!({}));
            client.event("terminated");
            client.request("disconnect", json!({}));
            assert!(client.child.wait().unwrap().success());
            assert!(since.elapsed() < Duration::from_secs(2));
        }

        #[test]
        fn a_program_without_pages_is_told_so() {
            for flags in [
                &["--port", "0"][..],
                &["--serve"],
                &["--listen", "127.0.0.1:0"],
            ] {
                let mut client = Client::with("echo 1\n", |_| {}, flags);
                let args = json!({"program":client.file});
                assert_eq!(client.send("launch", args, false)["message"], "KS_USAGE");
                client.request("disconnect", json!({}));
            }
        }

        #[test]
        fn paused_time_is_not_the_run_s_own() {
            let main = "var n = 0\nfor i in 0..5000 { n += i }\necho lib.text('note.txt')\n";
            let mut client = program(&ALL, main, |_| {}, &["--read", "data", "--deadline", "2"]);
            client.breaks(json!([{"line":4}]));
            client.go();
            client.stack("breakpoint");
            std::thread::sleep(Duration::from_millis(2500));
            client.on();
            client.prints("from the file\n");
            client.exit(0);
        }
    }
}

/// `kscript debug FILE`, with the words of a person on its input.
#[cfg(feature = "debug")]
mod terminal {
    use super::*;
    use std::{
        fs,
        io::Write,
        path::PathBuf,
        process::{Output, Stdio},
        sync::atomic::{AtomicU32, Ordering},
    };

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl Folder {
        fn new(files: &[(&str, &str)]) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "ks-debug-words-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let root = std::env::temp_dir().canonicalize().unwrap().join(name);
            fs::create_dir_all(root.join("lib")).unwrap();
            for (name, text) in files {
                fs::write(root.join(name), text).unwrap();
            }
            Self(root)
        }

        fn debug(&self, args: &[&str], words: &[&str]) -> Output {
            let mut child = cli()
                .arg("debug")
                .args(args)
                .current_dir(&self.0)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let mut input = child.stdin.take().unwrap();
            // One that refuses to start reads nothing.
            let _ = input.write_all((words.join("\n") + "\n").as_bytes());
            drop(input);
            child.wait_with_output().unwrap()
        }
    }

    const TAX: &str =
        "export fn tax(price: int): int {\n    let rate = 20\n    return price * rate\n}\n";
    const MAIN: &str = r#"import "./lib/tax.kscript" as tax
fn main(count: int = 2) {
    var total = 0
    for price in [500, 900] {
        total += price + tax.tax(price)
    }
    echo "total {total * count}"
    if total > 20000 { throw TooMuch "over" }
}
"#;

    fn text(bytes: &[u8]) -> Vec<String> {
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        // The prompt has no line of its own.
        let lines = text.lines();
        lines
            .map(|line| line.trim_start_matches("> ").replace('\\', "/"))
            .collect()
    }

    /// Each part comes in the output, in this order.
    fn follows(lines: &[String], parts: &[&str]) {
        let mut lines = lines.iter();
        for part in parts {
            assert!(
                lines.any(|line| line.contains(part)),
                "{part}: {:?}",
                lines.collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn a_person_stops_steps_looks_and_goes_on() {
        let folder = Folder::new(&[("main.kscript", MAIN), ("lib/tax.kscript", TAX)]);
        let words = [
            "break 5 if price > 600",
            "break lib/tax.kscript:2",
            "continue",
            "where",
            "next",
            "print price * rate",
            "names",
            "clear lib/tax.kscript:2",
            "c",
            "p tax.tax(4)",
            "print total = 1",
            "print",
            "nothing",
            "step",
            "out",
            "clear all",
            "continue",
            "where",
            "continue",
        ];
        let output = folder.debug(&["main.kscript", "--count", "3"], &words);
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        let lines = text(&output.stdout);
        follows(
            &lines,
            &[
                // The first statement, then a stop with its calls.
                "main.kscript:2",
                "lib/tax.kscript:2",
                "lib/tax.kscript:2",
                "main.kscript:5",
                "lib/tax.kscript:3",
                "10000",
                "price = 500",
                "rate = 20",
                "main.kscript:5",
                "80",
                "KS_DEBUG_EFFECT",
                // Into the function and out of it again.
                "lib/tax.kscript:2",
                "main.kscript:",
            ],
        );
        // What the program prints is as it is without a debugger.
        assert!(lines.iter().any(|line| line == "total 88200"), "{lines:?}");
        // An error that nothing catches stops where it is thrown.
        follows(&lines, &["total 88200", "KS_THROW", "main.kscript:8"]);
    }

    #[test]
    fn a_line_to_stop_at_can_come_with_the_command() {
        let folder = Folder::new(&[("main.kscript", MAIN), ("lib/tax.kscript", TAX)]);
        let args = [
            "main.kscript",
            "--break",
            "lib/tax.kscript:3",
            "--count",
            "3",
            "--break",
            "7",
        ];
        let output = folder.debug(&args, &["list", "c", "c", "print total", "clear all", "c"]);
        let lines = text(&output.stdout);
        // It does not stop at the first statement.
        assert!(!lines.iter().any(|line| line.starts_with("main.kscript:2")));
        follows(
            &lines,
            &[
                "lib/tax.kscript:3",
                "1  export fn tax",
                "->     3      return price * rate",
                "4  }",
                "main.kscript:7",
                "29400",
                "total 88200",
            ],
        );
        for wrong in ["99", "nothing"] {
            let output = folder.debug(&["main.kscript", "--break", wrong], &["c"]);
            assert_eq!(output.status.code(), Some(3), "{output:?}");
            assert!(
                !text(&output.stdout)
                    .iter()
                    .any(|line| line == "total 58800")
            );
        }
        // Behind `--` it is a word of the script.
        let source = "fn main(words: list<string>) { echo words.length }\n";
        let folder = Folder::new(&[("main.kscript", source)]);
        let output = folder.debug(&["main.kscript", "--", "--break", "1"], &["c"]);
        assert!(
            text(&output.stdout).iter().any(|line| line == "2"),
            "{output:?}"
        );
    }

    #[test]
    fn a_question_leaves_the_error_of_the_program_alone() {
        let source = "fn other() { throw Other \"other\" }\nfn caught(): int => other() catch Other => 1\nfn go(n: int) {\n    throw Real \"n {n}\"\n}\ngo(5)\n";
        let folder = Folder::new(&[("main.kscript", source)]);
        let words = |asked: &[&str]| {
            let words = [&["continue"][..], asked, &["continue"]].concat();
            let output = folder.debug(&["main.kscript"], &words);
            assert_eq!(output.status.code(), Some(3), "{output:?}");
            text(&output.stderr)
        };
        let plain = words(&[]);
        assert!(plain[0].contains("main.kscript:4"), "{plain:?}");
        assert_eq!(words(&["print other()"]), plain);
        assert_eq!(words(&["print caught()"]), plain);
    }

    /// Nor what a refused value has wrong, which is told when the program ends.
    #[test]
    fn a_question_leaves_the_problems_of_the_program_alone() {
        let source = "fn bad(path: string): int => throw {type: \"Validation\", message: \"no\", errors: [{path: path, code: \"unique\"}]}\nbad(\"email\")\n";
        let folder = Folder::new(&[("main.kscript", source)]);
        let words = |asked: &[&str]| {
            let words = [&["continue"][..], asked, &["continue"]].concat();
            let output = folder.debug(&["main.kscript"], &words);
            assert_eq!(output.status.code(), Some(3), "{output:?}");
            text(&output.stderr)
        };
        let plain = words(&[]);
        let listed = |line: &String| line.starts_with("  = ") && line.contains("email");
        assert!(plain.iter().any(listed), "{plain:?}");
        assert_eq!(words(&["print bad(\"other\")"]), plain);
    }

    #[test]
    fn a_value_cannot_turn_the_line_around() {
        let source = "let name = \"a\u{202e}b\u{2066}c\"\necho 1\n";
        let folder = Folder::new(&[("main.kscript", source)]);
        let output = folder.debug(&["main.kscript"], &["next", "print name", "names", "list"]);
        let shown = String::from_utf8(output.stdout).unwrap();
        assert!(shown.contains("a\u{fffd}b\u{fffd}c"), "{shown}");
        assert!(!shown.contains(['\u{202e}', '\u{2066}']), "{shown}");
    }

    /// `names` shows them, so `print` has to know them.
    #[test]
    fn a_variable_of_the_script_is_known_inside_its_functions() {
        let source = "let rate = 7\nfn go(n: int): int {\n    let rest = n\n    return rest\n}\nlet n = 100\necho go(4)\n";
        let folder = Folder::new(&[("main.kscript", source)]);
        let args = ["main.kscript", "--break", "4"];
        let output = folder.debug(&args, &["print rate * 6", "print gone", "print rest"]);
        follows(
            &text(&output.stdout),
            &["main.kscript:4", "42", "KS_NAME", "4"],
        );
        // Its own `n` is not taken for the one of the script.
        for asked in ["print n + rate", "print \"{n} {rate}\""] {
            let output = folder.debug(&args, &[asked]);
            follows(&text(&output.stdout), &["main.kscript:4", "KS_NAME"]);
        }
    }

    /// `kscript debug main.kscript | head -1` ended in a panic.
    #[test]
    fn nobody_who_reads_is_no_panic() {
        let folder = Folder::new(&[("main.kscript", "echo 1\necho 2\n")]);
        let mut child = cli()
            .args(["debug", "main.kscript"])
            .current_dir(&folder.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let mut input = child.stdin.take().unwrap();
        let _ = input.write_all(b"next\nnext\n");
        drop(input);
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        assert_eq!(text(&output.stderr), ["KS_DEBUG_IO"]);
    }

    #[test]
    fn without_its_library_it_says_which_one_to_install() {
        let folder = Folder::new(&[("main.kscript", "echo 1\n")]);
        let output = cli()
            .args(["debug", "main.kscript"])
            .current_dir(&folder.0)
            .env("KSCRIPT_CATALOG", folder.0.join("none.json"))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["diagnostics"][0]["code"], "KS_CATALOG");
    }

    #[test]
    fn the_end_of_the_words_ends_the_debugger() {
        let folder = Folder::new(&[("main.kscript", "echo 1\necho 2\n")]);
        for words in [&["quit"][..], &[], &["step"], &["next", "", "quit"]] {
            let output = folder.debug(&["main.kscript"], words);
            assert_eq!(output.status.code(), Some(0), "{words:?} {output:?}");
        }
        let output = folder.debug(&["main.kscript"], &["continue"]);
        assert_eq!(output.status.code(), Some(0));
        let lines = text(&output.stdout);
        follows(&lines, &["1", "2"]);
    }

    #[test]
    fn it_starts_only_a_program_that_compiles_with_rights_it_can_have() {
        let folder = Folder::new(&[
            ("main.kscript", "echo 1\n"),
            ("bad.kscript", "echo totl\nlet a: int = \"x\"\n"),
        ]);
        let refused = |args: &[&str], status: i32| {
            let output = folder.debug(args, &["continue"]);
            assert_eq!(output.status.code(), Some(status), "{args:?} {output:?}");
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            let all = report["diagnostics"].as_array().unwrap();
            all.iter()
                .map(|e| e["code"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(refused(&["bad.kscript"], 3), ["KS_NAME", "KS_TYPE"]);
        assert_eq!(refused(&["gone.kscript"], 2), ["KS_INPUT"]);
        let prod = refused(&["main.kscript", "--env", "prod"], 3);
        assert_eq!(prod, ["KS_DEBUG_ENVIRONMENT"]);
        refused(&["main.kscript", "--workers", "2"], 3);
        // The environment can stand on either side of the file.
        for args in [
            &["main.kscript", "--env", "local"][..],
            &["--env", "dev", "main.kscript"],
        ] {
            assert_eq!(folder.debug(args, &["c"]).status.code(), Some(0));
        }
        // A word that the script does not take.
        let output = folder.debug(&["main.kscript", "--nope"], &["continue"]);
        assert_ne!(output.status.code(), Some(0));
    }
}
