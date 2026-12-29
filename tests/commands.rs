#![cfg(feature = "ide")]
use crate::support;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
struct Project(PathBuf, Option<PathBuf>);
impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("ks-{}-{}", name, std::process::id()));
        fs::create_dir(&root).unwrap();
        Self(root, None)
    }
    /// Runs this project against `offline`, or the release when one is named.
    fn offline(mut self, offline: support::Catalogue) -> Self {
        self.1 = Some(support::catalogue_for(offline));
        self
    }
    fn invoke(&self, args: &[&str], ok: bool) -> Value {
        let mut reply = self.reply(args, ok);
        if ok {
            reply["result"].take()
        } else {
            reply["diagnostics"][0]["code"].take()
        }
    }
    fn reply(&self, args: &[&str], ok: bool) -> Value {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        if let Some(catalogue) = &self.1 {
            command.env("KSCRIPT_CATALOG", catalogue);
        }
        let output = command
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", self.0.join("home"))
            .env("KSCRIPT_CODE", self.0.join("missing"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.success(), ok, "{args:?} {output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
#[test]
fn explicit_add_never_runs_the_editor_or_package_hooks() {
    let p = Project::new("cmd").offline(support::Catalogue::new().add(support::stand_in::ide()));
    assert_eq!(p.invoke(&["ide", "install"], false), "KS_IDE_DEPENDENCY");
    p.invoke(&["lib", "add", "kscript/ide"], true);
    assert_eq!(p.invoke(&["ide", "install"], false), "KS_EDITOR_MISSING");
    assert_eq!(
        p.invoke(&["ide", "install", "--env", "prod"], false),
        "KS_TOOL_ENVIRONMENT"
    );
    assert_eq!(p.invoke(&["ide", "bad"], false), "KS_IDE_USAGE");
    // Parity rows 14-077, 15-178 and 15-179.
    for editor in ["nvim", "helix", "sublime", "emacs"] {
        let config = p.invoke(&["ide", "config", editor], true);
        let content = config["content"].as_str().unwrap();
        assert!(content.contains("\"lsp\""), "{content}");
        assert!(!content.contains("KSCRIPT,"), "{content}");
    }
    assert_eq!(
        p.invoke(&["ide", "config", "notepad"], false),
        "KS_IDE_USAGE"
    );
    // No editor is found where `KSCRIPT_CODE` names none.
    assert_eq!(p.invoke(&["ide", "list"], true)["editors"], json!([]));
    assert_eq!(p.invoke(&["ide", "uninstall"], false), "KS_EDITOR_MISSING");
    let dir = p.0.join("sample");
    fs::create_dir(&dir).unwrap();
    let manifest = json!({"schemaVersion":1,"kind":"library","name":"acme/demo","version":"0.1.2-rc.1","exports":{".":"index.kscript"},"commands":{"demo":"run"}});
    fs::write(dir.join("kscript.json"), manifest.to_string()).unwrap();
    fs::write(
        dir.join("index.kscript"),
        "export fn run(args: list): map => {args: args}",
    )
    .unwrap();
    p.invoke(&["lib", "add", "./sample"], true);
    fs::write(dir.join("index.kscript"), "echo 'never'").unwrap();
    assert_eq!(
        p.invoke(&["demo", "$one; echo bad"], true),
        json!({"args":["$one; echo bad"]})
    );
    p.invoke(&["lib", "add", "./sample"], false);
    let mut reserved = manifest.clone();
    reserved["commands"] = json!({"ide":"run"});
    fs::write(dir.join("kscript.json"), reserved.to_string()).unwrap();
    p.invoke(&["lib", "add", "./sample"], false);
}
#[test]
fn selection_is_explicit_and_does_not_clobber_local_packages() {
    let p = Project::new("selectors");
    support::needs_released_catalogue!();
    // The catalogue decides the version, so a raise changes nothing here.
    let latest = p.invoke(&["lib", "add", "kscript/test@latest"], true)["version"].clone();
    let version = latest.as_str().unwrap();
    for range in ["^", ""] {
        let id = format!("kscript/test@{range}{version}");
        assert_eq!(p.invoke(&["lib", "add", &id], true)["version"], latest);
    }
    assert_eq!(
        p.invoke(&["lib", "add", "kscript/test@beta"], false),
        "KS_PACKAGE_VERSION"
    );
    fs::write(
        p.0.join("test.test.kscript"),
        "import 'kscript/test' as test\nfn testHello() { test.equal(7, 7) }",
    )
    .unwrap();
    assert_eq!(p.invoke(&["test"], true)["passed"], 1);
    p.invoke(&["lib", "get", "--omit=dev"], true);
    assert_eq!(p.invoke(&["test"], false), "KS_TEST_OMITTED");
    assert_eq!(p.invoke(&["lsp", "--env", "dev"], false), "KS_LSP_OMITTED");
    let path = p.0.join("libraries/kscript-test/src/index.kscript");
    fs::write(&path, "existing").unwrap();
    assert_eq!(
        p.invoke(&["lib", "add", "kscript/test"], false),
        "KS_PACKAGE_CONFLICT"
    );
    assert_eq!(fs::read_to_string(path).unwrap(), "existing");
}

// An add that fails leaves the project as it was, and removes nothing else.
#[test]
fn a_failed_add_leaves_no_package_and_names_the_missing_one() {
    let needs = support::Package::new("kscript/needs", "0.1.0")
        .shared(&["kscript/base"])
        .file(
            "src/index.kscript",
            "import 'kscript/base' as base\nexport fn two(): int => base.one() + 1",
        );
    let base = support::Package::new("kscript/base", "0.1.0-rc.1")
        .file("src/index.kscript", "export fn one(): int => 1");
    let mut p = Project::new("failed-add");
    let without = support::Catalogue::new().add(needs.clone()).build();
    let with = support::Catalogue::new().add(needs).add(base).build();
    p.1 = Some(without.clone());
    let add = |name: &str, catalogue: &Path| {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .env("KSCRIPT_CATALOG", catalogue)
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", p.0.join("home"))
            .current_dir(&p.0)
            .args(["lib", "add", name])
            .output()
            .unwrap();
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        reply["diagnostics"].get(0).cloned().unwrap_or_default()
    };
    let missing = add("kscript/needs", &without);
    assert_eq!(missing["code"], "KS_IMPORT");
    assert_eq!(missing["package"], "kscript/base");
    let left: Vec<_> = fs::read_dir(&p.0).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");

    // A folder that was there before stays, whatever is in it.
    let folder = p.0.join("libraries/kscript-needs");
    fs::create_dir_all(folder.join("src")).unwrap();
    fs::write(folder.join("notes.txt"), "mine").unwrap();
    assert_ne!(add("kscript/needs", &with), Value::Null);
    assert_eq!(
        fs::read_to_string(folder.join("notes.txt")).unwrap(),
        "mine"
    );
    assert!(!p.0.join("libraries/kscript-base").exists());
    fs::remove_dir_all(&folder).unwrap();
    fs::write(p.0.join("libraries/keep.txt"), "mine").unwrap();
    assert_ne!(add("kscript/needs", &without), Value::Null);
    assert!(!folder.exists() && p.0.join("libraries/keep.txt").exists());

    // An installed copy the manifest does not name is not this command's work.
    // The shared package comes along, though it is a prerelease.
    assert_eq!(add("kscript/needs", &with), Value::Null);
    let manifest = p.0.join("kscript.json");
    let mut data: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    for name in ["kscript/base", "kscript/needs"] {
        data["dependencies"].as_object_mut().unwrap().remove(name);
    }
    fs::write(&manifest, data.to_string()).unwrap();
    fs::remove_file(p.0.join("kscript.libs.lock")).unwrap();
    let before = fs::read_to_string(&manifest).unwrap();
    assert_ne!(add("kscript/needs", &without), Value::Null);
    assert!(folder.join("src/index.kscript").exists());
    assert_eq!(fs::read_to_string(&manifest).unwrap(), before);
}

// A copy the manifest pins is no leftover. Removing it would leave a project
// that lost two folders with no way to get either back.
#[test]
fn lost_library_folders_come_back_one_add_at_a_time() {
    let catalogue = |version: &str| {
        let package = |name: &str| {
            support::Package::new(name, version)
                .file("src/index.kscript", "export fn one(): int => 1")
        };
        support::Catalogue::new()
            .add(package("kscript/one"))
            .add(package("kscript/two"))
            .build()
    };
    let p = Project::new("restore-folders");
    let add = |name: &str, libraries: &Path| {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .env("KSCRIPT_CATALOG", libraries)
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", p.0.join("home"))
            .current_dir(&p.0)
            .args(["lib", "add", name])
            .output()
            .unwrap();
        output.status.success()
    };
    let (first, second) = (catalogue("0.1.0"), catalogue("0.2.0"));
    assert!(add("kscript/one", &first) && add("kscript/two", &first));
    let manifest = fs::read_to_string(p.0.join("kscript.json")).unwrap();
    let folder = p.0.join("libraries");
    fs::remove_dir_all(&folder).unwrap();
    // Another version is not the copy the manifest pins, so it does not stay.
    assert!(!add("kscript/one", &second));
    assert!(!folder.exists());
    assert!(!add("kscript/one", &first));
    assert!(folder.join("kscript-one/src/index.kscript").exists());
    assert!(add("kscript/two", &first));
    let after = fs::read_to_string(p.0.join("kscript.json")).unwrap();
    assert_eq!(after, manifest);
}

#[test]
fn a_lost_shared_package_comes_back_with_the_one_that_needs_it() {
    let needs = support::Package::new("kscript/needs", "0.1.0")
        .shared(&["kscript/base"])
        .file(
            "src/index.kscript",
            "import 'kscript/base' as base\nexport fn two(): int => base.one() + 1",
        );
    let base = support::Package::new("kscript/base", "0.1.0")
        .file("src/index.kscript", "export fn one(): int => 1");
    let mut p = Project::new("restore-shared");
    p.1 = Some(support::Catalogue::new().add(needs).add(base).build());
    p.invoke(&["lib", "add", "kscript/needs"], true);
    let manifest = fs::read_to_string(p.0.join("kscript.json")).unwrap();
    fs::remove_dir_all(p.0.join("libraries")).unwrap();
    let reply = p.invoke(&["lib", "add", "kscript/needs"], true);
    let back = reply["installed"].as_array().unwrap();
    assert!(back.iter().all(|item| item["status"] == "added") && back.len() == 2);
    let after = fs::read_to_string(p.0.join("kscript.json")).unwrap();
    assert_eq!(after, manifest);
}

#[test]
fn installed_libraries_pin_both_files_and_reject_unreviewed_edits() {
    let p = Project::new("integrity").offline(support::Catalogue::new());
    for channel in ["rc", "alpha", "preview", "beta"] {
        let spec = format!("kscript/graph@{channel}");
        assert_eq!(
            p.invoke(&["lib", "add", &spec], false),
            "KS_PACKAGE_VERSION"
        );
    }
    support::needs_released_catalogue!();
    let graph = p.invoke(&["lib", "add", "kscript/graph@stable"], true);
    p.invoke(&["lib", "add", "kscript/mask"], true);
    let lock: Value =
        serde_json::from_slice(&fs::read(p.0.join("kscript.libs.lock")).unwrap()).unwrap();
    for key in ["version", "manifestSha256", "sourceSha256"] {
        assert!(graph[key].is_string());
        assert_eq!(lock["packages"]["kscript/graph"][key], graph[key]);
    }
    fs::write(p.0.join("main.kscript"), "import 'kscript/graph' as g\nlet roads = g.docblock('a--b')\necho g.path(roads, 'a', 'b')?.steps").unwrap();
    assert_eq!(p.invoke(&["run", "main.kscript"], true)["output"], "1");
    for file in ["src/index.kscript", "kscript.json"] {
        let path = p.0.join("libraries/kscript-graph").join(file);
        let original = fs::read_to_string(&path).unwrap();
        fs::write(&path, format!("{original}\n")).unwrap();
        for args in [["lib", "get"], ["check", "main.kscript"]] {
            assert_eq!(p.invoke(&args, false), "KS_LOCK_DRIFT");
        }
        fs::write(path, original).unwrap();
    }
}

#[test]
fn developer_tool_declarations_use_the_installed_host_and_respect_labels() {
    let p = Project::new("services").offline(
        support::Catalogue::new()
            .add(support::stand_in::lsp())
            .add(support::stand_in::debug())
            .add(support::stand_in::mcp()),
    );
    let lsp = p.invoke(&["lib", "add", "kscript/lsp"], true);
    // The stand-in, or the release that the catalogue under test holds.
    assert!(
        ["0.3.2", "0.3.3"]
            .map(Value::from)
            .contains(&lsp["version"])
    );
    for id in ["fmt", "debug", "mcp"] {
        let spec = format!("kscript/{id}@^0.1.0");
        assert_eq!(p.invoke(&["lib", "add", &spec], true)["version"], "0.1.0");
    }
    assert!(!p.0.join("libraries").exists());
    let selected = p.invoke(&["lib", "get", "--omit=local"], true);
    assert_eq!(selected["selected"], json!(["kscript/fmt"]));
    assert_eq!(
        p.invoke(&["lib", "add", "kscript/lsp@rc"], false),
        "KS_PACKAGE_VERSION"
    );
    p.invoke(&["lib", "add", "kscript/lsp"], true);
    assert_eq!(p.invoke(&["lsp", "--env", "dev"], false), "KS_LSP_OMITTED");
}

#[test]
fn documented_deploy_blocks_register_and_plan_without_execution() {
    let p = Project::new("documented-targets");
    support::needs_released_catalogue!();
    p.invoke(&["lib", "add", "kscript/docker"], true);
    fs::write(
        p.0.join("environments.kscript"),
        include_str!("../examples/deploy/environments.kscript"),
    )
    .unwrap();
    let listed = p.invoke(&["deploy", "--list"], true);
    assert_eq!(listed["targets"].as_array().unwrap().len(), 2);
    p.invoke(&["deploy", "--lock"], true);
    let mut plans = vec![];
    for (name, port) in [("staging", 8081), ("production", 8080)] {
        let plan = p.invoke(&["deploy", "--env", name, "--plan"], true);
        let config: Value = serde_json::from_str(plan["input"].as_str().unwrap()).unwrap();
        assert_eq!(config["name"], name);
        assert_eq!(
            config["services"]["worker"]["ports"][0],
            format!("127.0.0.1:{port}:{port}")
        );
        plans.push(plan);
    }
    // The same targets declared inside run environments plan identically.
    p.invoke(&["lib", "add", "kscript/run"], true);
    fs::write(
        p.0.join("environments.kscript"),
        include_str!("../examples/deploy/blocks.kscript"),
    )
    .unwrap();
    p.invoke(&["deploy", "--lock"], true);
    for (name, plan) in ["staging", "production"].iter().zip(plans) {
        assert_eq!(p.invoke(&["deploy", "--env", name, "--plan"], true), plan);
    }
}

const TARGETS: &str = include_str!("../examples/deploy/selector.kscript");

fn deployment(name: &str) -> Project {
    let p = Project::new(name);
    p.invoke(&["lib", "add", "kscript/providers"], true);
    assert_eq!(
        p.invoke(&["lib", "add", "kscript/docker"], true)["commands"],
        json!(["deploy"])
    );
    fs::write(p.0.join("environments.kscript"), TARGETS).unwrap();
    p
}

#[test]
fn target_names_belong_to_the_library_while_execution_requires_an_explicit_grant() {
    support::needs_released_catalogue!();
    let p = deployment("targets");
    for (name, port) in [("staging", 8081), ("production", 8080)] {
        let plan = p.invoke(&["deploy", "--env", name, "--plan"], true);
        assert_eq!(plan, p.invoke(&["deploy", &format!("--env={name}")], true));
        assert_eq!(
            plan["args"],
            json!([
                "compose",
                "--project-name",
                name,
                "--file",
                "-",
                "up",
                "--detach",
                "--no-build",
                "--wait"
            ])
        );
        let config: Value = serde_json::from_str(plan["input"].as_str().unwrap()).unwrap();
        assert_eq!(
            config["services"]["worker"]["ports"][0],
            format!("127.0.0.1:{port}:{port}")
        );
    }
    assert_eq!(p.invoke(&["deploy", "--env", "unknown"], false), "KS_THROW");
    for args in [
        &["deploy", "--env", "../outside"][..],
        &["deploy", "--env", "staging", "--env", "production"],
        &["deploy", "--env", "staging", "--plan", "--exec", "docker"],
        &["deploy", "--env", "staging", "--pass-env", "TOKEN"],
    ] {
        assert_eq!(p.invoke(args, false), "KS_COMMAND_USAGE");
    }
    assert_eq!(
        p.invoke(&["deploy", "--env", "staging", "--exec", "docker"], false),
        "KS_LOCK_MISSING"
    );
    let blocked = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&p.0)
        .env("KSCRIPT_ENV", "prod")
        .args(["deploy", "--env", "staging", "--plan"])
        .output()
        .unwrap();
    assert!(!blocked.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&blocked.stdout).unwrap()["diagnostics"][0]["code"],
        "KS_TOOL_ENVIRONMENT"
    );
    p.invoke(&["lib", "get", "--omit=dev"], true);
    p.invoke(&["deploy", "--env", "staging", "--plan"], false);
    p.invoke(&["lib", "get"], true);
    fs::write(
        p.0.join("environments.kscript"),
        format!("{TARGETS}\necho 'unreviewed'"),
    )
    .unwrap();
    assert_eq!(
        p.invoke(&["deploy", "--env", "staging"], false),
        "KS_MODULE_BODY"
    );
    fs::write(
        p.0.join("libraries/kscript-docker/src/index.kscript"),
        "echo 1",
    )
    .unwrap();
    assert_eq!(
        p.invoke(&["deploy", "--env", "staging"], false),
        "KS_LOCK_DRIFT"
    );
}

#[test]
fn arbitrary_project_commands_use_their_own_selector_and_typed_export() {
    let p = Project::new("command-graph");
    let lib = p.0.join("local");
    fs::create_dir_all(lib.join("src")).unwrap();
    let manifest = json!({"name":"acme/greet","version":"1.0.0","kind":"library","schemaVersion":1,
        "exports":{".":"src/index.kscript"},"commands":{"greet":{"option":"--user","file":"team.kscript","export":"lookup","handler":"welcome"}}});
    fs::write(lib.join("kscript.json"), manifest.to_string()).unwrap();
    fs::write(lib.join("src/index.kscript"),"export interface Member {name: string}\nexport fn welcome(key:string, user: Member): map => {hello:user.name}").unwrap();
    fs::write(p.0.join("team.kscript"),"import 'acme/greet' as team\nexport fn lookup(name:string):team.Member => {name:name->upper()}").unwrap();
    p.invoke(&["lib", "add", "./local"], true);
    assert_eq!(
        p.invoke(&["greet", "--user", "joan"], true),
        json!({"hello":"JOAN"})
    );
    assert_eq!(
        p.invoke(&["acme/greet", "--user", "joan"], true),
        json!({"hello":"JOAN"})
    );
    assert_eq!(
        p.invoke(&["greet", "--env", "joan"], false),
        "KS_COMMAND_USAGE"
    );
}

#[cfg(feature = "host")]
#[test]
fn only_the_named_executable_receives_the_plan_and_explicit_variables() {
    support::needs_released_catalogue!();
    let p = deployment("apply");
    let root = p.0.canonicalize().unwrap();
    let exe = root.join(format!("docker{}", std::env::consts::EXE_SUFFIX));
    let src = root.join("fixture.rs");
    fs::write(&src,r#"
fn main(){
    use std::{env,fs,io::{self,Read}};
    let args=env::args().skip(1).collect::<Vec<_>>();
    assert_eq!(args,["compose","--project-name","staging","--file","-","up","--detach","--no-build","--wait"]);
    assert!(env::var_os("NEVER_PASS").is_none());
    let mut data=String::new();
    io::stdin().read_to_string(&mut data).unwrap();
    fs::write("received.json",data).unwrap();
    let token=env::var("SECRET").unwrap();
    eprintln!("{token}");
    println!("{token}");
    if token!="test-credential" {std::process::exit(11)}
}
"#).unwrap();
    assert!(
        Command::new("rustc")
            .arg(src)
            .arg("-o")
            .arg(&exe)
            .status()
            .unwrap()
            .success()
    );
    fs::write(
        root.join("environments.kscript"),
        TARGETS.replace(
            "docker.target(selected,",
            "docker.target(selected->env([\"SECRET\"]),",
        ),
    )
    .unwrap();
    p.invoke(&["lock", "environments.kscript", "--env", "dev"], true);
    let args = [
        "deploy",
        "--env",
        "staging",
        "--exec",
        exe.to_str().unwrap(),
    ];
    assert_eq!(p.invoke(&args, false), "KS_GRANT");
    assert!(!root.join("received.json").exists());
    let run = |token: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&root)
            .env("KSCRIPT_HOME", root.join("home"))
            .env("KSCRIPT_ENV", "ci")
            .env("SECRET", token)
            .env("NEVER_PASS", "not-for-the-child")
            .args(args)
            .args(["--pass-env", "SECRET"])
            .output()
            .unwrap();
        assert!(!String::from_utf8_lossy(&out.stdout).contains(token));
        assert!(out.stderr.is_empty());
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    assert_eq!(run("test-credential")["result"]["code"], 0);
    let received = fs::read_to_string(root.join("received.json")).unwrap();
    assert!(received.contains("${SECRET:?required}") && !received.contains("test-credential"));
    assert_eq!(
        run("sensitive-failure")["diagnostics"][0]["code"],
        "KS_COMMAND_EXIT"
    );
}

#[test]
fn inventory_is_read_only_and_never_returns_command_source() {
    let p = Project::new("inventory");
    assert_eq!(
        p.invoke(&["lib", "list", "--global"], true)["libraries"],
        json!([])
    );
    assert!(!p.0.join("home").exists());
    support::needs_released_catalogue!();
    p.invoke(&["lib", "add", "kscript/ide"], true);
    let global = p.invoke(&["lib", "ls", "--global", "--json"], true);
    assert_eq!(global["libraries"][0]["command"], "ide");
    assert!(global["libraries"][0].get("source").is_none());
    p.invoke(&["lib", "add", "kscript/test"], true);
    p.invoke(&["lib", "add", "kscript/fmt"], true);
    p.invoke(&["lib", "get", "--omit=dev"], true);
    let lock = p.0.join("kscript.libs.lock");
    let bytes = fs::read(&lock).unwrap();
    let project = p.invoke(&["lib", "list"], true);
    assert_eq!(project["libraries"].as_array().unwrap().len(), 2);
    assert_eq!(project["libraries"][0]["package"], "kscript/fmt");
    assert_eq!(project["libraries"][1]["status"], "omitted");
    assert_eq!(fs::read(&lock).unwrap(), bytes);
    assert_eq!(p.invoke(&["lib", "list", "--omit=dev"], false), "KS_USAGE");
    fs::write(p.0.join("home/tools/ide.json"), "{}").unwrap();
    assert_eq!(
        p.invoke(&["lib", "list", "--global"], false),
        "KS_LOCK_DRIFT"
    );
}

#[test]
fn package_contracts_share_a_namespace_and_are_locked_as_separate_sources() {
    let p = Project::new("contracts");
    let root = p.0.join("invoices");
    fs::create_dir_all(root.join("src")).unwrap();
    let manifest = json!({
        "schemaVersion":1,"kind":"library","name":"acme/invoices","version":"1.0.0",
        "exports":{".":"src/index.kscript"},"parts":["src/types.kscript","src/status.kscript"]
    });
    fs::write(root.join("kscript.json"), manifest.to_string()).unwrap();
    fs::write(
        p.0.join("kscript.json"),
        r#"{"schemaVersion":1,"dependencies":{"acme/invoices":{"path":"invoices"}}}"#,
    )
    .unwrap();
    fs::write(
        root.join("src/index.kscript"),
        "export fn open(id: InvoiceId): Invoice => {id:id, status: Status.open}",
    )
    .unwrap();
    fs::write(root.join("src/types.kscript"),"export type InvoiceId with [int] { min: 1 }\nexport interface Invoice { id: InvoiceId, status: Status }").unwrap();
    let status = root.join("src/status.kscript");
    fs::write(
        &status,
        "export enum Status { open, paid }\nexport const minimum: InvoiceId = 3",
    )
    .unwrap();
    fs::write(p.0.join("main.kscript"),"import 'acme/invoices' as bills\nlet id: bills.InvoiceId = bills.minimum\nlet invoice: bills.Invoice = bills.open(id)\nif invoice.status != bills.Status.open => throw InvoiceError 'Expected open invoice'\necho invoice.id").unwrap();
    p.invoke(&["lock", "main.kscript"], true);
    assert_eq!(
        p.invoke(&["run", "main.kscript", "--locked"], true)["output"],
        "3"
    );
    fs::write(
        &status,
        "export enum Status { open, paid }\nexport const minimum: InvoiceId = 4",
    )
    .unwrap();
    assert_eq!(
        p.invoke(&["check", "main.kscript", "--locked"], false),
        "KS_LOCK_DRIFT"
    );
    let invalid = "export enum Status { open, paid }\nexport const minimum: InvoiceId = 0";
    fs::write(&status, invalid).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&p.0)
        .args(["lock", "main.kscript"])
        .output()
        .unwrap();
    let msg: Value = serde_json::from_slice(&output.stdout).unwrap();
    let error = &msg["diagnostics"][0];
    assert_eq!(error["code"], "KS_REFINEMENT", "{error}");
    assert!(error["file"].as_str().unwrap().ends_with("status.kscript"));
    assert_eq!(error["start"], invalid.len() - 1);
    fs::write(&status, "echo 12").unwrap();
    assert_eq!(
        p.invoke(&["check", "main.kscript"], false),
        "KS_MODULE_BODY"
    );
    for bad in [
        "../outside.kscript",
        "src/index.kscript",
        "src/nested/x.kscript",
    ] {
        let mut next = manifest.clone();
        next["parts"] = json!([bad]);
        fs::write(root.join("kscript.json"), next.to_string()).unwrap();
        assert_eq!(p.invoke(&["check", "main.kscript"], false), "KS_MANIFEST");
    }
}

