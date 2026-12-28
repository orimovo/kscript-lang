#![cfg(feature = "host")]
//! The settings an application declares: where a value may come from, which
//! source wins, and that a secret never shows. A package delegated the raw
//! operations stands in for `kscript/settings`.
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Command, Output, Stdio},
};

const LIBRARY: &str = include_str!("support/stand_ins/settings.kscript");
/// No program, lock, plan or message may ever repeat it.
const SECRET: &str = "zq-made-up-7";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A server that stops when its test ends, also when it fails.
struct Stop(std::process::Child);

impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The port that a server says it listens on.
fn listening(log: &mut impl Iterator<Item = std::io::Result<String>>) -> Option<u16> {
    log.map_while(Result::ok).find_map(|line| {
        let port = line.split("127.0.0.1:").nth(1)?;
        let end = port.find(|c: char| !c.is_ascii_digit());
        port[..end.unwrap_or(port.len())].parse().ok()
    })
}

fn library(name: &str) -> String {
    json!({"schemaVersion":1,"name":name,"kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}})
    .to_string()
}

impl Project {
    fn new(label: &str, main: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-settings-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        project.write("settings/index.kscript", LIBRARY);
        project.write("settings/kscript.json", &library("acme/settings"));
        project.manifest(json!({}));
        project.write(
            "main.kscript",
            &format!("import \"acme/settings\" as settings\n{main}\n"),
        );
        project
    }

    fn write(&self, file: &str, contents: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn manifest(&self, more: Value) {
        let mut all = json!({"schemaVersion":1,"dependencies":{
            "acme/settings":{"path":"settings","host":["settings"]}}});
        for (key, value) in more.as_object().unwrap() {
            all[key] = value.clone();
        }
        let text = serde_json::to_string_pretty(&all).unwrap();
        self.write("kscript.json", &text);
    }

    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command.current_dir(&self.0).env_remove("KSCRIPT_ENV");
        for name in ["PORT", "NAME", "TOKEN"] {
            command.env_remove(name);
        }
        command
    }

    fn cli(&self, args: &[&str]) -> Output {
        let mut command = self.command(env!("CARGO_BIN_EXE_kscript"));
        let output = command.args(args).output().unwrap();
        crate::support::ended(args, &output);
        output
    }

    fn lock(&self) {
        let output = self.cli(&["lock", "main.kscript"]);
        assert!(output.status.success(), "{output:?}");
    }

    fn runs(&self, args: &[&str]) -> Vec<String> {
        self.lock();
        printed(&self.cli(&[&["main.kscript"], args].concat()))
    }

    fn fails(&self, args: &[&str]) -> Value {
        failure(&self.cli(args))
    }

    /// Each kind of program of its own.
    fn built(&self, args: &[&str]) -> Vec<PathBuf> {
        self.lock();
        let kinds: &[&[&str]] = if cfg!(feature = "fast-build") {
            &[&["--native"], &["--fast"]]
        } else {
            &[&[]]
        };
        let build = |(i, kind): (usize, &&[&str])| {
            let turn = args.len();
            let name = format!("app{turn}{i}{}", std::env::consts::EXE_SUFFIX);
            let args = [&["build", "main.kscript"], args, &["--out", &name], *kind].concat();
            let output = self.cli(&args);
            assert!(output.status.success(), "{output:?}");
            self.0.join(name)
        };
        kinds.iter().enumerate().map(build).collect()
    }
}

fn printed(output: &Output) -> Vec<String> {
    assert!(output.status.success(), "{output:?}");
    let text = std::str::from_utf8(&output.stdout).unwrap();
    text.lines().map(str::to_owned).collect()
}

fn failure(output: &Output) -> Value {
    assert!(matches!(output.status.code(), Some(1 | 3)), "{output:?}");
    unseen(output);
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    result["diagnostics"][0].clone()
}

fn unseen(output: &Output) {
    for text in [&output.stdout, &output.stderr] {
        assert!(
            !String::from_utf8_lossy(text).contains(SECRET),
            "{output:?}"
        );
    }
}

fn has(file: &PathBuf, text: &str) -> bool {
    let data = fs::read(file).unwrap();
    data.windows(text.len()).any(|w| w == text.as_bytes())
}

const APP: &str = r#"settings App {
    port: int = 1
    name: string?
}
fn port(): int => App.port
echo port()
echo App.name
echo settings.environment()
for each in settings.sources(App) { echo each }"#;

#[test]
fn the_nearest_source_of_a_value_wins() {
    let project = Project::new("order", APP);
    let runs = |args: &[&str]| {
        let all = project.runs(args);
        [all[0].clone(), all[2].clone(), all[3].clone()]
    };
    let expect = |args: &[&str], port: &str, environment: &str, from: &str| {
        assert_eq!(runs(args), [port, environment, &format!("port={from}")]);
    };
    expect(&[], "1", "null", "default");
    project.manifest(json!({"settings":{"port":2}}));
    expect(&[], "2", "null", "kscript.json");
    project.manifest(json!({"settings":{"port":2},"environments":{
        "staging":{"settings":{"port":3}},"production":{"settings":{"port":9}}}}));
    // Two environments, none of them the default.
    expect(&[], "2", "null", "kscript.json");
    expect(
        &["--env", "staging"],
        "3",
        "staging",
        "kscript.json staging",
    );
    project.write(".env", "PORT=4\n");
    expect(&["--env", "staging"], "4", "staging", ".env");
    project.write(".env.staging", "export PORT=\"5\" # note\n");
    expect(&["--env", "staging"], "5", "staging", ".env.staging");
    // The file of an environment is reason enough to choose it.
    expect(&[], "5", "staging", ".env.staging");
    // The shell has a say only in a name the person allows.
    let shell = |args: &[&str]| {
        let mut command = project.command(env!("CARGO_BIN_EXE_kscript"));
        command.arg("main.kscript").args(args).env("PORT", "6");
        printed(&command.output().unwrap())[0].clone()
    };
    assert_eq!(shell(&[]), "5");
    assert_eq!(shell(&["--read-env", "PORT"]), "6");
}

#[test]
fn a_built_program_has_its_environment_and_reads_no_file() {
    let project = Project::new("built", APP);
    project.manifest(json!({"settings":{"port":2},"environments":{
        "local":{"settings":{"port":3}}}}));
    project.write(".env.local", "PORT=5\n");
    // The name of a profile takes the lock of that profile.
    printed(&project.cli(&["lock", "main.kscript", "--env", "local"]));
    // Without a name it is for no environment, whatever this machine has.
    for (args, port, environment) in [(&[][..], "2", "null"), (&["--env", "local"], "3", "local")] {
        for app in project.built(args) {
            let all = printed(&project.command(&app).output().unwrap());
            assert_eq!([&all[0], &all[2]], [port, environment]);
            let mut command = project.command(&app);
            let all = command.env("PORT", "6").args(["--read-env", "PORT"]);
            let all = printed(&all.output().unwrap());
            assert_eq!([&all[0], &all[3]], ["6", "port=process"]);
            let mut command = project.command(&app);
            assert!(
                !command
                    .args(["--env", "x"])
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        }
    }
}

const NEEDS: &str = r#"settings App {
    port: int = 1
    token: hidden string
    mail: Mail
}
interface Mail { from: string, wait: duration = 30s }
echo App
echo App.token
echo App.mail.wait"#;

#[test]
fn a_start_names_everything_that_is_missing_or_wrong() {
    let project = Project::new("start", NEEDS);
    project.write(".env", &format!("PORT={SECRET}\n"));
    project.lock();
    let error = project.fails(&["main.kscript"]);
    assert_eq!(error["code"], "KS_SETTING");
    assert_eq!(
        error["problems"],
        json!([
            {"field":"port","variable":"PORT","reason":"invalid","from":".env"},
            {"field":"token","variable":"TOKEN","reason":"missing"},
            {"field":"mail.from","variable":"MAIL_FROM","reason":"missing"},
        ])
    );
    for app in project.built(&[]) {
        let mut command = project.command(&app);
        let command = command.env("PORT", SECRET).args(["--read-env", "PORT"]);
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        assert!(output.stdout.is_empty());
        unseen(&output);
        let text = String::from_utf8_lossy(&output.stderr);
        assert!(
            ["port", "token", "mail.from"]
                .iter()
                .all(|f| text.contains(f))
        );
    }
}

#[test]
fn a_secret_never_shows() {
    let project = Project::new("secret", NEEDS);
    project.write(".env", &format!("TOKEN={SECRET}\nMAIL_FROM=a@b.test\n"));
    project.lock();
    let output = project.cli(&["main.kscript"]);
    unseen(&output);
    let all = printed(&output);
    assert_eq!(all[1..], ["<hidden>", "30s"]);
    for args in [
        &["check", "main.kscript", "--json"][..],
        &["describe", "main.kscript", "--json"],
        &["bytecode", "main.kscript"],
        &["lock", "main.kscript"],
    ] {
        let output = project.cli(args);
        assert!(output.status.success(), "{output:?}");
        unseen(&output);
    }
    assert!(!has(&project.0.join("kscript.lock"), SECRET));
    for app in project.built(&[]) {
        assert!(!has(&app, SECRET));
        assert!(!has(&app, "a@b.test"));
    }
    // It is one of the values that JSON leaves out.
    project.write(
        "main.kscript",
        "import \"acme/settings\" as settings\nsettings App { token: hidden string }\necho App->toJson()",
    );
    assert_eq!(project.runs(&[]), ["{}"]);
}

#[test]
fn a_committed_file_holds_only_declared_values_of_their_type() {
    let project = Project::new("committed", NEEDS);
    let refused = |more: Value, key: &str, reason: &str| {
        project.manifest(more);
        for args in [&["check", "main.kscript", "--json"][..], &["main.kscript"]] {
            let error = project.fails(args);
            assert_eq!(error["code"], "KS_SETTING", "{error}");
            assert_eq!([&error["key"], &error["reason"]], [key, reason], "{error}");
            assert!(error["line"].as_u64().unwrap() > 1, "{error}");
            // The span would show the line, and with it the value.
            assert!(error.get("span").is_none(), "{error}");
        }
        project.fails(&["main.kscript"])
    };
    project.lock();
    refused(
        json!({"settings":{"token":SECRET}}),
        "/settings/token",
        "secretInFile",
    );
    let other = json!({"environments":{"live":{"settings":{"port":SECRET}}}});
    refused(other, "/environments/live/settings/port", "invalid");
    let near = refused(
        json!({"settings":{"mail":{"form":SECRET}}}),
        "/settings/mail/form",
        "unknownKey",
    );
    assert_eq!(near["suggestion"], "from");
    refused(
        json!({"settings":{"mail":SECRET}}),
        "/settings/mail",
        "invalid",
    );
}

#[test]
fn a_block_belongs_to_the_application_and_has_names_a_host_can_give() {
    let project = Project::new("refused", APP);
    project.lock();
    let refused = |block: &str| {
        project.write(
            "main.kscript",
            &format!("import \"acme/settings\" as settings\n{block}\n"),
        );
        let error = project.fails(&["check", "main.kscript", "--json"]);
        assert_eq!(error["code"], "KS_SETTING", "{error}");
        error["reason"].clone()
    };
    for (block, reason) in [
        (
            "settings App { token: hidden string = \"x\" }",
            "secretInFile",
        ),
        (
            "settings App { mailFrom: string, mail_from: string }",
            "duplicate",
        ),
        ("settings App(prefix: \"kscript\") { env: string }", "name"),
        ("settings App { any: any }", "type"),
        (
            "settings App { group: Mail = {from: \"a\"} }\ninterface Mail { from: string }",
            "type",
        ),
        ("settings App { all: hidden list<string> }", "type"),
    ] {
        let block = block.replace(", mail", "\n mail");
        assert_eq!(refused(&block), reason, "{block}");
    }
    let many: String = (0..129).map(|i| format!("a{i}: int = 1\n")).collect();
    project.write(
        "main.kscript",
        &format!("import \"acme/settings\" as settings\nsettings App {{\n{many}}}\n"),
    );
    assert_eq!(
        project.fails(&["check", "main.kscript", "--json"])["code"],
        "KS_LIMIT"
    );
}

#[test]
fn a_package_neither_declares_nor_reads_the_settings() {
    let project = Project::new(
        "package",
        "import \"acme/other\" as other\necho other.port()",
    );
    project.write("other/kscript.json", &library("acme/other"));
    let refused = |source: &str| {
        project.manifest(json!({"dependencies":{
            "acme/settings":{"path":"settings","host":["settings"]},
            "acme/other":{"path":"other"}}}));
        project.write("other/index.kscript", source);
        let locked = project.cli(&["lock", "main.kscript"]);
        let error = match locked.status.success() {
            true => project.fails(&["check", "main.kscript", "--json"]),
            false => failure(&locked),
        };
        error["code"].as_str().unwrap().to_owned()
    };
    for call in [
        "hostSetting(\"PORT\")",
        "hostSettings()",
        "hostSettingKept(\"App\")",
        "hostSettingOverride(\"App\", {})",
    ] {
        let code = refused(&format!("export fn port(): any => {call}"));
        assert!(
            matches!(code.as_str(), "KS_GRANT" | "KS_CALL"),
            "{call} {code}"
        );
    }
    // Neither does the application, past its library.
    project.write("main.kscript", "echo hostSetting(\"PORT\")");
    let error = project.fails(&["check", "main.kscript", "--json"]);
    assert!(
        ["KS_GRANT", "KS_CALL"].contains(&error["code"].as_str().unwrap()),
        "{error}"
    );
}

#[cfg(feature = "testing")]
#[test]
fn a_test_sees_its_own_values_and_gives_others_for_one_case() {
    let project = Project::new("test", "");
    project.manifest(json!({"settings":{"name":"json"},"environments":{
        "test":{"settings":{"port":7}},"local":{"settings":{"port":8},"default":true}}}));
    project.write(".env", "NAME=mine\n");
    project.write(".env.local", "NAME=mine\n");
    project.write(".env.test", "TOKEN=for-tests\n");
    printed(&project.cli(&["lock", "main.kscript", "--env", "dev"]));
    let block = "import \"acme/settings\" as settings\nsettings App {\n    port: int = 1\n    name: string\n    token: hidden string\n}\n";
    let test = r#"fn testGiven() {
    assert(App.port == 7 and App.name == "json" and settings.environment() == "test")
    assert(App.token->reveal() == "for-tests")
}
fn testOther() {
    settings.override(App, {port: 9, token: "other"})
    assert(App.port == 9 and App.name == "json")
    assert(App.token->reveal() == "other")
}
fn testOtherIsGone() { assert(App.port == 7) }
"#;
    let run = |source: &str| {
        project.write("main.test.kscript", &format!("{block}{source}"));
        let mut command = project.command(env!("CARGO_BIN_EXE_kscript"));
        let command = command.env("NAME", "shell");
        command
            .args(["test", "main.test.kscript"])
            .output()
            .unwrap()
    };
    let output = run(test);
    assert!(output.status.success(), "{output:?}");
    let refused = run("fn testWrong() { settings.override(App, {prot: 9}) }\n");
    assert!(!refused.status.success(), "{refused:?}");
    assert!(String::from_utf8_lossy(&refused.stdout).contains("KS_SETTING"));
    fs::remove_file(project.0.join(".env.test")).unwrap();
    let missing = run("fn testNone() { assert(App.port == 7) }\n");
    let missing: Value = serde_json::from_slice(&missing.stdout).unwrap();
    let found = &missing["result"]["cases"][0]["diagnostic"];
    assert_eq!(found["code"], "KS_SETTING");
    assert_eq!(
        found["problems"],
        json!([{"field":"token","variable":"TOKEN","reason":"missing"}])
    );
    // Outside a test nothing gives another value.
    project.write(
        "main.kscript",
        &format!("{block}settings.override(App, {{port: 9}})\n"),
    );
    assert_eq!(
        project.fails(&["lock", "main.kscript"])["code"],
        "KS_TEST_ONLY"
    );
}

