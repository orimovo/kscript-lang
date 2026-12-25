use crate::support;
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn run(home: &Path, dir: &Path, args: &[&str], status: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(dir)
        .env("KSCRIPT_HOME", home.join(".kscript"))
        .env("KSCRIPT_CATALOG", support::mcp_catalogue().0)
        .env_remove("KSCRIPT_ENV")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(status), "{args:?} {out:?}");
    if out.stdout.is_empty() {
        assert_eq!(args[0], "mcp");
        assert_eq!(status, 0);
        return Value::Null;
    }
    let data: Value = serde_json::from_slice(&out.stdout).unwrap();
    if status == 0 {
        data["result"].clone()
    } else {
        data["diagnostics"][0]["code"].clone()
    }
}

#[test]
fn installed_tools_use_project_selection_before_user_defaults() {
    let root = std::env::temp_dir().join(format!("ks-starter-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let global = root.join(".kscript");
    let app = root.join("demo");
    let outside = |args: &[&str], status| run(&root, &root, args, status);
    outside(&["make", "app", "demo"], 0);
    assert_eq!(outside(&["make", "app", "demo"], 3), "KS_CREATE");
    fs::create_dir(&global).unwrap();
    fs::copy(app.join("kscript.json"), global.join("kscript.json")).unwrap();

    let local = |args: &[&str], status| run(&root, &app, args, status);
    let mcp = ["mcp", "--env", "local"];
    let available = if cfg!(feature = "mcp") { 0 } else { 3 };
    assert_eq!(
        outside(&["lib", "get", "--global", "--omit=local"], 0)["selected"],
        json!(["kscript/fmt"])
    );
    assert_eq!(outside(&mcp, 3), "KS_MCP_DEPENDENCY");
    assert!(!app.join("kscript.libs.lock").exists());
    let all = outside(&["lib", "get", "--global"], 0);
    assert_eq!(all["selected"], json!(["kscript/fmt", "kscript/mcp"]));
    let enabled = outside(&mcp, available);
    if available == 3 {
        assert_eq!(enabled, "KS_MCP_UNAVAILABLE");
    }
    assert_eq!(
        local(&["lib", "get", "--omit=dev"], 0)["selected"],
        json!([])
    );
    assert_eq!(local(&mcp, 3), "KS_MCP_DEPENDENCY");
    assert_eq!(
        local(&["fmt", "main.kscript", "--env", "ci"], 3),
        "KS_FMT_OMITTED"
    );
    assert_eq!(local(&["run", "main.kscript"], 0)["output"], "Hello joan");
    local(&["lib", "get"], 0);
    assert_eq!(local(&mcp, available), enabled);
    assert_eq!(local(&["mcp", "--env", "ci"], 3), "KS_MCP_ENVIRONMENT");

    fs::write(app.join("kscript.json"), "{}").unwrap();
    assert_eq!(local(&mcp, 3), "KS_MANIFEST");
    fs::remove_dir_all(root).unwrap();
}