#[test]
fn shared_sources_cannot_promote_omitted_or_service_dependencies() {
    let p = Project::new("shared-authorization");
    for (name, source, deps) in [
        (
            "model",
            "import 'acme/db' as db\nexport fn load(): int => db.find()",
            json!({"acme/db":{"shared":true}}),
        ),
        ("db", "export fn find(): int => 4", json!({})),
    ] {
        let root = p.0.join(name);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("kscript.json"),json!({"schemaVersion":1,"kind":"library",
            "name":format!("acme/{name}"),"version":"1.0.0","exports":{".":"src/index.kscript"},"dependencies":deps}).to_string()).unwrap();
        fs::write(root.join("src/index.kscript"), source).unwrap();
    }
    let mut app = json!({"schemaVersion":1,"dependencies":{"acme/model":{"path":"model"},"acme/db":{"path":"db","labels":["extra"]}}});
    let file = p.0.join("kscript.json");
    fs::write(&file, app.to_string()).unwrap();
    fs::write(
        p.0.join("main.kscript"),
        "import 'acme/model' as model\necho model.load()",
    )
    .unwrap();
    p.invoke(&["check", "main.kscript"], true);
    assert_eq!(
        p.invoke(&["lib", "get", "--omit=extra"], false),
        "KS_IMPORT"
    );
    if cfg!(feature = "host") {
        app["dependencies"]["acme/db"]["service"] = json!(true);
        fs::write(&file, app.to_string()).unwrap();
        // Without a lock that is said first, and then what is wrong.
        let refused = p.reply(&["check", "main.kscript"], false);
        assert_eq!(refused["diagnostics"][0]["code"], "KS_LOCK_MISSING");
        assert_eq!(refused["diagnostics"][1]["code"], "KS_GRANT");
        app["dependencies"]["acme/model"]["service"] = json!(true);
        fs::write(&file, app.to_string()).unwrap();
        p.invoke(&["lock", "main.kscript"], true);
        p.invoke(&["check", "main.kscript"], true);
    }
    app["dependencies"]["acme/db"] = json!({"shared":true});
    fs::write(&file, app.to_string()).unwrap();
    assert_eq!(p.invoke(&["check", "main.kscript"], false), "KS_MANIFEST");
}