#[test]
fn an_environment_is_chosen_for_a_reason_or_not_at_all() {
    let main = "echo settings.environment()\necho settings.reason()";
    let project = Project::new("choice", main);
    let expect = |args: &[&str], name: &str, reason: &str| {
        assert_eq!(project.runs(args), [name, reason]);
        let output = project.cli(&[&["main.kscript", "--json"], args].concat());
        let all: Value = serde_json::from_slice(&output.stdout).unwrap();
        let said = all["result"]["environment"].as_str();
        assert_eq!(said.unwrap_or("null"), name);
        assert_eq!(all["result"]["reason"].as_str().unwrap_or("none"), reason);
    };
    expect(&[], "null", "none");
    project.write(".env.local", "");
    expect(&[], "local", "file");
    fs::remove_file(project.0.join(".env.local")).unwrap();
    // Nobody lands in production without saying so.
    project.manifest(json!({"environments":{"production":{}}}));
    project.write(".env.production", "");
    expect(&[], "null", "none");
    expect(&["--env", "production"], "production", "flag");
    let marked = json!({"environments":{"production":{"default":true}}});
    project.manifest(marked);
    assert_eq!(project.fails(&["main.kscript"])["code"], "KS_MANIFEST");
    project.manifest(json!({"environments":{"staging":{}}}));
    expect(&[], "staging", "sole");
    let two = json!({"staging":{},"demo":{}});
    project.manifest(json!({"environments":two}));
    expect(&[], "null", "none");
    project.write(".env.staging", "");
    project.write(".env.demo", "");
    let unclear = project.fails(&["main.kscript"]);
    assert_eq!(unclear["code"], "KS_ENV_CHOICE");
    assert_eq!(unclear["names"], json!(["demo", "staging"]));
    project.write(".env", "KSCRIPT_ENV=demo\n");
    expect(&[], "demo", "dotenv");
    expect(&["--env", "staging"], "staging", "flag");
    fs::remove_file(project.0.join(".env")).unwrap();
    project.manifest(json!({"environments":{"staging":{"default":true},"demo":{}}}));
    expect(&[], "staging", "default");
    expect(&["--env", "none"], "null", "none");
    // A choice that cannot be read is not another one.
    project.write(".env", "PORT=1\nKSCRIPT_ENV=\"demo\n");
    let unread = project.fails(&["main.kscript"]);
    assert_eq!(
        [&unread["code"], &unread["from"]],
        ["KS_SETTING", ".env"],
        "{unread}"
    );
    assert_eq!(unread["line"], 2);
    expect(&["--env", "demo"], "demo", "flag");
    project.write(".env", "KSCRIPT_ENV=none\n");
    expect(&[], "null", "none");
    fs::remove_file(project.0.join(".env")).unwrap();
    let unknown = project.fails(&["main.kscript", "--env", "other"]);
    assert_eq!(unknown["code"], "KS_ENVIRONMENT");
    assert_eq!(unknown["names"], json!(["demo", "staging"]));
}

