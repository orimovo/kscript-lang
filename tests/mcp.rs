#[cfg(feature = "mcp")]
mod support;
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
            .env(
                "KSCRIPT_CATALOG",
                support::catalogue_for(support::Catalogue::new().add(support::stand_in::mcp())),
            )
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
fn protocol_is_reusable_as_a_locked_source_library_on_both_backends() {
    let project = Project::with_source(
        r#"import "kscript/mcp" as mcp
let catalog = '{"calls":["example"]}'
let init = mcp.reply({id: 0, method: "initialize"}, false, catalog, "1.2.3")
assert(init?.result.serverInfo.version == "1.2.3")
assert(init?.result.protocolVersion == "2025-06-18")
assert(mcp.reply({method: "ping"}, false, catalog, "") == null)
assert(mcp.reply([], false, catalog, "") == null)
let ping = mcp.reply({id: null, method: "ping"}, false, catalog, "")
assert(ping == {jsonrpc: "2.0", id: null, result: {}})
let list = mcp.reply({id: 1, method: "resources/list"}, false, catalog, "")
let resource = list?.result.resources[0]
let read = {id: "a", method: "resources/read", params: {uri: resource.uri}}
let content = mcp.reply(read, false, catalog, "")
assert(content?.result.contents[0].text === catalog)
let bad = mcp.reply(read->set("params", false), false, catalog, "")
assert(bad?.error.code == -32002)
let unknown = mcp.reply({id: 3, method: "tools/call"}, false, catalog, "")
assert(unknown?.error.code == -32601)
let invalid = mcp.reply(null, true, catalog, "")
assert(invalid == {jsonrpc: "2.0", id: null, error: {code: -32700, message: "Parse error"}})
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
fn transcript(mut command: Command, input: &str, status: i32) -> Vec<Value> {
    use std::{io::Write, process::Stdio};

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
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[cfg(feature = "mcp")]
#[test]
fn opted_in_dev_server_returns_the_describe_catalogue() {
    let project = Project::new();
    project.manifest(MANIFEST);
    let describe = invoke(project.command(&["describe"]), 0);
    let input = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":"list","method":"resources/list"}
{"jsonrpc":"2.0","id":2,"method":"resources/read","params":{"uri":"kscript://language/calls"}}
{"jsonrpc":"2.0","id":null,"method":"ping"}
"#;
    for command in [
        project.mcp(None, &["--env", "dev"]),
        project.mcp(Some("dev"), &[]),
    ] {
        let replies = transcript(command, input, 0);
        assert_eq!(replies.len(), 4);
        assert_eq!(
            replies[0],
            json!({"jsonrpc":"2.0","id":1,"result":{
                "protocolVersion":"2025-06-18",
                "capabilities":{"resources":{}},
                "serverInfo":{"name":"kscript","version":env!("CARGO_PKG_VERSION")}
            }})
        );
        let uri = "kscript://language/calls";
        assert_eq!(
            replies[1],
            json!({"jsonrpc":"2.0","id":"list","result":{"resources":[{
                "uri":uri,"name":"KScript call signatures","mimeType":"application/json"
            }]}})
        );
        assert_eq!(
            replies[2],
            json!({"jsonrpc":"2.0","id":2,"result":{"contents":[{
                "uri":uri,"mimeType":"application/json","text":describe["result"].to_string()
            }]}})
        );
        assert_eq!(replies[3], json!({"jsonrpc":"2.0","id":null,"result":{}}));
    }
    assert_eq!(fs::read_dir(&project.0).unwrap().count(), 1);
    assert_eq!(
        fs::read_to_string(project.0.join("kscript.json")).unwrap(),
        MANIFEST
    );
}

#[cfg(feature = "mcp")]
#[test]
fn invalid_inputs_do_not_expose_resources_or_interrupt_the_session() {
    let project = Project::new();
    project.manifest(MANIFEST);
    let input = r#"bad json
null
[]
{"jsonrpc":"2.0","method":"resources/read","params":{"uri":"file:///secret"}}
{"jsonrpc":"2.0","id":1,"method":"resources/read","params":{"uri":"file:///secret"}}
{"jsonrpc":"2.0","id":2,"method":"resources/read"}
{"jsonrpc":"2.0","id":3,"method":"resources/read","params":[]}
{"jsonrpc":"2.0","id":4,"method":"resources/read","params":{"uri":true}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"run"}}
{"jsonrpc":"2.0","id":6,"method":false}
{"jsonrpc":"2.0","id":"🧭","method":"ping"}
"#;
    let replies = transcript(project.mcp(Some("local"), &[]), input, 0);
    assert_eq!(replies.len(), 8);
    assert_eq!(
        replies[0],
        json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}})
    );
    for (id, reply) in replies.iter().enumerate().take(7).skip(1) {
        let (code, message) = if id <= 4 {
            (-32002, "Unknown resource")
        } else {
            (-32601, "Unknown method")
        };
        assert_eq!(
            reply,
            &json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
        );
    }
    assert_eq!(replies[7], json!({"jsonrpc":"2.0","id":"🧭","result":{}}));
}

#[cfg(feature = "mcp")]
#[test]
fn request_limit_counts_each_newline_and_stops_before_dispatch() {
    let project = Project::new();
    project.manifest(MANIFEST);
    let ping = r#"{"jsonrpc":"2.0","id":"ok","method":"ping"}"#;
    let at_limit = format!("{ping:65535}\n");
    let input = format!("{at_limit} {at_limit}");
    let replies = transcript(project.mcp(Some("dev"), &[]), &input, 3);
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[0], json!({"jsonrpc":"2.0","id":"ok","result":{}}));
    assert_eq!(replies[1]["diagnostics"][0]["code"], "KS_MCP_IO");
}