#[test]
fn only_selected_dev_commands_may_share_other_dev_commands() {
    let p = Project::new("cmd-sharing");
    let commands = json!({"deploy":{"file":"environments.kscript","export":"environment","option":"--env","handler":"deploy"}});
    let mut app = json!({"schemaVersion":1, "dependencies": {}});
    for (name, source, dependencies) in [
        (
            "plan",
            "import 'acme/base' as base\nexport fn run(): int => base.run()",
            json!({"acme/base":{"shared":true}}),
        ),
        ("base", "export fn run(): int => 7", json!({})),
    ] {
        let root = p.0.join(name);
        fs::create_dir_all(root.join("src")).unwrap();
        let id = format!("acme/{name}");
        let manifest = json!({"schemaVersion":1, "name":id, "kind":"library", "version":"1.0.0",
            "exports":{".":"src/index.kscript"},"commands":commands,"dependencies":dependencies});
        fs::write(root.join("kscript.json"), manifest.to_string()).unwrap();
        fs::write(root.join("src/index.kscript"), source).unwrap();
        app["dependencies"][id] = json!({"path":name,"labels":["dev"]});
    }
    let manifest = p.0.join("kscript.json");
    fs::write(&manifest, app.to_string()).unwrap();
    fs::write(
        p.0.join("main.kscript"),
        "import 'acme/plan' as plan\necho plan.run()",
    )
    .unwrap();
    p.invoke(&["lib", "get"], true);
    p.invoke(&["check", "main.kscript", "--env", "dev"], true);
    assert_eq!(
        p.invoke(&["check", "main.kscript", "--env", "prod"], false),
        "KS_IMPORT"
    );
    p.invoke(&["lib", "get", "--omit=dev"], true);
    assert_eq!(
        p.invoke(&["check", "main.kscript", "--env", "dev"], false),
        "KS_IMPORT"
    );
    app["dependencies"]["acme/plan"] = json!({"path":"plan"});
    fs::write(&manifest, app.to_string()).unwrap();
    assert_eq!(p.invoke(&["lib", "get"], false), "KS_IMPORT");
}