#[test]
fn a_lock_holds_names_and_a_strict_start_refuses_another_setting() {
    let project = Project::new("lock", NEEDS);
    project.write(".env", &format!("TOKEN={SECRET}\nMAIL_FROM=x\n"));
    project.lock();
    let lock: Value =
        serde_json::from_slice(&fs::read(project.0.join("kscript.lock")).unwrap()).unwrap();
    let names = lock["settings"].as_array().unwrap().iter();
    let names: Vec<_> = names
        .map(|s| {
            (
                s["variable"].as_str().unwrap(),
                s["hidden"] == true,
                s["required"] == true,
            )
        })
        .collect();
    let expected = [
        ("PORT", false, false),
        ("TOKEN", true, true),
        ("MAIL_FROM", false, true),
        ("MAIL_WAIT", false, false),
    ];
    assert_eq!(names, expected);
    printed(&project.cli(&["run", "main.kscript", "--locked"]));
    let source = fs::read_to_string(project.0.join("main.kscript")).unwrap();
    project.write("main.kscript", &source.replace("port: int", "door: int"));
    let error = project.fails(&["run", "main.kscript", "--locked"]);
    assert_eq!(error["code"], "KS_LOCK_DRIFT");
    // An edit of one's own refreshes it.
    printed(&project.cli(&["main.kscript"]));
    printed(&project.cli(&["run", "main.kscript", "--locked"]));
}

#[test]
fn a_delegated_package_reads_its_one_name_from_the_same_files() {
    let project = Project::new(
        "delegated",
        "import \"acme/other\" as other\necho other.token()",
    );
    project.write("other/kscript.json", &library("acme/other"));
    project.write(
        "other/index.kscript",
        "export fn token(): string? => hostEnv(\"TOKEN\")",
    );
    project.manifest(json!({"dependencies":{
        "acme/settings":{"path":"settings","host":["settings"]},
        "acme/other":{"path":"other","host":["env:TOKEN"]}}}));
    project.lock();
    let run = |args: &[&str]| {
        let mut command = project.command(env!("CARGO_BIN_EXE_kscript"));
        command.arg("main.kscript").args(args).env("TOKEN", "shell");
        command.output().unwrap()
    };
    assert_eq!(failure(&run(&[]))["code"], "KS_GRANT");
    project.write(".env", "TOKEN=file\n");
    assert_eq!(printed(&run(&[])), ["file"]);
    assert_eq!(printed(&run(&["--read-env", "TOKEN"])), ["shell"]);
}

#[test]
fn a_site_listens_where_its_kscript_json_says() {
    let port = {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        free.local_addr().unwrap().port()
    };
    let project = Project::new("port", "import \"acme/web\" as web\nlet _ = web.next()");
    project.write("web/kscript.json", &library("acme/web"));
    project.write(
        "web/index.kscript",
        r#"export fn next(): map => hostSocket({"op": "next"})"#,
    );
    let manifest = |more: Value| {
        let mut all = json!({"dependencies":{
            "acme/settings":{"path":"settings","host":["settings"]},
            "acme/web":{"path":"web","host":["listen"]}}});
        for (key, value) in more.as_object().unwrap() {
            all[key] = value.clone();
        }
        project.manifest(all);
    };
    let listens = |args: &[&str]| {
        project.lock();
        let mut command = project.command(env!("CARGO_BIN_EXE_kscript"));
        let mut child = command
            .args(["serve", "main.kscript"])
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut log = BufReader::new(child.stderr.take().unwrap()).lines();
        let _stop = Stop(child);
        listening(&mut log)
    };
    manifest(json!({"http":{"port":port}}));
    assert_eq!(listens(&[]), Some(port));
    manifest(json!({"http":{"port":1},"environments":{"staging":{"port":port}}}));
    assert_eq!(listens(&["--env", "staging"]), Some(port));
    for wrong in [json!("80"), json!(0), json!(65536), json!("0.0.0.0:80")] {
        manifest(json!({"http":{"port":wrong}}));
        let error = project.fails(&["check", "main.kscript", "--json"]);
        assert_eq!(
            [&error["code"], &error["key"]],
            ["KS_MANIFEST", "/http/port"]
        );
    }
}

