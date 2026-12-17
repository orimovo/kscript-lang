//! F17: without the `host` feature there is no `app` block, as there is no
//! `kscript serve`: the name is an unknown block library.
#![cfg(not(feature = "host"))]
use std::{fs, process::Command};

#[test]
fn an_app_block_is_not_available_in_the_production_build() {
    let root = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("ks-app-omitted-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("app.kscript"),
        "bootstrap {\n    routes(\"routes.kscript\")\n}\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&root)
        .env_remove("KSCRIPT_ENV")
        .args(["check", "app.kscript"])
        .output()
        .unwrap();
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(3), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_IMPORT", "{data}");
    let _ = fs::remove_dir_all(&root);
}