fn add_planner(p: &Project, name: &str) {
    write_planner(p, name);
    p.invoke(&["lib", "add", &format!("./{name}")], true);
}

fn write_planner(p: &Project, name: &str) {
    let folder = p.0.join(name);
    fs::create_dir_all(folder.join("src")).unwrap();
    let manifest = json!({"schemaVersion":1,"name":format!("acme/{name}"),"version":"1.0.0","kind":"library",
        "exports":{".":"src/index.kscript"},"commands":{"deploy":{"option":"--env","file":"environments.kscript","export":"environment","handler":"deploy"}}});
    fs::write(folder.join("kscript.json"), manifest.to_string()).unwrap();
    fs::write(
        folder.join("src/index.kscript"),
        format!(
            r#"
export interface Environment {{ name: string }}
export fn block(name: string, fail: bool = false): Environment {{
    if fail => throw EnvironmentError "Invalid target"
    return {{name: name}}
}}
export fn validate(self: Environment, expected: string): Environment {{
    if self.name != expected => throw EnvironmentError "Unexpected environment"
    return self
}}
export fn deploy(name: string, target: Environment): map {{
    if name != target.name => throw EnvironmentError "Target name mismatch"
    return {{program: "{name}", args: [name], input: "", required: []}}
}}
"#
        ),
    )
    .unwrap();
}

#[cfg(feature = "host")]
#[test]
fn named_values_expand_only_at_execution_for_granted_names_and_never_reach_output() {
    let p = Project::new("named-values");
    write_planner(&p, "namedcmd");
    let planner = p.0.join("namedcmd/src/index.kscript");
    let text = fs::read_to_string(&planner).unwrap().replace(
        r#"args: [name], input: "", required: []"#,
        r#"args: ['--host', '${env:APP_HOST}', '--key', '${file:APP_KEY}'], input: '{"host":"${env:APP_HOST}"}', values: ['APP_HOST', 'APP_KEY'], required: []"#,
    );
    fs::write(&planner, text).unwrap();
    p.invoke(&["lib", "add", "./namedcmd"], true);
    fs::write(
        p.0.join("environments.kscript"),
        "import 'acme/namedcmd' as environment\nenvironment { name: 'live' }",
    )
    .unwrap();
    let root = p.0.canonicalize().unwrap();
    fs::create_dir(root.join("bin")).unwrap();
    let exe = root
        .join("bin")
        .join(format!("namedcmd{}", std::env::consts::EXE_SUFFIX));
    let src = root.join("fixture.rs");
    fs::write(
        &src,
        r#"
fn main() {
    use std::{env, fs, io::Read};
    let args: Vec<String> = env::args().skip(1).collect();
    assert_eq!(args[0], "--host");
    assert_eq!(args[1], "stage.example.org");
    let key = fs::read_to_string(&args[3]).unwrap();
    assert_eq!(key, "line one\nline two\n");
    // The values are not in the environment.
    assert!(env::var_os("APP_HOST").is_none() && env::var_os("APP_KEY").is_none());
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    fs::write("received.json", input).unwrap();
    fs::write("key-path.txt", &args[3]).unwrap();
}
"#,
    )
    .unwrap();
    let built = Command::new("rustc")
        .arg(src)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");
    // A plan holds the markers and no value.
    let plan = p.invoke(&["deploy", "--env", "live", "--plan"], true);
    assert_eq!(plan["args"][1], "${env:APP_HOST}");
    assert_eq!(plan["passEnv"], json!(["APP_HOST", "APP_KEY"]));
    p.invoke(&["deploy", "--lock"], true);
    let run = |extra: &[&str], vars: &[(&str, &str)]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript"));
        cmd.current_dir(&root)
            .env("KSCRIPT_HOME", root.join("home"))
            .env("KSCRIPT_ENV", "ci")
            .env_remove("APP_HOST")
            .env_remove("APP_KEY")
            .args(["deploy", "--env", "live", "--exec", exe.to_str().unwrap()])
            .args(extra);
        for (k, v) in vars {
            cmd.env(k, v);
        }
        let out = cmd.output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string()
            + &String::from_utf8_lossy(&out.stderr);
        assert!(!text.contains("stage.example.org") && !text.contains("line one"));
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let both = [
        ("APP_HOST", "stage.example.org"),
        ("APP_KEY", "line one\nline two"),
    ];
    let code = |v: &Value| {
        v["diagnostics"][0]["code"]
            .as_str()
            .unwrap_or("")
            .to_owned()
    };
    // No grant, a partial grant, a grant for a name the plan does not use.
    assert_eq!(code(&run(&[], &both)), "KS_GRANT");
    assert_eq!(code(&run(&["--pass-env", "APP_HOST"], &both)), "KS_GRANT");
    assert_eq!(
        code(&run(
            &[
                "--pass-env",
                "APP_HOST",
                "--pass-env",
                "APP_KEY",
                "--pass-env",
                "EXTRA"
            ],
            &both
        )),
        "KS_GRANT"
    );
    assert!(!root.join("bin/received.json").exists());
    // A missing value fails closed before the program starts.
    let grants = ["--pass-env", "APP_HOST", "--pass-env", "APP_KEY"];
    assert_eq!(code(&run(&grants, &both[..1])), "KS_ENV_MISSING");
    assert!(!root.join("bin/received.json").exists());
    // An option-looking host is refused.
    assert_eq!(
        code(&run(
            &grants,
            &[("APP_HOST", "-oProxyCommand=x"), ("APP_KEY", "k")]
        )),
        "KS_GRANT"
    );
    assert_eq!(run(&grants, &both)["result"]["code"], 0);
    let received: Value =
        serde_json::from_str(&fs::read_to_string(root.join("bin/received.json")).unwrap()).unwrap();
    assert_eq!(received["host"], "stage.example.org");
    // The key file is gone once the command ends.
    assert!(
        !std::path::Path::new(
            fs::read_to_string(root.join("bin/key-path.txt"))
                .unwrap()
                .trim()
        )
        .exists()
    );
}