#[test]
fn a_wrong_manifest_says_where_and_what_was_meant() {
    let project = Project::new("manifest", "");
    let wrong = |text: &str, key: &str, reason: &str, suggest: Option<&str>| {
        project.write("kscript.json", text);
        let error = project.fails(&["check", "main.kscript", "--json"]);
        assert_eq!(error["code"], "KS_MANIFEST", "{error}");
        assert_eq!([&error["key"], &error["reason"]], [key, reason], "{error}");
        assert_eq!(error["suggestion"].as_str(), suggest, "{error}");
        assert_eq!(error["span"]["line"], error["line"], "{error}");
        error["line"].as_u64().unwrap()
    };
    let head = "{\n  \"schemaVersion\": 1,\n";
    let at = |rest: &str| format!("{head}{rest}\n}}");
    let line = wrong(
        &at("  \"dependancies\": {}"),
        "/dependancies",
        "unknown",
        Some("dependencies"),
    );
    assert_eq!(line, 3);
    wrong(&at("  \"exports\": {}"), "/exports", "notHere", None);
    wrong(&at("  \"dependencies\": []"), "/dependencies", "type", None);
    wrong(
        &at("  \"dependencies\": {},\n  \"dependencies\": {}"),
        "/dependencies",
        "duplicate",
        None,
    );
    let package = |fields: &str| {
        at(&format!(
            "  \"dependencies\": {{\n    \"acme/math\": {{{fields}}}\n  }}"
        ))
    };
    let line = wrong(
        &package("\"path\": \"math\", \"hots\": []"),
        "/dependencies/acme~1math/hots",
        "unknown",
        Some("host"),
    );
    assert_eq!(line, 4);
    wrong(
        &package("\"path\": \"math\", \"host\": [\"ask\", \"screne\"]"),
        "/dependencies/acme~1math/host/1",
        "value",
        None,
    );
    // Only the key that is unknown is called so.
    wrong(
        &package(
            "\"path\": \"math\", \"write\": true, \"edit\": true, \"handlers\": true, \"hots\": []",
        ),
        "/dependencies/acme~1math/hots",
        "unknown",
        Some("host"),
    );
    wrong(&at("  \"app\": \"Notes\""), "/app", "type", None);
    wrong(&at("  \"kind\": \"thing\""), "/kind", "value", None);
    wrong("{\"schemaVersion\": 2}", "/schemaVersion", "value", None);
    // With several wrong values it is the first.
    let several =
        "  \"main\": \"../x.kscript\",\n  \"paths\": {\"a\": \"../b\"},\n  \"http\": {\"port\": 0}";
    wrong(&at(several), "/main", "value", None);
    let several = "  \"dependencies\": {\n    \"acme/a\": {\"path\": \"a\", \"host\": [\"x\"]},\n    \"acme/b\": {\"path\": \"b\", \"host\": [\"x\"]}\n  }";
    let line = wrong(&at(several), "/dependencies/acme~1a/host/0", "value", None);
    assert_eq!(line, 4);
    // Beside a setting only the place is told, not the line.
    let text =
        format!("{{\"schemaVersion\": 1, \"settings\": {{\"a\": \"{SECRET}\"}}, \"mian\": 1}}");
    project.write("kscript.json", &text);
    let output = project.cli(&["check", "main.kscript"]);
    let said = [output.stdout, output.stderr].concat();
    let said = String::from_utf8(said).unwrap();
    assert!(said.contains("KS_MANIFEST") && !said.contains(SECRET));
}

#[cfg(feature = "ide")]
#[test]
fn a_run_environment_gives_its_values_to_the_program() {
    crate::support::needs_released_catalogue!();
    let main = format!("{APP}\necho settings.reason()");
    let project = Project::new("launch", &main);
    project.manifest(json!({"settings":{"port":2,"name":"json"},"environments":{"plain":{}}}));
    printed(&project.cli(&["lib", "add", "kscript/run"]));
    let environments = |build: &str| {
        let source = format!(
            "import \"kscript/run\" as environment\nenvironment local(default) {{ fn build(setup: Setup) => setup->run(entry: \"main.kscript\"){build} }}\nenvironment staging {{ fn build(setup: Setup) => setup->run(entry: \"main.kscript\") }}\n"
        );
        project.write("environments.kscript", &source);
        printed(&project.cli(&["deploy", "--lock"]));
        project.lock();
    };
    let runs = |args: &[&str]| {
        let output = project.cli(&[&["run"], args].concat());
        assert!(output.status.success(), "{output:?}");
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        let text = result["result"]["output"].as_str().unwrap().to_owned();
        text.lines().map(str::to_owned).collect::<Vec<_>>()
    };
    environments("->env(set: {PORT: \"5\"})->config({port: 3, name: \"config\"})");
    let expected = [
        "5",
        "config",
        "local",
        "port=env(set:)",
        "name=config",
        "default",
    ];
    assert_eq!(runs(&[]), expected);
    // Its own file is weaker than what the environment sets.
    project.write(".env.local", "PORT=6\nNAME=file\n");
    let expected = [
        "5",
        "file",
        "local",
        "port=env(set:)",
        "name=.env.local",
        "file",
    ];
    assert_eq!(runs(&[]), expected);
    let staging = runs(&["--env", "staging"]);
    assert_eq!(staging[..3], ["2", "json", "staging"]);
    // A name that only kscript.json has needs no launch setup.
    let plain = runs(&["main.kscript", "--env", "plain"]);
    assert_eq!([&plain[2], &plain[5]], ["plain", "flag"]);
    // A program of its own carries what the environment sets, and no file.
    for app in project.built(&["--env", "local"]) {
        let all = printed(&project.command(&app).output().unwrap());
        assert_eq!(all[..3], ["5", "config", "local"]);
    }
    let refused = |build: &str| {
        environments(build);
        let error = project.fails(&["run", "--env", "local", "--plan"]);
        assert_eq!(error["code"], "KS_SETTING", "{error}");
        [error["field"].clone(), error["reason"].clone()]
    };
    assert_eq!(refused("->env(set: {PORT: \"x\"})"), ["port", "invalid"]);
    assert_eq!(refused("->config({prt: 1})"), ["prt", "unknownKey"]);
    let secret = main.replace("name: string?", "name: hidden string?");
    project.write(
        "main.kscript",
        &format!("import \"acme/settings\" as settings\n{secret}\n"),
    );
    let text = fs::read_to_string(project.0.join("kscript.json")).unwrap();
    // No lock covers the values, so none is written again for one.
    project.write("kscript.json", &text.replace("\"name\": \"json\",", ""));
    let set = format!("->env(set: {{NAME: \"{SECRET}\"}})");
    assert_eq!(refused(&set), ["name", "secretInFile"]);
}

#[cfg(feature = "ide")]
#[test]
fn a_site_of_an_environment_takes_a_changed_setting() {
    crate::support::needs_released_catalogue!();
    takes_a_changed_setting(true);
}

#[cfg(feature = "ide")]
#[test]
fn a_served_site_takes_a_changed_setting() {
    takes_a_changed_setting(false);
}

