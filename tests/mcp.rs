use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const MANIFEST: &str =
    r#"{"schemaVersion":1,"devDependencies":{"kscript/mcp":{"version":"0.1.0"}}}"#;

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "ks-mcp-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn manifest(&self, contents: &str) {
        fs::write(self.0.join("kscript.json"), contents).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command
            .current_dir(&self.0)
            .env("KSCRIPT_HOME", self.0.join("empty-home"))
            .env_remove("KSCRIPT_ENV")
            .args(args);
        command
    }

    fn mcp(&self, env: Option<&str>, args: &[&str]) -> Command {
        let mut command = self.command(&["mcp"]);
        if let Some(value) = env {
            command.env("KSCRIPT_ENV", value);
        }
        command.args(args);
        command
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn invoke(mut command: Command, status: i32) -> Value {
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(status), "{command:?} {output:?}");
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["schemaVersion"], 1);
    response
}

fn rejected(command: Command, code: &str) {
    let response = invoke(command, 3);
    assert_eq!(response["diagnostics"][0]["code"], code, "{response}");
    assert!(response.get("result").is_none());
}

#[test]
fn context_always_advertises_mcp_and_reports_linkage() {
    let project = Project::new();
    let context = invoke(project.command(&["context"]), 0);
    let result = &context["result"];
    assert_eq!(result["environment"], "prod");
    assert!(
        result["commands"]
            .as_array()
            .unwrap()
            .iter()
            .any(|cmd| cmd == "mcp")
    );
    assert_eq!(
        result["toolLibraries"]["kscript/mcp"]["linked"],
        cfg!(feature = "mcp")
    );
}

#[test]
fn production_and_invalid_environments_stop_before_project_lookup() {
    let project = Project::new();
    rejected(project.mcp(None, &[]), "KS_MCP_ENVIRONMENT");
    project.manifest(MANIFEST);
    rejected(project.mcp(None, &[]), "KS_MCP_ENVIRONMENT");
    rejected(
        project.mcp(Some("dev"), &["--env", "prod"]),
        "KS_MCP_ENVIRONMENT",
    );
    rejected(
        project.mcp(Some("prod"), &["--env", "dev"]),
        "KS_ENVIRONMENT",
    );
    rejected(project.mcp(Some("unknown"), &[]), "KS_ENVIRONMENT");
    rejected(project.mcp(None, &["--env", "unknown"]), "KS_ENVIRONMENT");
}

#[test]
fn development_requires_a_local_project_and_declared_tool() {
    let project = Project::new();
    rejected(project.mcp(None, &["--env", "dev"]), "KS_MCP_DEPENDENCY");
    project.manifest(r#"{"schemaVersion":1}"#);
    rejected(project.mcp(Some("dev"), &[]), "KS_MCP_DEPENDENCY");
}

#[test]
fn invalid_declarations_are_rejected_before_linkage_is_checked() {
    let project = Project::new();
    for manifest in [
        MANIFEST.replace("0.1.0", "0.2.0"),
        MANIFEST.replace("devDependencies", "undeclaredTools"),
        MANIFEST.replace(r#""version""#, r#""version":"latest","version""#),
        MANIFEST.replace("1,", r#"1,"hooks":{},"#),
    ] {
        project.manifest(&manifest);
        rejected(project.mcp(Some("dev"), &[]), "KS_MANIFEST");
    }
}

#[cfg(unix)]
#[test]
fn a_linked_project_manifest_cannot_enable_mcp() {
    let project = Project::new();
    let target = project.0.join("other.json");
    fs::write(&target, MANIFEST).unwrap();
    std::os::unix::fs::symlink(target, project.0.join("kscript.json")).unwrap();
    rejected(project.mcp(Some("dev"), &[]), "KS_IMPORT_PATH");
}

#[cfg(not(feature = "mcp"))]
#[test]
fn a_dev_dependency_cannot_enable_an_unlinked_library() {
    let project = Project::new();
    project.manifest(MANIFEST);
    rejected(project.mcp(None, &["--env", "dev"]), "KS_MCP_UNAVAILABLE");
    rejected(project.mcp(Some("dev"), &[]), "KS_MCP_UNAVAILABLE");
}

#[cfg(feature = "mcp")]
#[test]
fn opted_in_dev_server_returns_the_describe_catalogue() {
    use std::{io::Write, process::Stdio};

    let project = Project::new();
    project.manifest(MANIFEST);
    let describe = invoke(project.command(&["describe"]), 0);
    let input = r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"resources/read","params":{"uri":"kscript://language/calls"}}
"#;
    for mut command in [
        project.mcp(None, &["--env", "dev"]),
        project.mcp(Some("dev"), &[]),
    ] {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let replies: Vec<Value> = std::str::from_utf8(&output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0]["id"], 1);
        assert_eq!(replies[1]["id"], 2);
        let text = replies[1]["result"]["contents"][0]["text"]
            .as_str()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap(),
            describe["result"]
        );
    }
    assert_eq!(fs::read_dir(&project.0).unwrap().count(), 1);
    assert_eq!(
        fs::read_to_string(project.0.join("kscript.json")).unwrap(),
        MANIFEST
    );
}