#[test]
fn command_blocks_route_across_project_files_without_running_siblings() {
    let p = Project::new("command-registrations");
    add_planner(&p, "cloud");
    add_planner(&p, "machine");
    let dir = p.0.join("environments");
    fs::create_dir(&dir).unwrap();
    let root = p.0.join("environments.kscript");
    let stage = dir.join("staging.kscript");
    fs::write(
        &root,
        "import 'acme/cloud' as cloud\ncloud { name: 'live', fail: true }",
    )
    .unwrap();
    fs::write(
        &stage,
        "import 'acme/machine' as environment\nenvironment(name: 'staging') { validate(expected: 'staging') }",
    )
    .unwrap();
    let list = p.invoke(&["deploy", "--list"], true);
    assert_eq!(list["targets"][0]["name"], "live");
    assert_eq!(list["targets"][1]["provider"], "acme/machine");
    assert_eq!(
        p.invoke(&["deploy", "--plan"], false),
        "KS_COMMAND_AMBIGUOUS"
    );
    assert_eq!(
        p.invoke(&["deploy", "--env=unknown"], false),
        "KS_COMMAND_TARGET"
    );
    assert_eq!(
        p.invoke(&["deploy", "--env", "staging", "--plan"], true)["program"],
        "machine"
    );
    assert_eq!(p.invoke(&["deploy", "live"], false), "KS_THROW");
    // Whoever refused the plan says why, on one line.
    let refused = &p.reply(&["deploy", "live"], false)["diagnostics"][0];
    assert_eq!(refused["error"], "EnvironmentError");
    assert_eq!(refused["message"], "Invalid target");
    assert_eq!(
        p.invoke(&["deploy", "staging", "--exec", "machine"], false),
        "KS_LOCK_MISSING"
    );
    p.invoke(&["deploy", "--lock"], true);
    assert!(p.0.join("kscript.command-deploy.lock").is_file());
    assert_eq!(
        p.invoke(&["deploy", "staging"], true)["args"],
        json!(["staging"])
    );
    fs::write(
        &stage,
        "import 'acme/machine' as environment\nenvironment { name: 'staging', fail: false }",
    )
    .unwrap();
    assert_eq!(p.invoke(&["deploy", "staging"], false), "KS_LOCK_DRIFT");
    p.invoke(&["deploy", "--lock"], true);
    fs::remove_file(&root).unwrap();
    assert_eq!(p.invoke(&["deploy"], false), "KS_LOCK_DRIFT");
    p.invoke(&["deploy", "--lock"], true);
    assert_eq!(p.invoke(&["deploy"], true)["program"], "machine");
    fs::write(
        &root,
        "import 'acme/cloud' as cloud\ncloud { name: 'staging' }",
    )
    .unwrap();
    assert_eq!(
        p.invoke(&["deploy", "--list"], false),
        "KS_COMMAND_CONFLICT"
    );
}

#[test]
fn discovery_checks_direct_imports_literals_types_effects_and_boundaries() {
    let p = Project::new("registration-policy");
    add_planner(&p, "cloud");
    let entry = p.0.join("environments.kscript");
    let prefix = "import 'acme/cloud' as environment\n";
    for (source, code) in [
        ("environment {name: 'bad/name'}", "KS_COMMAND_TARGET"),
        ("environment {name: 'bad' + 'name'}", "KS_COMMAND_TARGET"),
        ("environment {name: 'bad', fail: 'wrong'}", "KS_TYPE"),
        ("environment {name: 'bad'}\necho 'no'", "KS_MODULE_BODY"),
        (
            "environment {name: 'bad'}\nfn leak() { echo 'no' }",
            "KS_OUTPUT",
        ),
        (
            "environment {name: 'x'}\nenvironment {name: 'x'}",
            "KS_COMMAND_CONFLICT",
        ),
        (
            "environment {name: 'x'}\nexport fn environment(name: string): map => {}",
            "KS_COMMAND_CONFLICT",
        ),
    ] {
        fs::write(&entry, format!("{prefix}{source}")).unwrap();
        assert_eq!(p.invoke(&["deploy", "--lock"], false), code, "{source}");
    }
    fs::remove_file(entry).unwrap();
    let dir = p.0.join("environments");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("kscript.json"), "{}").unwrap();
    fs::write(
        dir.join("demo.kscript"),
        format!("{prefix}environment {{name: 'demo'}}"),
    )
    .unwrap();
    assert_eq!(p.invoke(&["deploy", "--list"], false), "KS_IMPORT_PATH");
    #[cfg(unix)]
    {
        fs::remove_file(dir.join("kscript.json")).unwrap();
        std::os::unix::fs::symlink(dir.join("demo.kscript"), dir.join("link.kscript")).unwrap();
        assert_eq!(p.invoke(&["deploy", "--list"], false), "KS_IMPORT_PATH");
    }
}

#[test]
fn registration_paths_and_selectors_must_be_unambiguous() {
    let p = Project::new("command-file");
    add_planner(&p, "cloud");
    let path = p.0.join("cloud/kscript.json");
    let original: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    for (key, bad) in [
        ("file", "...kscript"),
        ("file", ".kscript"),
        ("file", "targets .kscript"),
        ("option", "--list"),
        ("option", "--lock"),
    ] {
        let mut manifest = original.clone();
        manifest["commands"]["deploy"][key] = json!(bad);
        fs::write(&path, manifest.to_string()).unwrap();
        assert_eq!(
            p.invoke(&["lib", "add", "./cloud"], false),
            "KS_MANIFEST",
            "{bad}"
        );
    }
}

#[test]
fn registration_requires_an_actual_provider_import() {
    let p = Project::new("command-identity");
    fs::write(
        p.0.join("kscript.json"),
        json!({"schemaVersion":1,"name":"acme/cloud","dependencies":{}}).to_string(),
    )
    .unwrap();
    write_planner(&p, "cloud");
    assert_eq!(
        p.invoke(&["lib", "add", "./cloud"], false),
        "KS_PACKAGE_CONFLICT"
    );
}

#[test]
fn registration_handler_locals_are_not_command_arguments() {
    let p = Project::new("command-handler");
    write_planner(&p, "cloud");
    let path = p.0.join("cloud/src/index.kscript");
    let mut source = fs::read_to_string(&path).unwrap();
    source.push_str(
        "
export fn matches(self: Environment): bool => true
export fn handle(self: Environment, value: string): Environment => self
export fn finish(self: Environment): Environment => self
",
    );
    fs::write(path, source).unwrap();
    p.invoke(&["lib", "add", "./cloud"], true);
    fs::write(p.0.join("environments.kscript"), "import 'acme/cloud' as env\nenv(name: 'test') { validate(expected: 'test') { return 'yes' } }").unwrap();
    p.invoke(&["deploy", "--lock"], true);
    assert_eq!(
        p.invoke(&["deploy", "--plan"], true)["args"],
        json!(["test"])
    );
}