/// One that is wrong never replaces the program that runs.
#[cfg(feature = "ide")]
fn takes_a_changed_setting(managed: bool) {
    use std::io::{Read, Write};
    let main = r#"import "acme/web" { next, reply }
settings App { port: int = 1 }
let _ = next()
let sent = reply("HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nport={App.port}.")"#;
    let project = Project::new(if managed { "managed" } else { "served" }, main);
    project.write("web/kscript.json", &library("acme/web"));
    let web = r#"export fn next(): string => hostReceive("\r\n\r\n")
export fn reply(text: string): bool => hostSend(text)"#;
    project.write("web/index.kscript", web);
    project.manifest(json!({"settings":{"port":2},"dependencies":{
        "acme/settings":{"path":"settings","host":["settings"]},
        "acme/web":{"path":"web","host":["listen"]}}}));
    if managed {
        printed(&project.cli(&["lib", "add", "kscript/run"]));
        let source = "import \"kscript/run\" as environment\nenvironment local(default) { fn build(setup: Setup) => setup->run(as: site, port: 8080, entry: \"main.kscript\", reload: true) }\n";
        project.write("environments.kscript", source);
        printed(&project.cli(&["deploy", "--lock"]));
    }
    project.lock();
    let manifest = fs::read_to_string(project.0.join("kscript.json")).unwrap();
    let mut command = project.command(env!("CARGO_BIN_EXE_kscript"));
    let mut child = command
        .args(if managed {
            ["run", "--listen", "127.0.0.1:0"].as_slice()
        } else {
            ["serve", "main.kscript", "--listen", "127.0.0.1:0", "--dev"].as_slice()
        })
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut log = BufReader::new(child.stderr.take().unwrap()).lines();
    let _stop = Stop(child);
    let address = format!("127.0.0.1:{}", listening(&mut log).unwrap());
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        log.map_while(Result::ok).for_each(|line| {
            let _ = tell.send(line);
        })
    });
    let answers = || {
        let mut client = std::net::TcpStream::connect(&address).unwrap();
        let limit = Some(std::time::Duration::from_secs(5));
        client.set_read_timeout(limit).unwrap();
        client.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
        let mut reply = String::new();
        let _ = client.read_to_string(&mut reply);
        reply
    };
    let becomes = |port: &str| {
        let expected = format!("port={port}.");
        let mut all = (0..100).map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            answers()
        });
        assert!(all.any(|reply| reply.ends_with(&expected)), "{port}");
    };
    let file = if managed { ".env.local" } else { ".env" };
    becomes("2");
    project.write(
        "kscript.json",
        &manifest.replace("\"port\": 2", "\"port\": 3"),
    );
    becomes("3");
    project.write(file, "PORT=4\n");
    becomes("4");
    // A wrong value never replaces the program that runs.
    project.write(file, &format!("PORT={SECRET}\n"));
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(answers().ends_with("port=4."));
    let wait = std::time::Duration::from_secs(20);
    let mut lines = std::iter::from_fn(|| told.recv_timeout(wait).ok());
    assert!(lines.any(|line| {
        assert!(!line.contains(SECRET));
        line.contains("KS_SETTING")
    }));
    assert!(answers().ends_with("port=4."));
}

#[test]
fn a_changed_copy_of_the_library_has_no_settings() {
    let project = Project::new("copy", "settings App { port: int = 1 }\necho App.port");
    project.write("settings/kscript.json", &library("kscript/settings"));
    let main = fs::read_to_string(project.0.join("main.kscript")).unwrap();
    project.write("main.kscript", &main.replace("acme/", "kscript/"));
    let dependencies = |entry: Value| {
        project.manifest(json!({"dependencies":{"kscript/settings":entry}}));
        project.fails(&["check", "main.kscript", "--json"])["code"].clone()
    };
    let plain = dependencies(json!({"path":"settings"}));
    assert_eq!(plain, "KS_CATALOG_INCOMPATIBLE");
    let granted = dependencies(json!({"path":"settings","host":["settings"]}));
    assert_eq!(granted, "KS_MANIFEST");
}

#[test]
fn another_file_and_a_bundle_share_one_block() {
    let main = r#"import "./config.kscript" as config
import "acme/site" as web
let app = config.App
let level = config.Other.level
echo [app.port + 1, config.App.mail.from, level]->join(" ")
echo web.settings.sources(config.App)->join(" ")"#;
    let project = Project::new("files", main);
    let config = r#"import "acme/site" as web
export settings App(prefix: "shop") {
    port: int = 1
    mail: Mail
}
export settings Other { level: Level = Level.low }
export interface Mail { from: string }
export enum Level { low, high }"#;
    project.write("config.kscript", config);
    project.write(
        "site/index.kscript",
        r#"export import "acme/settings" as settings"#,
    );
    let mut site: Value = serde_json::from_str(&library("acme/site")).unwrap();
    site["dependencies"] = json!({"acme/settings":{"shared":true}});
    project.write("site/kscript.json", &site.to_string());
    project.manifest(json!({"settings":{"shop":{"port":2}},"dependencies":{
        "acme/settings":{"path":"settings","host":["settings"]},
        "acme/site":{"path":"site"}}}));
    project.write(".env", "SHOP_MAIL_FROM=a@b.test\nLEVEL=high\n");
    project.lock();
    let output = project.cli(&["main.kscript"]);
    assert_eq!(
        printed(&output),
        ["3 a@b.test high", "port=kscript.json mail.from=.env"]
    );
}

#[cfg(feature = "lsp")]
#[test]
fn the_editor_knows_the_fields_of_a_block() {
    let project = Project::new(
        "editor",
        "settings App { port: int = 1 }\nfn one() {}\necho App.",
    );
    let source = fs::read_to_string(project.0.join("main.kscript")).unwrap();
    let at = source.rfind("App.").unwrap() + 4;
    project.write("main.kscript", &source.replace("App.\n", "App\n"));
    project.lock();
    project.write("main.kscript", &source);
    let output = project.cli(&["complete", "main.kscript", &at.to_string()]);
    assert!(output.status.success(), "{output:?}");
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["result"]["items"], json!(["port"]));
}

#[test]
fn every_setting_can_be_listed_without_its_secret() {
    let project = Project::new("listed", NEEDS);
    project.manifest(
        json!({"settings":{"mail":{"from":"a@b.test"}},"environments":{
        "local":{"default":true},"staging":{"settings":{"port":3}}}}),
    );
    project.write(".env.local", &format!("TOKEN={SECRET}\n"));
    project.lock();
    let listed = |args: &[&str]| {
        let output = project.cli(&[&["env", "main.kscript"], args].concat());
        assert!(output.status.success(), "{output:?}");
        unseen(&output);
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        result["result"].clone()
    };
    let local = listed(&[]);
    assert_eq!([&local["environment"], &local["reason"]], ["local", "file"]);
    let names = local["environments"].as_array().unwrap().iter();
    let names: Vec<_> = names
        .map(|e| (&e["name"], &e["default"], &e["file"]))
        .collect();
    let (yes, no) = (json!(true), json!(false));
    assert_eq!(
        names,
        [(&json!("local"), &yes, &yes), (&json!("staging"), &no, &no)]
    );
    let states = |all: &Value| -> Vec<_> {
        let all = all["settings"].as_array().unwrap().iter();
        all.map(|s| (s["state"].clone(), s["from"].clone(), s["value"].clone()))
            .collect()
    };
    assert_eq!(
        states(&local)[..3],
        [
            (json!("set"), json!("default"), json!(1)),
            (json!("set"), json!(".env.local"), Value::Null),
            (json!("set"), json!("kscript.json"), json!("a@b.test")),
        ]
    );
    // A name that only a file gives can be chosen, so it is listed. The sample
    // that a repository shares is no environment.
    project.write(".env.preview", "");
    project.write(".env.example", "TOKEN=\n");
    let preview = listed(&["--env", "preview"]);
    let names = preview["environments"].as_array().unwrap().iter();
    let names: Vec<_> = names.map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["local", "preview", "staging"]);
    assert_eq!(preview["environments"][1]["from"], ".env.preview");
    let staging = states(&listed(&["--env", "staging"]));
    assert_eq!(
        staging[0],
        (json!("set"), json!("kscript.json staging"), json!(3))
    );
    assert_eq!(staging[1], (json!("missing"), Value::Null, Value::Null));
}

