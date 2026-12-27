use crate::support;
use serde_json::Value;
#[cfg(feature = "mcp")]
use serde_json::json;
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

    #[cfg(feature = "mcp")]
    fn with_source(main: &str) -> Self {
        let project = Self::new();
        project.manifest(r#"{"schemaVersion":1,"devDependencies":{"kscript/mcp":{"path":"mcp"}}}"#);
        support::adapter("mcp", &project.0.join("mcp"));
        fs::write(project.0.join("main.test.kscript"), main).unwrap();
        project
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command
            .current_dir(&self.0)
            .env("KSCRIPT_HOME", self.0.join("empty-home"))
            .env("KSCRIPT_CATALOG", support::mcp_catalogue().0)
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
fn context_names_mcp_only_with_its_package_and_always_reports_linkage() {
    let project = Project::new();
    let context = invoke(project.command(&["context"]), 0);
    let result = &context["result"];
    assert_eq!(result["environment"], "prod");
    // The project declares nothing and neither does this computer's user. A
    // build without `ide` has no library commands, so it names every command.
    let named = result["commands"].as_array().unwrap();
    let mcp = named.iter().any(|cmd| cmd == "mcp");
    assert_eq!(mcp, !cfg!(feature = "ide"), "{named:?}");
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
fn protocol_is_reusable_as_a_locked_source_library_on_both_backends() {
    let project = Project::with_source(
        r#"import "kscript/mcp" as mcp
let context = {catalog: '{"calls":["example"]}', version: "1.2.3", pages: [], make: [], project: false}
fn send(message: any): any => mcp.reply({jsonrpc: "2.0"}->merge(message), false, {catalog: "[]", version: "1.2.3", pages: [], make: [], project: false}, [])
let init = send({id: 0, method: "initialize"})
assert(init?.reply.result.serverInfo.version == "1.2.3")
assert(send({method: "ping"}) == null)
assert(send({id: null, method: "ping"}) == {reply: {jsonrpc: "2.0", id: null, result: {}}})
let resource = send({id: 1, method: "resources/list"})?.reply.result.resources[0]
let content = send({id: "a", method: "resources/read", params: {uri: resource.uri}})
assert(content?.reply.result.contents[0].text === "[]")
assert(send({id: "a", method: "resources/read", params: {}})?.reply.error.code == -32002)
assert(send({id: 3, method: "tools/none"})?.reply.error.code == -32601)
assert(mcp.reply(null, true, context, [])?.reply.error.code == -32700)
echo resource.uri
"#,
    );
    let lock = invoke(
        project.command(&["lock", "main.test.kscript", "--env", "dev"]),
        0,
    );
    let graph = invoke(
        project.command(&[
            "tree",
            "main.test.kscript",
            "--why",
            "kscript/mcp",
            "--env",
            "dev",
        ]),
        0,
    );
    let source = "mcp/src/index.kscript";
    assert_eq!(graph["result"]["entry"], source);
    assert_eq!(graph["result"]["effectiveGrants"], json!([]));
    assert_eq!(
        graph["result"]["sourceSha256"][source],
        lock["result"]["files"][source]["sha256"]
    );
    let vm = invoke(
        project.command(&["run", "main.test.kscript", "--env", "dev", "--locked"]),
        0,
    );
    assert_eq!(vm["result"]["output"], "kscript://language/calls");
    let binary = format!("app{}", std::env::consts::EXE_SUFFIX);
    invoke(
        project.command(&[
            "build",
            "main.test.kscript",
            "--out",
            &binary,
            "--env",
            "dev",
            "--locked",
        ]),
        0,
    );
    let native = Command::new(project.0.join(binary)).output().unwrap();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(native.stdout, b"kscript://language/calls\n");
    assert!(native.stderr.is_empty());
}

#[cfg(feature = "mcp")]
#[test]
fn local_source_obeys_selection_and_does_not_enable_the_server() {
    let source = "import \"kscript/mcp\" as mcp\necho mcp.";
    let project = Project::with_source(source);
    // Even a custom label in the regular dependencies cannot promote the tool.
    project.manifest(
        r#"{"schemaVersion":1,"dependencies":{"kscript/mcp":{"path":"mcp","labels":["custom"]}}}"#,
    );
    let offset = source.len().to_string();
    let complete = |environment| {
        invoke(
            project.command(&[
                "complete",
                "main.test.kscript",
                &offset,
                "--env",
                environment,
            ]),
            0,
        )["result"]["items"]
            .clone()
    };
    assert_eq!(complete("dev"), json!(["reply()"]));
    assert_eq!(complete("prod"), json!([]));
    rejected(project.mcp(Some("dev"), &[]), "KS_MCP_DEPENDENCY");
    invoke(project.command(&["lib", "get", "--omit=dev"]), 0);
    assert_eq!(complete("dev"), json!([]));
    fs::write(
        project.0.join("main.test.kscript"),
        r#"import "kscript/mcp" as mcp"#,
    )
    .unwrap();
    rejected(
        project.command(&["run", "main.test.kscript", "--env", "dev"]),
        "KS_IMPORT",
    );
    invoke(project.command(&["lib", "get"]), 0);
    rejected(project.command(&["run", "main.test.kscript"]), "KS_IMPORT");
}

#[cfg(feature = "mcp")]
mod server;