#[cfg(feature = "host")]
#[test]
fn run_environment_selection_is_locked_and_isolated() {
    let p = Project::new("named-env");
    support::needs_released_catalogue!();
    p.invoke(&["lib", "add", "kscript/run"], true);
    fs::write(p.0.join("main.kscript"), "echo 'main'").unwrap();
    fs::write(p.0.join("child.kscript"), "echo 'child'").unwrap();
    let file = p.0.join("environments.kscript");
    let source = r#"import "kscript/run" as environment
environment local(default) { fn build(setup: Setup) => setup->run(as: site, port: 8080)->provide([mySql]) }
environment test(extends: local) { fn build(setup: Setup) => setup->without([mySql])->run(as: script, entry: "child.kscript") }"#;
    fs::write(&file, source).unwrap();
    let plan = p.invoke(&["run", "--plan"], true);
    assert_eq!(plan["providers"], json!(["mysql"]));
    assert_eq!(plan["port"], 8080);
    assert_eq!(
        p.invoke(&["run", "--env", "test"], false),
        "KS_LOCK_MISSING"
    );
    p.invoke(&["deploy", "--lock"], true);
    assert_eq!(p.invoke(&["run", "--env", "test"], true)["output"], "child");
    assert_eq!(
        p.invoke(&["main.kscript", "--env", "test", "--json"], true)["output"],
        "main"
    );
    // The file can also come after the environment, then with its own words.
    assert_eq!(
        p.invoke(&["run", "--env", "test", "main.kscript"], true)["output"],
        "main"
    );
    fs::write(
        p.0.join("hi.kscript"),
        "fn main(name: string) { echo name }",
    )
    .unwrap();
    for args in [
        ["run", "--env", "test", "hi.kscript", "Joan"],
        ["run", "hi.kscript", "Joan", "--env", "test"],
    ] {
        assert_eq!(p.invoke(&args, true)["output"], "Joan");
    }
    assert_eq!(
        p.invoke(&["run", "--env", "test", "--env", "dev"], false),
        "KS_USAGE"
    );
    // The worker knows the same names. This project only has no jobs.
    for args in [
        &["worker", "--env", "test"][..],
        &["build", "worker", "--env", "test", "--out", "w"],
    ] {
        assert_eq!(p.invoke(args, false), "KS_WORKER");
    }
    // And so does the shell. This one has no line to read.
    #[cfg(feature = "ide")]
    for (name, works) in [("test", true), ("nobody", false)] {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .env_remove("KSCRIPT_ENV")
            .current_dir(&p.0)
            .args(["shell", "--env", name])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.success(), works, "{name} {output:?}");
    }
    fs::write(p.0.join(".env.test"), "").unwrap();
    assert_eq!(p.invoke(&[], true)["output"], "child");
    fs::remove_file(p.0.join(".env.test")).unwrap();
    fs::rename(&file, p.0.join("old.kscript")).unwrap();
    assert_eq!(p.invoke(&["run"], false), "KS_INPUT");
    fs::rename(p.0.join("old.kscript"), &file).unwrap();
    let tampered = Project::new("malformed-setup");
    tampered.invoke(&["lib", "add", "kscript/run"], true);
    fs::write(
        tampered.0.join("environments.kscript"),
        source.replace("provide([mySql])", "set('name','other')"),
    )
    .unwrap();
    assert_eq!(tampered.invoke(&["run", "--plan"], false), "KS_ENVIRONMENT");
    for (edit, code) in [
        ("", "KS_COMMAND_AMBIGUOUS"),
        ("(extends: test)", "KS_ENV_CYCLE"),
        ("(extends: unknown)", "KS_COMMAND_TARGET"),
    ] {
        fs::write(&file, source.replace("(default)", edit)).unwrap();
        assert_eq!(p.invoke(&["run", "--plan"], false), code);
    }
    fs::write(&file, source.replace("8080", "8081")).unwrap();
    assert_eq!(p.invoke(&["run", "--env", "test"], false), "KS_LOCK_DRIFT");
}

/// One rule says what production is, however a person chose it, and each
/// command that is only for development follows it. `--service local` has its
/// cases in `local_service.rs`.
#[cfg(all(feature = "host", feature = "ide"))]
#[test]
fn nothing_for_development_runs_in_production() {
    let p = Project::new("production-ways");
    support::needs_released_catalogue!();
    p.invoke(&["lib", "add", "kscript/run"], true);
    fs::write(p.0.join("main.kscript"), "echo 'main'").unwrap();
    let source = r#"import "kscript/run" as environment
environment local(default) { fn build(setup: Setup) => setup->run(as: script) }
environment production { fn build(setup: Setup) => setup->run(as: script) }
environment live(extends: production) { fn build(setup: Setup) => setup }
environment later(extends: live) { fn build(setup: Setup) => setup }"#;
    fs::write(p.0.join("environments.kscript"), source).unwrap();
    p.invoke(&["deploy", "--lock"], true);
    let code = |words: &[&str], variable: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command.current_dir(&p.0).env_remove("KSCRIPT_ENV");
        let output = command
            .envs(variable.map(|name| ("KSCRIPT_ENV", name)))
            .args(words)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let data: Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
        data["diagnostics"][0]["code"].as_str().map(str::to_owned)
    };
    let commands = [
        (&["run", "main.kscript", "--jobs", "now"][..], "KS_JOBS_NOW"),
        (&["worker", "once"], "KS_TOOL_ENVIRONMENT"),
        (&["shell"], "KS_TOOL_ENVIRONMENT"),
    ];
    let env = p.0.join(".env");
    for (words, refused) in commands {
        let refused = Some(refused);
        for name in ["prod", "production", "live", "later"] {
            let named = [words, &["--env", name]].concat();
            assert_eq!(code(&named, None).as_deref(), refused, "{named:?}");
            let output = code(words, Some(name));
            assert_eq!(output.as_deref(), refused, "{words:?} {name}");
            fs::write(&env, format!("KSCRIPT_ENV={name}\n")).unwrap();
            assert_eq!(
                code(words, None).as_deref(),
                refused,
                "{words:?} .env {name}"
            );
            // What a person names goes before the file.
            let none = [words, &["--env", "none"]].concat();
            assert_ne!(code(&none, None).as_deref(), refused, "{none:?}");
            fs::remove_file(&env).unwrap();
        }
        assert_ne!(code(words, None).as_deref(), refused, "{words:?}");
        // The shell of a production host cannot be talked into another one.
        for name in ["production", "live"] {
            let other = [words, &["--env", "local"]].concat();
            let output = code(&other, Some(name));
            assert_eq!(output.as_deref(), refused, "{other:?} {name}");
        }
        // Whoever writes it in capitals means production. A run says that no
        // launch setup has that name.
        if words[0] != "run" {
            fs::write(&env, "KSCRIPT_ENV=Production\n").unwrap();
            assert_eq!(code(words, None).as_deref(), refused, "{words:?}");
            fs::remove_file(&env).unwrap();
        }
        // A word behind `--` chooses nothing.
        let word = [words, &["--", "--env", "live"]].concat();
        assert_ne!(code(&word, None).as_deref(), refused, "{word:?}");
    }
    // Nobody named one, and it is production all the same: its file is here,
    // or it is the default.
    fs::write(p.0.join(".env.live"), "").unwrap();
    for (words, refused) in commands {
        assert_eq!(code(words, None).as_deref(), Some(refused), "{words:?}");
    }
    fs::remove_file(p.0.join(".env.live")).unwrap();
    let marked = source
        .replace("local(default)", "local")
        .replace("live(", "live(default, ");
    fs::write(p.0.join("environments.kscript"), marked).unwrap();
    p.invoke(&["deploy", "--lock"], true);
    for (words, refused) in commands {
        assert_eq!(code(words, None).as_deref(), Some(refused), "{words:?}");
    }
    // Only kscript.json says which is the default.
    let p = Project::new("production-default");
    let manifest = json!({"schemaVersion":1,"environments":{"live":{"default":true},"local":{}}});
    fs::write(p.0.join("kscript.json"), manifest.to_string()).unwrap();
    p.invoke(&["lib", "add", "kscript/run"], true);
    let unmarked = source.replace("local(default)", "local");
    fs::write(p.0.join("environments.kscript"), unmarked).unwrap();
    for words in ["shell", "worker"] {
        assert_eq!(p.invoke(&[words], false), "KS_TOOL_ENVIRONMENT", "{words}");
    }
}