#[test]
fn programs_in_folders_have_the_files_and_the_lock_of_their_project() {
    let project = Project::new("folders", "settings App { port: int = 1 }\necho App.port");
    let tool =
        "import \"acme/settings\" as settings\nsettings Tool { name: string }\necho Tool.name\n";
    project.write("scripts/tool.kscript", tool);
    project.write(".env", "NAME=root\n");
    project.write("scripts/.env", "NAME=beside\n");
    project.lock();
    printed(&project.cli(&["lock", "scripts/tool.kscript"]));
    let strict = |file: &str| project.cli(&[file, "--locked"]);
    assert_eq!(printed(&strict("scripts/tool.kscript")), ["root"]);
    assert_eq!(printed(&strict("main.kscript")), ["1"]);
    let lock = fs::read(project.0.join("kscript.lock")).unwrap();
    let lock: Value = serde_json::from_slice(&lock).unwrap();
    let variable = |program: &str| lock["settings"][program][0]["variable"].clone();
    assert_eq!(variable("main.kscript"), "PORT");
    assert_eq!(variable("scripts/tool.kscript"), "NAME");
    // Each program answers for its own names.
    project.write("scripts/tool.kscript", &tool.replace("name", "label"));
    let refused = failure(&strict("scripts/tool.kscript"));
    assert_eq!(refused["code"], "KS_LOCK_DRIFT");
    assert_eq!(printed(&strict("main.kscript")), ["1"]);
}

#[cfg(feature = "testing")]
#[test]
fn a_test_gets_a_variable_that_its_run_allows() {
    let project = Project::new("allowed", "");
    let test = "import \"acme/settings\" as settings\nsettings App { name: string = \"none\" }\n\
        fn testName() { assert(App.name == \"shell\") }\n";
    project.write("main.test.kscript", test);
    printed(&project.cli(&["lock", "main.kscript", "--env", "dev"]));
    printed(&project.cli(&["lock", "--tests"]));
    let passes = |args: &[&str]| {
        let mut command = project.command(env!("CARGO_BIN_EXE_kscript"));
        let command = command.arg("test").args(args).env("NAME", "shell");
        command.output().unwrap().status.success()
    };
    assert!(!passes(&[]));
    assert!(passes(&["--read-env", "NAME"]));
}

#[cfg(feature = "testing")]
#[test]
fn the_program_that_a_test_asks_has_the_settings_of_tests() {
    let main = "import \"./own.kscript\" as own\nimport \"acme/web\" as web\n\
        web.next()\nweb.reply(own.App.name)";
    let project = Project::new("asked", main);
    let own = "import \"acme/settings\" as settings\n\
        export settings App { name: string, port: int = 1 }\n";
    project.write("own.kscript", own);
    for (name, source) in [
        (
            "acme/web",
            "export fn next(): string => hostReceive(\"\\r\\n\\r\\n\")\n\
             export fn reply(text: string): bool => \
             hostSend(\"HTTP/1.1 200 X\\r\\nContent-Length: 5\\r\\n\\r\\n\" + text)\n",
        ),
        (
            "kscript/test-app",
            "export fn get(): map => hostTestRequest(\"GET / HTTP/1.1\\r\\nHost: test\\r\\n\\r\\n\")\n",
        ),
    ] {
        project.write(&format!("{name}/kscript.json"), &library(name));
        project.write(&format!("{name}/index.kscript"), source);
    }
    project.manifest(json!({"main":"main.kscript","dependencies":{
        "acme/settings":{"path":"settings","host":["settings"]},
        "acme/web":{"path":"acme/web","host":["listen"]},
        "kscript/test-app":{"path":"kscript/test-app"}}}));
    project.write(".env", "NAME=wrong\n");
    project.write(".env.test", "NAME=probe\n");
    let test = "import \"./own.kscript\" as own\nimport \"acme/settings\" as settings\n\
        import \"kscript/test-app\" as app\nfn testAsk() {\n    \
        settings.override(own.App, {port: 9})\n    \
        assert(app.get().body->utf8Text() == \"probe\")\n    \
        assert(own.App.port == 9)\n}\n";
    project.write("main.test.kscript", test);
    printed(&project.cli(&["lock", "--env", "dev"]));
    printed(&project.cli(&["lock", "--tests"]));
    let output = project.cli(&["test"]);
    assert!(output.status.success(), "{output:?}");
}

