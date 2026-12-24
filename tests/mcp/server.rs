//! The host of `kscript mcp`. The cases that need the tools of the real
//! library run when the catalogue under test has it.
use super::*;
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, ChildStdout, Stdio},
};

pub struct Session {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Session {
    pub fn new(mut command: Command) -> Self {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
        }
    }

    fn send(&mut self, message: &Value) -> Value {
        writeln!(self.input, "{message}").unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.send(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}))
    }

    /// The host's answer to one ask, through the stand-in library.
    fn host(&mut self, ask: Value) -> Value {
        let reply = self.ask(
            "tools/call",
            json!({"name":"ask","arguments":{"asks":[ask]}}),
        );
        let answer = reply["result"]["structuredContent"]["answers"][0].clone();
        assert!(answer.is_object(), "{reply}");
        answer
    }

    /// The result of a tool of the real library, and its text.
    fn tool(&mut self, name: &str, arguments: Value) -> (bool, String) {
        let reply = self.ask("tools/call", json!({"name":name,"arguments":arguments}));
        let result = &reply["result"];
        let text = result["content"][0]["text"].as_str();
        let text = text.unwrap_or_else(|| panic!("{reply}")).to_owned();
        (result["isError"] == true, text)
    }

    fn json(&mut self, name: &str, arguments: Value) -> Value {
        let (_, text) = self.tool(name, arguments);
        serde_json::from_str(&text).unwrap()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Project {
    fn declared() -> Self {
        let project = Self::new();
        project.manifest(MANIFEST);
        project
    }

    fn file(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn stand_in(&self, args: &[&str]) -> Command {
        let mut command = self.mcp(None, args);
        command
            .env("KSCRIPT_CATALOG", support::mcp_stand_in())
            .args(["--env", "local"]);
        command
    }

    /// The real library, or nothing when the catalogue under test is older.
    fn real(&self) -> Option<Session> {
        let (_, real) = support::mcp_catalogue();
        if !real {
            eprintln!("skipped: needs a catalogue with kscript/mcp 0.2");
        }
        real.then(|| Session::new(self.mcp(None, &["--env", "local"])))
    }
}

fn transcript(mut command: Command, input: &str, status: i32) -> Vec<Value> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    // The server can end before it has read all.
    let _ = stdin.write_all(input.as_bytes());
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn opted_in_dev_server_returns_the_describe_catalogue() {
    let project = Project::declared();
    let describe = invoke(project.command(&["describe"]), 0);
    let uri = "kscript://language/calls";
    let input = format!(
        "{}\n{}\n{}\n{}\n",
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":"list","method":"resources/list"}),
        json!({"jsonrpc":"2.0","id":2,"method":"resources/read","params":{"uri":uri}}),
    );
    for command in [
        project.mcp(None, &["--env", "dev"]),
        project.mcp(Some("dev"), &[]),
    ] {
        let replies = transcript(command, &input, 0);
        assert_eq!(replies.len(), 3);
        let init = &replies[0]["result"];
        assert_eq!(init["protocolVersion"], "2025-11-25");
        assert_eq!(init["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(replies[1]["id"], "list");
        assert_eq!(replies[1]["result"]["resources"][0]["uri"], uri);
        assert_eq!(
            replies[2]["result"]["contents"][0]["text"],
            describe["result"].to_string()
        );
    }
    assert_eq!(fs::read_dir(&project.0).unwrap().count(), 1);
}

#[test]
fn invalid_inputs_do_not_expose_resources_or_interrupt_the_session() {
    let project = Project::declared();
    // Empty lines are no messages.
    let input = "\n \r\n".to_owned()
        + r#"bad json
null
{"jsonrpc":"2.0","method":"resources/read","params":{"uri":"file:///secret"}}
{"jsonrpc":"2.0","id":1,"method":"resources/read","params":{"uri":"file:///secret"}}
{"jsonrpc":"2.0","id":2,"method":"resources/read"}
{"jsonrpc":"2.0","id":3,"method":"resources/read","params":{"uri":true}}
{"jsonrpc":"2.0","id":4,"method":"shell"}
{"jsonrpc":"2.0","id":"🧭","method":"ping"}
"#;
    let replies = transcript(project.mcp(Some("local"), &[]), &input, 0);
    let codes = replies.iter().map(|r| &r["error"]["code"]);
    assert_eq!(
        json!(codes.collect::<Vec<_>>()),
        json!([-32700, -32600, -32002, -32002, -32002, -32601, null])
    );
    assert_eq!(
        replies.last().unwrap(),
        &json!({"jsonrpc":"2.0","id":"🧭","result":{}})
    );
}

#[test]
fn request_limit_counts_each_newline_and_stops_before_dispatch() {
    let project = Project::declared();
    let ping = r#"{"jsonrpc":"2.0","id":"ok","method":"ping"}"#;
    let at_limit = format!("{ping}{}\n", " ".repeat(256 * 1024 - 1 - ping.len()));
    let input = format!("{at_limit} {at_limit}");
    let replies = transcript(project.mcp(Some("dev"), &[]), &input, 3);
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[0], json!({"jsonrpc":"2.0","id":"ok","result":{}}));
    assert_eq!(replies[1]["diagnostics"][0]["code"], "KS_MCP_IO");
}

#[test]
fn a_library_with_other_arguments_is_refused_at_the_start() {
    let project = Project::declared();
    let old = support::Package::new("kscript/mcp", "0.1.0").file(
        "src/index.kscript",
        "export fn reply(request: any, parseError: bool, catalog: string, version: string): map? => null",
    );
    let mut command = project.mcp(Some("dev"), &[]);
    command.env(
        "KSCRIPT_CATALOG",
        support::Catalogue::new().add(old).build(),
    );
    rejected(command, "KS_CATALOG");
}

#[test]
fn the_host_answers_docs_asks_from_its_own_list_only() {
    let project = Project::declared();
    let mut server = Session::new(project.stand_in(&[]));
    let context = server.ask("test/context", json!({}))["result"].clone();
    let pages = context["pages"].as_array().unwrap();
    let has = |page: &str| pages.iter().any(|p| p["page"] == page);
    assert!(has("guide/language") && has("lib/mail"));
    let make = context["make"].as_array().unwrap();
    assert!(make.iter().any(|t| t["type"] == "mail"));
    assert_eq!(context["project"], true);
    assert!(
        context["profiles"]
            .as_array()
            .unwrap()
            .contains(&json!("web"))
    );

    let found = server.host(json!({"op":"find","words":["compose"]}));
    let entry = found["value"].as_array().unwrap().iter();
    let entry = entry.clone().find(|e| e["name"] == "kscript/mail.compose");
    assert_eq!(entry.unwrap()["page"], "lib/mail");
    for name in ["compose", "compose()", "kscript/mail.compose"] {
        let names = server.host(json!({"op":"names","name":name}));
        assert_eq!(names["value"][0]["name"], "kscript/mail.compose");
    }
    // An arrow asks for a method, never for a function of that name.
    let methods = server.host(json!({"op":"names","name":"->compose"}));
    assert_eq!(methods["value"], json!([]));
    let methods = server.host(json!({"op":"names","name":"->replace"}))["value"].clone();
    let methods = methods.as_array().unwrap();
    assert!(!methods.is_empty() && methods.iter().all(|m| m["kind"] == "method"));
    let info = server.host(json!({"op":"describe","library":"kscript/mail"}));
    assert_eq!(
        info["value"]["functions"][0]["parameters"][0]["type"],
        "email"
    );
    let first =
        server.host(json!({"op":"read","page":"guide/language","from":1,"limit":2000}))["value"]
            .clone();
    assert!(first["text"].as_str().unwrap().len() <= 2000);
    let next = first["next"].as_u64().unwrap();
    let lines = first["text"].as_str().unwrap().lines().count() as u64;
    assert_eq!(next, lines + 1);

    project.file("notes.md", "private");
    for page in [
        "notes.md",
        "guide/../notes.md",
        "guide/notes.md",
        "/etc/hosts",
        "lib/mail",
    ] {
        let answer = server.host(json!({"op":"read","page":page,"from":1,"limit":2000}));
        assert_eq!(answer["error"]["code"], "KS_DOCS_PAGE", "{answer}");
    }
    for ask in [
        json!({"op":"shell","args":["id"]}),
        json!({"op":"hostRead","file":"notes.md"}),
        json!({"file":"notes.md"}),
        json!({"op":"describe"}),
    ] {
        assert_eq!(server.host(ask)["error"]["code"], "KS_USAGE");
    }
    let unknown = server.host(json!({"op":"describe","library":"kscript/none"}));
    assert_eq!(unknown["error"]["code"], "KS_DOCS_PAGE");
}

#[test]
fn check_and_format_read_only_files_of_the_project() {
    let project = Project::declared();
    let ugly = "let  a=1\necho   a\n";
    project.file("models/bad.kscript", "\nlet x: int = \"a\"");
    project.file("ugly.kscript", ugly);
    project.file("notes.txt", "private");
    project.file("big.kscript", &"// line\n".repeat(140_000));
    project.file("folder.kscript/a.txt", "");
    let mut server = Session::new(project.stand_in(&[]));

    for ask in [
        json!({"op":"check","file":"models/bad.kscript"}),
        json!({"op":"check","code":"\nlet x: int = \"a\""}),
    ] {
        let answer = server.host(ask);
        let found = &answer["value"];
        assert_eq!(found["ok"], false);
        assert_eq!(found["diagnostics"][0]["code"], "KS_TYPE");
        assert_eq!(
            found["diagnostics"][0]["span"],
            json!({"line":2,"column":14,"endLine":2,"endColumn":17})
        );
        let root = project.0.canonicalize().unwrap();
        assert!(!answer.to_string().contains(root.to_str().unwrap()));
    }
    let good = server.host(json!({"op":"check","code":"echo 1"}));
    assert_eq!(good["value"], json!({"ok":true,"diagnostics":[]}));

    let text = server.host(json!({"op":"format","file":"ugly.kscript"}));
    assert_eq!(text["value"]["text"], "let a = 1\necho a\n");
    assert_eq!(
        fs::read_to_string(project.0.join("ugly.kscript")).unwrap(),
        ugly
    );
    let broken = server.host(json!({"op":"format","code":"let x = {"}));
    assert_eq!(broken["value"]["diagnostics"][0]["code"], "KS_SYNTAX");

    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut names = vec![
        "none.kscript".to_owned(),
        "notes.txt".into(),
        "../outside.kscript".into(),
        "models/../ugly.kscript".into(),
        "./ugly.kscript".into(),
        "folder.kscript".into(),
        "big.kscript".into(),
        "models\\bad.kscript".into(),
        String::new(),
        project.0.join("ugly.kscript").to_str().unwrap().to_owned(),
    ];
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink("ugly.kscript", project.0.join("link.kscript")).unwrap();
        symlink("models", project.0.join("linked")).unwrap();
        names.extend(["link.kscript".into(), "linked/bad.kscript".into()]);
    }
    let mut answers = Vec::new();
    for name in names {
        for op in ["check", "format"] {
            let answer = server.host(json!({"op":op,"file":name}));
            assert_eq!(answer["error"]["code"], "KS_GRANT", "{name} {answer}");
            answers.push(answer["error"].clone());
        }
    }
    // Whether something is there does not show.
    assert!(answers.iter().all(|a| a == &answers[0]));
    for ask in [
        json!({"op":"check"}),
        json!({"op":"check","file":"ugly.kscript","code":"echo 1"}),
    ] {
        assert_eq!(server.host(ask)["error"]["code"], "KS_USAGE");
    }
}

#[test]
fn without_a_project_only_code_can_be_checked() {
    let project = Project::new();
    project.file("empty-home/kscript.json", MANIFEST);
    project.file("here.kscript", "echo 1");
    let mut server = Session::new(project.stand_in(&[]));
    for op in ["check", "format"] {
        let file = server.host(json!({"op":op,"file":"here.kscript"}));
        assert_eq!(file["error"]["code"], "KS_GRANT");
        let code = server.host(json!({"op":op,"code":"echo 1"}));
        assert_eq!(code["value"]["ok"], true);
    }
    let code = "import \"kscript/mail\" as mail\necho mail.compose(\"a@b.test\", 1)";
    let typed = server.host(json!({"op":"check","code":code}));
    assert_eq!(typed["value"]["diagnostics"][0]["code"], "KS_TYPE");
}

#[test]
fn code_runs_without_any_grant_and_never_ends_the_server() {
    let project = Project::declared();
    project.file("secret.txt", "private");
    project.file("helper.kscript", "export fn one(): int => 1");
    let temp = project.0.join("temp");
    fs::create_dir(&temp).unwrap();
    let mut command = project.stand_in(&[]);
    for name in ["TMPDIR", "TMP", "TEMP"] {
        command.env(name, &temp);
    }
    let mut server = Session::new(command);
    let mut run = |code: &str| server.host(json!({"op":"run","code":code}))["value"].take();

    let printed = run("import \"kscript/mail\" as mail\necho mail.compose(\"a@b.test\", \"hi\")");
    assert_eq!(printed["output"], "hi\n", "{printed}");
    assert_eq!(printed["exitCode"], 0);
    assert_eq!(printed["diagnostic"], Value::Null);
    let thrown = run("echo \"first\"\nthrow Boom \"no\"");
    assert_eq!(thrown["output"], "first\n");
    assert_eq!(thrown["diagnostic"]["code"], "KS_THROW");
    assert_eq!(thrown["diagnostic"]["span"]["line"], 2);
    let long = run("echo \"x\"->repeat(100000)");
    assert_eq!(long["cut"], true);
    assert_eq!(long["output"].as_str().unwrap().len(), 64 * 1024);

    // Source that nobody reviewed cannot even name a function of the host.
    let denied = if support::released() {
        "KS_GRANT"
    } else {
        "KS_CALL"
    };
    let secret = project.0.join("secret.txt");
    let secret = secret.to_str().unwrap().replace('\\', "/");
    for (code, refused) in [
        (
            format!("import \"kscript/io\" as io\necho io.readText(\"{secret}\")"),
            denied,
        ),
        (
            "import \"kscript/io\" as io\necho io.readText(\"code.kscript\")".into(),
            denied,
        ),
        (
            "import \"kscript/net\" as net\necho net.line(\"PING\")".into(),
            denied,
        ),
        (
            "import \"./helper.kscript\" as helper\necho helper.one()".into(),
            "KS_IMPORT_PATH",
        ),
        ("while true {}".into(), "KS_TIMEOUT"),
    ] {
        let result = run(&code);
        assert_eq!(result["diagnostic"]["code"], refused, "{code} {result}");
        assert_eq!(result["output"], "");
    }
    let big = format!("echo 1\n{}", "/".repeat(64 * 1024));
    let refused = server.host(json!({"op":"run","code":big}));
    assert_eq!(refused["error"]["code"], "KS_LIMIT");
    assert_eq!(server.ask("ping", json!({}))["result"], json!({}));
    assert_eq!(fs::read_dir(&temp).unwrap().count(), 0);
}

#[test]
fn one_message_cannot_keep_the_server_busy_for_long() {
    let project = Project::declared();
    let mut server = Session::new(project.stand_in(&[]));
    let asks = (0..6)
        .map(|i| json!({"op":"run","code":format!("while true {{}} // {i}")}))
        .collect::<Vec<_>>();
    let reply = server.ask(
        "tools/call",
        json!({"name":"ask","arguments":{"asks":asks}}),
    );
    let answers = &reply["result"]["structuredContent"]["answers"];
    assert_eq!(answers[0]["value"]["diagnostic"]["code"], "KS_TIMEOUT");
    // The last ones never started.
    assert_eq!(answers[5]["error"]["code"], "KS_TIMEOUT");
    assert_eq!(server.ask("ping", json!({}))["result"], json!({}));
}

#[test]
fn a_named_folder_is_the_project_from_anywhere() {
    let project = Project::declared();
    project.file("ugly.kscript", "let  a=1\n");
    let folder = project.0.to_str().unwrap().to_owned();
    let elsewhere = Project::new();
    let mut server = Session::new(elsewhere.stand_in(&["--dir", &folder]));
    let text = server.host(json!({"op":"format","file":"ugly.kscript"}));
    assert_eq!(text["value"]["text"], "let a = 1\n");

    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut bad = vec![format!("{folder}/none"), format!("{folder}/ugly.kscript")];
    #[cfg(unix)]
    {
        let link = elsewhere.0.join("link");
        std::os::unix::fs::symlink(&project.0, &link).unwrap();
        bad.push(link.to_str().unwrap().into());
        bad.push(format!("{}/", link.to_str().unwrap()));
    }
    for name in bad {
        let response = invoke(elsewhere.stand_in(&["--dir", &name]), 2);
        assert_eq!(response["diagnostics"][0]["code"], "KS_USAGE", "{name}");
    }
    for args in [
        &["--dir"][..],
        &["--port", "1"],
        &["--http", "--http"],
        &["--http", "--port", "70000"],
        &["file.kscript"],
    ] {
        let response = invoke(elsewhere.stand_in(args), 2);
        assert_eq!(response["diagnostics"][0]["code"], "KS_USAGE", "{args:?}");
    }
}

#[test]
fn search_read_and_lookup_lead_to_the_parameters_of_a_function() {
    let project = Project::declared();
    let Some(mut server) = project.real() else {
        return;
    };
    let found = server.json("search_docs", json!({"query":"compose","limit":50}));
    let results = found["results"].as_array().unwrap();
    let hit = results.iter().find(|r| r["name"] == "kscript/mail.compose");
    let page = hit.unwrap()["page"].clone();
    let (failed, text) = server.tool("read_doc", json!({"page":page}));
    assert!(!failed && text.contains("compose("));
    let found = server.json("lookup", json!({"name":"kscript/mail.compose"}));
    let parameters = found["found"][0]["parameters"].as_array().unwrap();
    assert!(
        parameters
            .iter()
            .any(|p| p["name"] == "to" && p["type"] == "email")
    );

    for (tool, arguments) in [
        ("read_doc", json!({"page":"../../kscript.json"})),
        ("read_doc", json!({"page":"nothing-here"})),
        ("lookup", json!({"name":"kscript/mail.nothingHere"})),
        ("search_docs", json!({})),
        ("search_docs", json!({"query":"a","limit":51})),
        ("list_make_commands", json!({"dir":"."})),
        ("check_code", json!({})),
        ("check_code", json!({"code":"echo 1","file":"a.kscript"})),
    ] {
        assert!(server.tool(tool, arguments.clone()).0, "{tool} {arguments}");
    }
    let made = server.json("list_make_commands", json!({}));
    let made = made["templates"].as_array().unwrap();
    let mail = made.iter().find(|t| t["type"] == "mail").unwrap();
    assert!(mail["path"].as_str().unwrap().ends_with(".kscript"));
}

#[test]
fn the_code_tools_reach_the_host() {
    let project = Project::declared();
    let Some(mut server) = project.real() else {
        return;
    };
    let checked = server.json("check_code", json!({"code":"let x: int = \"a\""}));
    assert_eq!(checked["diagnostics"][0]["code"], "KS_TYPE");
    let (failed, text) = server.tool("format_code", json!({"code":"let  x=1\n"}));
    assert!(!failed);
    assert_eq!(text, "let x = 1\n");
    let run = server.json("run_code", json!({"code":"echo 6 * 7"}));
    assert_eq!(run["output"], "42\n");
    // A run has no manifest to open, so it does not say how to.
    let code = "import \"kscript/client\" as client\necho 1";
    let refused = server.json("run_code", json!({"code":code}))["diagnostic"].take();
    assert_eq!(refused["code"], "KS_GRANT");
    assert_eq!(refused["package"], "kscript/client");
    assert_eq!(refused.get("allow"), None);
    let (failed, text) = server.tool("check_code", json!({"file":"../a.kscript"}));
    let error: Value = serde_json::from_str(&text).unwrap();
    assert!(failed);
    assert_eq!(error["code"], "KS_GRANT");
}

#[test]
fn every_listed_resource_can_be_read() {
    let project = Project::declared();
    let Some(mut server) = project.real() else {
        return;
    };
    let list = server.ask("resources/list", json!({}))["result"]["resources"].clone();
    let uris = list.as_array().unwrap().iter();
    let uris = uris.map(|r| r["uri"].as_str().unwrap()).collect::<Vec<_>>();
    for uri in &uris {
        let reply = server.ask("resources/read", json!({"uri":uri}));
        let content = &reply["result"]["contents"][0];
        assert_eq!(&content["uri"], uri);
        assert!(!content["text"].as_str().unwrap().is_empty(), "{uri}");
    }
    let templates =
        server.ask("resources/templates/list", json!({}))["result"]["resourceTemplates"].clone();
    for (template, name) in [(0, ("{page}", "language")), (1, ("{library}", "mail"))] {
        let template = templates[template]["uriTemplate"].as_str().unwrap();
        assert!(uris.contains(&template.replace(name.0, name.1).as_str()));
    }
    for uri in [
        "file:///etc/hosts",
        "kscript://docs/guide/../kscript.json",
        "kscript://docs/lib/none",
        "kscript://docs/guide/",
        "KSCRIPT://docs/guide/language",
    ] {
        let reply = server.ask("resources/read", json!({"uri":uri}));
        assert_eq!(reply["error"]["code"], -32002, "{uri}");
    }
}

#[test]
fn each_protocol_version_is_answered_and_batches_are_bounded() {
    let project = Project::declared();
    let Some(mut server) = project.real() else {
        return;
    };
    for (asked, answered) in [
        ("2025-11-25", "2025-11-25"),
        ("2025-06-18", "2025-06-18"),
        ("2025-03-26", "2025-03-26"),
        ("2024-11-05", "2024-11-05"),
        ("1999-01-01", "2025-11-25"),
    ] {
        let init = server.ask("initialize", json!({"protocolVersion":asked}));
        assert_eq!(init["result"]["protocolVersion"], answered);
        assert!(init["result"]["instructions"].is_string());
    }
    let ping = |id| json!({"jsonrpc":"2.0","id":id,"method":"ping"});
    let batch = server.send(&json!([
        ping(1),
        {"jsonrpc":"2.0","method":"notifications/initialized"},
        ping(2)
    ]));
    assert_eq!(batch.as_array().unwrap().len(), 2);
    let full = (0..32).map(ping).collect::<Vec<_>>();
    assert_eq!(server.send(&json!(full)).as_array().unwrap().len(), 32);
    let over = (0..33).map(ping).collect::<Vec<_>>();
    for bad in [json!(over), json!([])] {
        assert_eq!(server.send(&bad)["error"]["code"], -32600);
    }
}