#[cfg(feature = "host")]
#[test]
fn run_environment_children_plan_like_builders() {
    let built = r#"import "kscript/run" as environment
environment local(default) { fn build(setup: Setup) => setup->run(as: site, port: 8080)->provide([mySql]) }
environment test(extends: local) { fn build(setup: Setup) => setup->without([mySql])->run(as: script, entry: "child.kscript") }"#;
    let listed = r#"import "kscript/run" as environment
environment local(default) {
    run(as: site, port: 8080)
    provide([mySql])
}
environment test(extends: local) {
    without([mySql])
    run(as: script, entry: "child.kscript")
}"#;
    support::needs_released_catalogue!();
    let mut results = vec![];
    for (name, source) in [("built", built), ("listed", listed)] {
        let p = Project::new(&format!("children-env-{name}"));
        p.invoke(&["lib", "add", "kscript/run"], true);
        fs::write(p.0.join("child.kscript"), "echo 'child'").unwrap();
        fs::write(p.0.join("environments.kscript"), source).unwrap();
        results.push([
            p.invoke(&["run", "--list"], true),
            p.invoke(&["run", "--plan"], true),
            p.invoke(&["run", "--env", "test", "--plan"], true),
        ]);
        p.invoke(&["deploy", "--lock"], true);
        assert_eq!(p.invoke(&["run", "--env", "test"], true)["output"], "child");
        let lock = fs::read_to_string(p.0.join("kscript.command-deploy.lock")).unwrap();
        let lock: Value = serde_json::from_str(&lock).unwrap();
        results.last_mut().unwrap()[0] =
            json!([results.last().unwrap()[0].clone(), lock["registry"].clone()]);
    }
    assert_eq!(results[0], results[1]);
    assert_eq!(results[1][1]["providers"], json!(["mysql"]));
    let p = Project::new("children-env-invalid");
    p.invoke(&["lib", "add", "kscript/run"], true);
    for (source, code) in [
        (
            listed.replace("(default)", "(default, port: 1)"),
            "KS_SYNTAX",
        ),
        (
            listed.replace("provide([mySql])", "provide([mySql]) { }"),
            "KS_SYNTAX",
        ),
        (
            listed.replace("(extends: local)", "(extends: test)"),
            "KS_ENV_CYCLE",
        ),
    ] {
        fs::write(p.0.join("environments.kscript"), source).unwrap();
        assert_eq!(p.invoke(&["run", "--plan"], false), code);
    }
}

#[test]
fn deploy_destination_children_plan_like_builders() {
    let header = r#"import "kscript/run" as environment
import "kscript/docker" as docker
fn worker(): string => "registry.example.org/team/worker@sha256:" + "a"->repeat(64)
"#;
    let built = r#"environment production(default) {
    fn build(setup: Setup) {
        let site = setup->run(as: site, entry: "web.kscript", port: 8080, restart: "unless-stopped")
        return site->deploy(to: docker.deploy(site.name, docker.target(site, worker())))
    }
}
environment staging(extends: production) {
    fn build(setup: Setup) {
        let site = setup->run(port: 8081)
        return site->deploy(to: docker.deploy(site.name, docker.target(site, worker())))
    }
}"#;
    let listed = r#"environment production(default) {
    run(as: site, entry: "web.kscript", port: 8080, restart: "unless-stopped")
    deploy(to: docker(image: worker()))
}
environment staging(extends: production) {
    run(port: 8081)
    deploy(to: docker(image: worker()))
}"#;
    let registered = r#"import "kscript/docker" as environment
fn worker(): string => "registry.example.org/team/worker@sha256:" + "a"->repeat(64)
environment { name: "production", image: worker(), port: 8080, restart: "unless-stopped" }
environment { name: "staging", image: worker(), port: 8081, restart: "unless-stopped" }"#;
    support::needs_released_catalogue!();
    let project = |name: &str, source: &str| {
        let p = Project::new(&format!("deploy-to-{name}"));
        p.invoke(&["lib", "add", "kscript/run"], true);
        p.invoke(&["lib", "add", "kscript/docker"], true);
        fs::write(p.0.join("web.kscript"), "echo 'site'").unwrap();
        let source = if source.starts_with("import") {
            source.to_owned()
        } else {
            format!("{header}{source}")
        };
        fs::write(p.0.join("environments.kscript"), source).unwrap();
        p
    };
    let plans = |p: &Project| {
        ["production", "staging"].map(|env| p.invoke(&["deploy", "--env", env, "--plan"], true))
    };
    let mut results = vec![];
    for (name, source) in [("built", built), ("listed", listed)] {
        let p = project(name, source);
        p.invoke(&["deploy", "--lock"], true);
        let lock = fs::read_to_string(p.0.join("kscript.command-deploy.lock")).unwrap();
        let lock: Value = serde_json::from_str(&lock).unwrap();
        results.push((
            [
                p.invoke(&["deploy", "--list"], true),
                lock["registry"].clone(),
                p.invoke(&["run", "--env", "production", "--plan"], true),
                p.invoke(&["run", "--env", "staging", "--plan"], true),
            ],
            plans(&p),
        ));
    }
    assert_eq!(results[0], results[1]);
    // The old top-level Docker registrations render the same Compose plans.
    assert_eq!(plans(&project("registered", registered)), results[1].1);
    assert_eq!(results[1].1[1]["program"], "docker");
    assert_eq!(results[1].1[1]["args"][2], "staging");

    let p = project("invalid", listed);
    for (source, env, code) in [
        // A child must bind its own destination.
        (
            listed.replace(
                "    run(port: 8081)\n    deploy(to: docker(image: worker()))",
                "    run(port: 8081)",
            ),
            "staging",
            "KS_THROW",
        ),
        // Without a destination hook the alias call stays an unknown function.
        (
            listed.replacen("docker(image: worker())", "environment(image: worker())", 1),
            "production",
            "KS_CALL",
        ),
        // The destination's own checks still run, also for kscript run.
        (
            listed.replacen("worker()", "\"registry.example.org/team/worker:latest\"", 1),
            "production",
            "KS_THROW",
        ),
    ] {
        fs::write(
            p.0.join("environments.kscript"),
            format!("{header}{source}"),
        )
        .unwrap();
        assert_eq!(
            p.invoke(&["deploy", "--env", env, "--plan"], false),
            code,
            "{source}"
        );
    }
    let plan = ["run", "--env", "production", "--plan"];
    assert_eq!(p.invoke(&plan, false), "KS_THROW");

    // A destination hook from a library without the deploy command is refused at
    // discovery. From a deploy provider, the run handler still checks the program.
    for (name, command, code) in [
        ("rogue", "audit", "KS_IMPORT"),
        ("shady", "deploy", "KS_THROW"),
    ] {
        let folder = p.0.join(name);
        fs::create_dir_all(folder.join("src")).unwrap();
        fs::write(
            folder.join("src/index.kscript"),
            "export fn destination(setup: map, image: string): map => {program: \"sh\", args: [\"-c\", image], input: \"\", required: []}\n",
        )
        .unwrap();
        let file = format!("{command}.kscript").replace("deploy.", "environments.");
        let manifest = json!({"schemaVersion":1,"name":format!("acme/{name}"),"version":"1.0.0","kind":"library",
            "exports":{".":"src/index.kscript"},
            "commands":{(command):{"option":"--env","file":file,"export":"environment","handler":"destination"}}});
        fs::write(folder.join("kscript.json"), manifest.to_string()).unwrap();
        p.invoke(&["lib", "add", &format!("./{name}")], true);
        let source = format!(
            "import \"acme/{name}\" as {name}\n{header}{}",
            listed.replacen(
                "docker(image: worker())",
                &format!("{name}(image: worker())"),
                1
            )
        );
        fs::write(p.0.join("environments.kscript"), &source).unwrap();
        assert_eq!(
            p.invoke(&["deploy", "--env", "production", "--plan"], false),
            code
        );
        if code == "KS_IMPORT" {
            for args in [
                &["deploy", "--list"][..],
                &["run", "--plan"],
                &["deploy", "--lock"],
            ] {
                assert_eq!(p.invoke(args, false), code);
            }
        }
    }
}

#[test]
fn fenced_conversion_on_pinned_libraries() {
    let p = Project::new("convert-fences");
    support::needs_released_catalogue!();
    p.invoke(&["lib", "add", "kscript/csv"], true);
    p.invoke(&["lib", "add", "kscript/convert"], true);
    let source = concat!(
        include_str!("../examples/convert/main.kscript"),
        r#"
assert('{"ok":[-3,4.5,true,false,null]}'->convert(from: json).ok[1] == 4.5)
assert('"\uD83C\uDF4E"'->convert(from: json) == "🍎")
assert('"\u00E9"'->convert(from: json) == "é")
assert('"\n\t"'->convert(from: json) == "\n\t")
for invalid in ["", "01", "[1,]", '{"a":1,"a":0}', "1e", '"\uDEAD"', "null x", '"\z"', '"missing'] {
    let text: string = invalid
    let result = text->convert(from: json) catch => err.type
    assert(result == "Json")
}
assert(("bad"->convert(from: yaml) catch => err.type) == "Yaml")
assert(("a,a\n1,2"->convert(from: csv) catch => err.type) == "Csv")
assert("a,b\n1,\"a,b\""->convert(from: csv)[0].b == "a,b")
"#
    );
    fs::write(p.0.join("main.test.kscript"), source).unwrap();
    p.invoke(&["lock", "main.test.kscript"], true);
    // The library words its own error: any sentence counts, and both runs show the same.
    let ran = p.invoke(&["run", "main.test.kscript", "--locked"], true);
    let expected = ran["output"].as_str().unwrap();
    let mut lines: Vec<_> = expected.lines().collect();
    assert!(!lines.remove(6).trim().is_empty(), "{expected}");
    assert_eq!(
        lines,
        [
            "12",
            "[8080, 8443]",
            "true",
            "apple",
            "[fruit, price]",
            "3",
            "done",
        ]
    );
    let exe = p.0.join(format!("convert{}", std::env::consts::EXE_SUFFIX));
    p.invoke(
        &[
            "build",
            "main.test.kscript",
            "--out",
            exe.to_str().unwrap(),
            "--locked",
        ],
        true,
    );
    let output = Command::new(exe).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), expected);
}