/// A program carries what its environment sets. What is left has names, which
/// the deployment lists and every target has to pass on.
#[cfg(feature = "ide")]
#[test]
fn a_deployment_names_what_the_program_carries_and_what_the_server_gives() {
    crate::support::needs_released_catalogue!();
    let main = r#"interface Mail { from: string, host: string = "x" }
settings App { name: string, port: int = 80, debug: bool = false, size: int = 1, databaseUrl: hidden string, token: hidden string?, mail: Mail? }"#;
    let project = Project::new("deploy", main);
    project.manifest(
        json!({"settings":{"size":2},"environments":{"production":{"settings":{"port":3}}}}),
    );
    for package in ["kscript/run", "kscript/docker", "kscript/kubernetes"] {
        printed(&project.cli(&["lib", "add", package]));
    }
    let header = "import \"kscript/run\" as environment\nimport \"kscript/docker\" as docker\nimport \"kscript/kubernetes\" as kubernetes\nfn image() => \"registry.example.org/acme/shop@sha256:\" + \"a\"->repeat(64)\n";
    let to = |target: &str, steps: &str| {
        let source = format!(
            "{header}environment production {{\n    run(as: site, entry: \"main.kscript\", port: 8080)\n    {steps}\n    deploy(to: {target})\n}}\n"
        );
        project.write("environments.kscript", &source);
        printed(&project.cli(&["deploy", "--lock"]));
    };
    let environments = |steps: &str| to("docker(image: image())", steps);
    // The files of this machine are no part of a deployment.
    project.write(".env.production", &format!("DATABASE_URL={SECRET}\n"));
    project.write(".env", &format!("TOKEN={SECRET}\nPORT=x\n"));
    let plan = |args: &[&str]| {
        let output =
            project.cli(&[&["deploy", "--env", "production", "--plan"][..], args].concat());
        assert!(output.status.success(), "{output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(!text.contains(SECRET));
        serde_json::from_str::<Value>(&text).unwrap()["result"].clone()
    };
    // A target that sends what env(set:) gives.
    let sends = "kubernetes(image: image(), context: \"shop\", secrets: [\"DATABASE_URL\"])";
    to(
        sends,
        "env(set: {NAME: \"Tea\"})\n    config({debug: true})",
    );
    let found = plan(&[]);
    assert_eq!(
        found["settings"],
        json!({"carried":["DEBUG","NAME","PORT","SIZE"],"server":["DATABASE_URL"],
            "optional":["MAIL_FROM","MAIL_HOST","TOKEN"]})
    );
    // The target treats the name like one of env(require:).
    environments("config({name: \"Tea\"})");
    assert_eq!(plan(&[])["required"], json!(["DATABASE_URL"]));
    // A group with one value needs the rest of it.
    environments("config({name: \"Tea\", mail: {host: \"y\"}})");
    let found = plan(&[]);
    assert_eq!(found["required"], json!(["DATABASE_URL", "MAIL_FROM"]));
    assert_eq!(found["settings"]["server"], found["required"]);
    // A value that is wrong or a secret stops the plan, not the server.
    for (steps, field, reason) in [
        (
            format!("config({{name: \"a\", databaseUrl: \"{SECRET}\"}})"),
            "databaseUrl",
            "secretInFile",
        ),
        (
            format!("env(set: {{TOKEN: \"{SECRET}\"}})"),
            "token",
            "secretInFile",
        ),
        ("config({nmae: \"a\"})".into(), "nmae", "unknownKey"),
        ("env(set: {PORT: \"x\"})".into(), "port", "invalid"),
    ] {
        to(sends, &steps);
        let error = project.fails(&["deploy", "--env", "production", "--plan"]);
        assert_eq!(error["code"], "KS_SETTING", "{error}");
        assert_eq!(
            [&error["field"], &error["reason"]],
            [field, reason],
            "{error}"
        );
    }
    // A list has no variable, so a server can never give it.
    project.write(
        "main.kscript",
        "import \"acme/settings\" as settings\nsettings App { hosts: list<string> }\n",
    );
    let text = fs::read_to_string(project.0.join("kscript.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&text).unwrap();
    for key in ["settings", "environments"] {
        manifest.as_object_mut().unwrap().remove(key);
    }
    project.write("kscript.json", &manifest.to_string());
    printed(&project.cli(&["lib", "get"]));
    environments("env(require: [\"OTHER\"])");
    let error = project.fails(&["deploy", "--env", "production", "--plan"]);
    assert_eq!(
        [&error["code"], &error["field"], &error["reason"]],
        ["KS_SETTING", "hosts", "missing"]
    );
    // An application without settings has the plan it always had.
    project.write("main.kscript", "echo 1\n");
    let found = plan(&[]);
    assert_eq!(found["required"], json!(["OTHER"]));
    assert!(found.get("settings").is_none(), "{found}");
}

/// The folder of a script says nothing about its environment.
#[cfg(feature = "ide")]
#[test]
fn a_script_in_a_folder_runs_in_the_environments_of_its_project() {
    crate::support::needs_released_catalogue!();
    let main =
        "settings App { port: int = 80 }\necho App.port\necho settings.environment() ?? \"none\"";
    let project = Project::new("folder", main);
    printed(&project.cli(&["lib", "add", "kscript/run"]));
    let source = "import \"kscript/run\" as environment\nenvironment local(default) {\n    run(entry: \"main.kscript\")\n    env(set: {PORT: \"5\"})\n}\nenvironment staging(extends: local) { env(set: {PORT: \"6\"}) }\n";
    project.write("environments.kscript", source);
    printed(&project.cli(&["deploy", "--lock"]));
    let text = fs::read_to_string(project.0.join("main.kscript")).unwrap();
    project.write("jobs/import.kscript", &text);
    project.lock();
    printed(&project.cli(&["lock", "jobs/import.kscript"]));
    let file = "jobs/import.kscript";
    assert_eq!(printed(&project.cli(&[file]))[..2], ["5", "local"]);
    assert_eq!(
        printed(&project.cli(&[file, "--env", "staging"]))[..2],
        ["6", "staging"]
    );
    let app = format!("app{}", std::env::consts::EXE_SUFFIX);
    let args = ["build", file, "--env", "staging", "--out", &app, "--locked"];
    assert!(project.cli(&args).status.success());
    let run = project.command(project.0.join(&app)).output().unwrap();
    assert_eq!(printed(&run)[..2], ["6", "staging"]);
    // The CLI's own profiles stay valid for any script.
    for file in [file, "main.kscript"] {
        assert_eq!(
            printed(&project.cli(&[file, "--env", "prod"]))[..2],
            ["80", "prod"]
        );
    }
    let error = project.fails(&["run", "--env", "prod"]);
    assert_eq!(error["code"], "KS_COMMAND_TARGET");
    let error = project.fails(&[file, "--env", "nowhere"]);
    assert_eq!(error["names"], json!(["local", "staging"]));
    // A project of its own in that folder has its own environments.
    project.write("jobs/own/kscript.json", "{\"schemaVersion\":1}");
    project.write("jobs/own/main.kscript", "echo 1");
    let own = "jobs/own/main.kscript";
    assert_eq!(printed(&project.cli(&[own])), ["1"]);
    assert_eq!(
        project.fails(&[own, "--env", "staging"])["names"],
        json!([])
    );
}

/// A list has no variable, so a secret in one could only come from a file that
/// other people read.
#[test]
fn a_committed_list_holds_no_secret_and_no_unknown_key() {
    let main = "interface Server { host: string, password?: hidden string }\n\
        interface Mail { from: string = \"d\" }\n\
        settings App {\n    servers: list<Server>\n    mail: Mail\n}\necho App";
    let project = Project::new("nested", main);
    project.manifest(json!({"settings":{"servers":[{"host":"a"}]}}));
    let printed = project.runs(&[]);
    assert!(printed[0].contains("host: a"), "{printed:?}");
    let refused = |settings: Value, key: &str, reason: &str| {
        project.manifest(json!({"settings":settings}));
        let error = project.fails(&["main.kscript"]);
        assert_eq!(error["code"], "KS_SETTING", "{error}");
        assert_eq!([&error["key"], &error["reason"]], [key, reason], "{error}");
    };
    let servers = json!({"servers":[{"host":"a"},{"host":"b","password":SECRET}]});
    refused(servers, "/settings/servers", "secretInFile");
    let servers = json!({"servers":[{"host":"a","pass":SECRET}]});
    refused(servers, "/settings/servers", "unknownKey");
    // One key with a dot is not the group and its field.
    let dotted = json!({"servers":[],"mail.from":SECRET});
    refused(dotted, "/settings/mail.from", "unknownKey");
}

#[test]
fn a_program_holds_no_committed_value_that_it_does_not_declare() {
    let project = Project::new("undeclared", "echo settings.environment()");
    project.manifest(json!({"settings":{"password":SECRET}}));
    project.lock();
    let output = project.cli(&["bytecode", "main.kscript"]);
    assert!(output.status.success(), "{output:?}");
    unseen(&output);
    for app in project.built(&[]) {
        assert!(!has(&app, SECRET));
    }
}

#[test]
fn a_file_that_cannot_be_read_is_named() {
    let project = Project::new("unusable", APP);
    project.lock();
    let refused = |file: &str| {
        let error = project.fails(&["main.kscript"]);
        assert_eq!(
            [&error["code"], &error["from"]],
            ["KS_SETTING", file],
            "{error}"
        );
    };
    fs::create_dir(project.0.join(".env")).unwrap();
    refused(".env");
    fs::remove_dir(project.0.join(".env")).unwrap();
    for text in [&b"PORT=\xff\n"[..], &[b'#'; 70_000]] {
        fs::write(project.0.join(".env"), text).unwrap();
        refused(".env");
    }
    fs::remove_file(project.0.join(".env")).unwrap();
    fs::create_dir(project.0.join(".env.local")).unwrap();
    refused(".env.local");
    fs::remove_dir(project.0.join(".env.local")).unwrap();
    #[cfg(unix)]
    {
        project.write("real", "PORT=9\n");
        std::os::unix::fs::symlink("real", project.0.join(".env")).unwrap();
        refused(".env");
        fs::remove_file(project.0.join(".env")).unwrap();
        // The shell may hold what no setting can.
        use std::os::unix::ffi::OsStringExt;
        for value in [vec![0xff], vec![b'x'; 17_000]] {
            let mut command = project.command(env!("CARGO_BIN_EXE_kscript"));
            let command = command.args(["main.kscript", "--read-env", "NAME"]);
            let command = command.env("NAME", std::ffi::OsString::from_vec(value));
            let error = failure(&command.output().unwrap());
            assert_eq!(error["code"], "KS_SETTING", "{error}");
            assert_eq!(
                error["problems"],
                json!([{"variable":"NAME","reason":"invalid","from":"process"}])
            );
        }
    }
}

#[test]
fn a_package_that_reaches_for_the_settings_is_told_to_take_a_value() {
    let main = "import \"acme/other\" as other\nsettings App { token: hidden string }\n\
        echo other.token()";
    let project = Project::new("reach", main);
    project.write(".env", &format!("TOKEN={SECRET}\n"));
    let mut other: Value = serde_json::from_str(&library("acme/other")).unwrap();
    other["dependencies"] = json!({"acme/settings":{"shared":true}});
    project.write("other/kscript.json", &other.to_string());
    project.manifest(json!({"dependencies":{
        "acme/settings":{"path":"settings","host":["settings"]},
        "acme/other":{"path":"other"}}}));
    for body in [
        "=> settings.texts(\"App\")",
        "{\n    let read = settings.texts\n    return read(\"App\")\n}",
        "=> [\"App\"]->map(settings.texts)",
        "=> settings.sources({name: \"App\"})",
        "=> settings.environment()",
    ] {
        let source =
            format!("import \"acme/settings\" as settings\nexport fn token(): any {body}\n");
        project.write("other/index.kscript", &source);
        let error = project.fails(&["lock", "main.kscript"]);
        let error = match error["code"] == "KS_SETTING" {
            true => error,
            false => project.fails(&["main.kscript"]),
        };
        assert_eq!(
            [&error["code"], &error["reason"]],
            ["KS_SETTING", "package"],
            "{body} {error}"
        );
    }
}

/// The `.env` files are open to a package only for the names that the
/// application allowed it, and to nobody through another package.
#[test]
fn a_package_without_the_delegation_gets_nothing_from_the_files() {
    let project = Project::new(
        "undelegated",
        "import \"acme/other\" as other\necho other.token()",
    );
    for name in ["other", "named"] {
        project.write(
            &format!("{name}/kscript.json"),
            &library(&format!("acme/{name}")),
        );
        project.write(
            &format!("{name}/index.kscript"),
            "export fn token(): string? => hostEnv(\"TOKEN\")",
        );
    }
    project.write(".env", &format!("TOKEN={SECRET}\nPORT=1\n"));
    let allow = |other: Value| {
        project.manifest(json!({"dependencies":{
            "acme/settings":{"path":"settings","host":["settings"]},
            "acme/named":{"path":"named","host":["env:TOKEN"]},
            "acme/other":other}}));
    };
    for other in [
        json!({"path":"other"}),
        json!({"path":"other","host":["clock"]}),
        json!({"path":"other","host":["env:PORT"]}),
    ] {
        // It had the name and a valid lock, and then lost the name.
        allow(json!({"path":"other","host":["env:TOKEN"]}));
        assert_eq!(project.runs(&[]), [SECRET]);
        allow(other.clone());
        for args in [
            &["main.kscript"][..],
            &["main.kscript", "--read-env", "TOKEN"],
            &["check", "main.kscript", "--json"],
        ] {
            project.fails(args);
        }
        let refused = project.fails(&["lock", "main.kscript"]);
        let code = refused["code"].as_str().unwrap();
        assert!(["KS_GRANT", "KS_CALL"].contains(&code), "{other} {code}");
    }
    // The one beside it has the name, and does not hand it on.
    project.write(
        "main.kscript",
        "import \"acme/named\" as named\necho named.token()",
    );
    assert_eq!(project.runs(&[]), [SECRET]);
}

#[test]
fn a_line_that_cannot_be_read_stops_a_delegated_package() {
    let main = "import \"acme/other\" as other\necho other.token()";
    let project = Project::new("line", main);
    project.write("other/kscript.json", &library("acme/other"));
    let source = "export fn token(): string? => hostEnv(\"TOKEN\")";
    project.write("other/index.kscript", source);
    project.manifest(json!({"dependencies":{
        "acme/settings":{"path":"settings","host":["settings"]},
        "acme/other":{"path":"other","host":["env:TOKEN"]}}}));
    project.lock();
    project.write(".env", &format!("NAME=x\nTOKEN=\"{SECRET}\n"));
    for args in [
        &["main.kscript"][..],
        &["main.kscript", "--read-env", "TOKEN"],
    ] {
        let error = project.fails(args);
        assert_eq!(
            [&error["code"], &error["field"], &error["from"]],
            ["KS_SETTING", "TOKEN", ".env"]
        );
        assert_eq!(error["line"], 2);
    }
}

#[test]
fn a_file_of_ones_own_counts_beside_a_declared_production() {
    let project = Project::new("beside", APP);
    project.manifest(json!({"environments":{"production":{"settings":{"port":443}}}}));
    project.write(".env.local", "PORT=5\n");
    let found = project.runs(&[]);
    assert_eq!([&found[0], &found[2]], ["5", "local"]);
}

#[test]
fn an_entry_that_runs_beside_others_reads_a_setting() {
    let main = "settings App { port: int = 1, name: string? }\n\
        let both = parallel { a: App.port, b: App.name }\necho both.a";
    let project = Project::new("parallel", main);
    project.write(".env", "PORT=7\n");
    assert_eq!(project.runs(&[]), ["7"]);
}

#[cfg(feature = "ide")]
#[test]
fn production_runs_only_by_its_name_and_none_means_none() {
    crate::support::needs_released_catalogue!();
    let project = Project::new("named", APP);
    project.write(".env.production", "NAME=live\n");
    printed(&project.cli(&["lib", "add", "kscript/run"]));
    let environments = |mark: &str, more: &str| {
        let block = |name: &str, port: u16| {
            format!(
                "environment {name} {{\n    run(entry: \"main.kscript\")\n    env(set: {{PORT: \"{port}\"}})\n}}\n"
            )
        };
        let source = [
            "import \"kscript/run\" as environment\n",
            &block(&format!("production{mark}"), 443),
            &match more {
                "" => String::new(),
                name => block(name, 5),
            },
        ];
        project.write("environments.kscript", &source.concat());
        printed(&project.cli(&["deploy", "--lock"]));
        project.lock();
    };
    let runs = |args: &[&str]| {
        let all = printed(&project.cli(&[&["main.kscript"], args].concat()));
        [all[0].clone(), all[1].clone(), all[2].clone()]
    };
    for mark in ["", "(default)"] {
        environments(mark, "");
        assert_eq!(runs(&[]), ["1", "null", "null"], "{mark}");
        assert_eq!(
            runs(&["--env", "production"]),
            ["443", "live", "production"]
        );
        let error = project.fails(&["run", "--plan"]);
        assert_eq!(error["code"], "KS_ENV_CHOICE");
    }
    environments("(default)", "staging");
    let error = project.fails(&["main.kscript"]);
    assert_eq!(error["code"], "KS_ENV_CHOICE");
    assert_eq!(error["names"], json!(["production", "staging"]));
    environments("", "local(default)");
    assert_eq!(runs(&[]), ["5", "null", "local"]);
    project.write(".env", "KSCRIPT_ENV='local\n");
    let unread = project.fails(&["main.kscript"]);
    assert_eq!([&unread["code"], &unread["from"]], ["KS_SETTING", ".env"]);
    fs::remove_file(project.0.join(".env")).unwrap();
    // `none` leaves out the setup and the files of every environment.
    project.write(".env.local", "NAME=mine\n");
    assert_eq!(runs(&[]), ["5", "mine", "local"]);
    assert_eq!(runs(&["--env", "none"]), ["1", "null", "null"]);
}
