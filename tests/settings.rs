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
        command.args(args).output().unwrap()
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
            let args = [&["build", "main.kscript", "--out", &name], *kind, args].concat();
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
    assert_eq!(output.status.code(), Some(3), "{output:?}");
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
        "staging":{"settings":{"port":3}}}}));
    project.write(".env.staging", "PORT=5\n");
    // Without a name it is for no environment, whatever this machine has.
    for (args, port, environment) in [
        (&[][..], "2", "null"),
        (&["--env", "staging"], "3", "staging"),
    ] {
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
    assert_eq!(near["suggest"], "from");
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
        let log = BufReader::new(child.stderr.take().unwrap()).lines();
        let found = log
            .map_while(Result::ok)
            .find_map(|line| line.split("127.0.0.1:").nth(1)?.get(..5)?.parse().ok());
        let _ = child.kill();
        let _ = child.wait();
        found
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
        assert_eq!(error["suggest"].as_str(), suggest, "{error}");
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
    wrong(&at("  \"kind\": \"thing\""), "/kind", "value", None);
}