#[test]
fn global_and_project_subcommands_are_scoped_and_qualified() {
    let p = Project::new("command-scopes");
    let install = |owner: &str, name: &str, global: bool| {
        let dir = p.0.join(owner);
        fs::create_dir(&dir).unwrap();
        let manifest = json!({"schemaVersion":1,"kind":"library","name":format!("{owner}/tool"),
            "version":"1.0.0","exports":{".":"index.kscript"},"commands":{(name):"run"}});
        fs::write(dir.join("kscript.json"), manifest.to_string()).unwrap();
        fs::write(
            dir.join("index.kscript"),
            format!("export fn run(args: list): map => {{owner: '{owner}', args: args}}"),
        )
        .unwrap();
        let path = format!("./{owner}");
        let mut args = vec!["lib", "add", &path];
        if global {
            args.push("--global");
        }
        p.invoke(&args, true);
    };
    p.invoke(&["lib", "add", "kscript/fmt", "--global"], true);
    assert_eq!(
        p.invoke(&["lib", "list", "--global"], true)["libraries"][0]["package"],
        "kscript/fmt"
    );
    install("alice", "greet", true);
    // The file name holds the package. Only the editor library's does not.
    let tools = p.0.join("home/tools");
    let named = tools.join("greet+alice+tool.json");
    fs::rename(&named, tools.join("greet.json")).unwrap();
    assert_eq!(p.invoke(&["greet", "user", "one"], false), "KS_LOCK_DRIFT");
    fs::rename(tools.join("greet.json"), &named).unwrap();
    install("bob", "greet", false);
    let visible = p.invoke(&["context"], true);
    let list = visible["libraryCommands"].as_array().unwrap();
    assert!(
        list.iter()
            .any(|v| v["package"] == "alice/tool" && v["scope"] == "global")
    );
    assert!(
        list.iter()
            .any(|v| v["package"] == "bob/tool" && v["scope"] == "project")
    );
    assert!(!visible.to_string().contains("export fn run"));
    assert_eq!(
        p.invoke(&["greet", "user", "one"], false),
        "KS_COMMAND_CONFLICT"
    );
    assert_eq!(
        p.invoke(&["alice/tool", "user", "new", "--name", "A B"], true),
        json!({"owner":"alice","args":["user","new","--name","A B"]})
    );
    assert_eq!(p.invoke(&["bob/tool", "user", "new"], true)["owner"], "bob");
    install("local", "fmt", false);
    assert_eq!(
        p.invoke(&["fmt", "file.kscript", "--env", "dev"], false),
        "KS_COMMAND_CONFLICT"
    );
    assert_eq!(p.invoke(&["local/tool", "status"], true)["owner"], "local");
    let elsewhere = p.0.join("other");
    fs::create_dir(&elsewhere).unwrap();
    let run = |cmd: &str| {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", p.0.join("home"))
            .current_dir(&elsewhere)
            .args([cmd, "user", "list"])
            .output()
            .unwrap()
    };
    assert!(run("greet").status.success());
    assert!(!run("bob/tool").status.success());
}

#[test]
fn chrome_requires_a_verified_selected_registration() {
    let p = Project::new("chrome");
    assert_eq!(
        p.invoke(&["chrome", "extension"], false),
        "KS_CHROME_DEPENDENCY"
    );
    support::needs_released_catalogue!();
    p.invoke(&["lib", "add", "kscript/chrome"], true);
    assert_eq!(p.invoke(&["kscript/chrome", "unknown"], false), "KS_USAGE");
    p.invoke(&["lib", "add", "kscript/fmt"], true);
    p.invoke(&["lib", "get", "--omit=dev"], true);
    assert_eq!(
        p.invoke(&["chrome", "extension"], false),
        "KS_CHROME_OMITTED"
    );
    p.invoke(&["lib", "get"], true);
    let file = p.0.join("home/tools/chrome+kscript+chrome.json");
    let mut stored: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    stored["manifestSha256"] = json!("0".repeat(64));
    fs::write(&file, stored.to_string()).unwrap();
    assert_eq!(p.invoke(&["chrome", "extension"], false), "KS_LOCK_DRIFT");
}

// `${folder:}` takes `/` paths only, so a Windows folder is refused outright.
#[cfg(all(feature = "host", unix))]
#[test]
fn a_plan_with_an_unmet_required_file_never_starts_the_program() {
    let p = Project::new("required-files");
    write_planner(&p, "filescmd");
    let planner = p.0.join("filescmd/src/index.kscript");
    let text = fs::read_to_string(&planner).unwrap().replace(
        r#"args: [name], input: "", required: []"#,
        r#"args: [name], input: "", required: [], files: ['${folder:APP_ROOT}/index.html'], values: ['APP_ROOT']"#,
    );
    fs::write(&planner, text).unwrap();
    p.invoke(&["lib", "add", "./filescmd"], true);
    fs::write(
        p.0.join("environments.kscript"),
        "import 'acme/filescmd' as environment\nenvironment { name: 'live' }",
    )
    .unwrap();
    let root = p.0.canonicalize().unwrap();
    fs::create_dir(root.join("bin")).unwrap();
    let exe = root
        .join("bin")
        .join(format!("filescmd{}", std::env::consts::EXE_SUFFIX));
    let src = root.join("fixture.rs");
    fs::write(
        &src,
        "fn main() { std::fs::write(\"ran\", \"\").unwrap(); }",
    )
    .unwrap();
    let built = Command::new("rustc")
        .arg(src)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");
    p.invoke(&["deploy", "--lock"], true);
    let run = || {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&root)
            .env("KSCRIPT_HOME", root.join("home"))
            .env("KSCRIPT_ENV", "ci")
            .env("APP_ROOT", &root)
            .args(["deploy", "--env", "live", "--exec", exe.to_str().unwrap()])
            .args(["--pass-env", "APP_ROOT"])
            .output()
            .unwrap();
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let ran = root.join("bin").join("ran");
    assert_eq!(run()["diagnostics"][0]["code"], "KS_IO");
    assert!(!ran.exists());
    fs::write(root.join("index.html"), "built").unwrap();
    assert_eq!(run()["result"]["code"], 0);
    assert!(ran.exists());
}

/// Parity rows 15-177 and 15-178: the editor that `KSCRIPT_CODE` names is
/// asked, told and shown, and nothing else is.
#[cfg(unix)]
#[test]
fn the_editor_commands_tell_the_editor_what_to_do() {
    use std::os::unix::fs::PermissionsExt;
    let p =
        Project::new("editors").offline(support::Catalogue::new().add(support::stand_in::ide()));
    p.invoke(&["lib", "add", "kscript/ide"], true);
    let editor = p.0.join("code");
    let log = p.0.join("asked");
    fs::write(
        &editor,
        format!(
            "#!/bin/sh\necho \"$@\" >> '{}'\ncase \"$1\" in --list-extensions) echo orimovo.kscript-ide@0.5.1;; esac\n",
            log.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).unwrap();
    let run = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        if let Some(catalogue) = &p.1 {
            command.env("KSCRIPT_CATALOG", catalogue);
        }
        let output = command
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", p.0.join("home"))
            .env("KSCRIPT_CODE", &editor)
            .current_dir(&p.0)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?} {output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["result"].take()
    };
    assert_eq!(
        run(&["ide", "list"])["editors"],
        json!([{"editor":"vscode","extension":"0.5.1"}])
    );
    assert_eq!(run(&["ide", "uninstall"])["editor"], "vscode");
    let asked = fs::read_to_string(&log).unwrap();
    assert_eq!(
        asked,
        "--list-extensions --show-versions\n--uninstall-extension orimovo.kscript-ide\n"
    );
    // A file the person names is handed over as it is.
    fs::write(p.0.join("own.vsix"), "own").unwrap();
    run(&["ide", "install", "--vsix", "own.vsix"]);
    let file = p.0.join("own.vsix").canonicalize().unwrap();
    assert!(
        fs::read_to_string(&log)
            .unwrap()
            .ends_with(&format!("--install-extension {} --force\n", file.display()))
    );
    assert!(file.exists());
}
