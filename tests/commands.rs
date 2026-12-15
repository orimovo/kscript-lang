#![cfg(feature = "ide")]
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};
struct Project(PathBuf);
impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("ks-{}-{}", name, std::process::id()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn invoke(&self, args: &[&str], ok: bool) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", self.0.join("home"))
            .env("KSCRIPT_CODE", self.0.join("missing"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.success(), ok, "{args:?} {output:?}");
        let mut reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        if ok {
            reply["result"].take()
        } else {
            reply["diagnostics"][0]["code"].take()
        }
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
#[test]
fn explicit_add_never_runs_the_editor_or_package_hooks() {
    let p = Project::new("cmd");
    assert_eq!(p.invoke(&["ide", "install"], false), "KS_IDE_DEPENDENCY");
    p.invoke(&["lib", "add", "kscript/ide"], true);
    assert_eq!(p.invoke(&["ide", "install"], false), "KS_EDITOR_MISSING");
    assert_eq!(
        p.invoke(&["ide", "install", "--env", "prod"], false),
        "KS_TOOL_ENVIRONMENT"
    );
    assert_eq!(p.invoke(&["ide", "bad"], false), "KS_IDE_USAGE");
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
    for id in [
        "kscript/test@latest",
        "kscript/test@^0.1.0",
        "kscript/test@0.1.0",
    ] {
        assert_eq!(p.invoke(&["lib", "add", id], true)["version"], "0.1.0");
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
