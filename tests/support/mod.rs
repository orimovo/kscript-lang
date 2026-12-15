// Host tests exercise the candidate release, including its exact source hashes.
// A compiler-only checkout can still test that forged adapters are refused.
use std::{fs, path::Path};
pub fn adapter(name: &str, dest: &Path) {
    fs::create_dir_all(dest.join("src")).unwrap();
    if !cfg!(feature = "host") && name != "mcp" && std::env::var_os("KSCRIPT_CATALOG").is_none() {
        let manifest = serde_json::json!({"schemaVersion":1,"kind":"library","name":format!("kscript/{name}"),"version":"0.1.0","exports":{".":"src/index.kscript"}});
        let code = match name {
            "io" => r#"export fn readText(path: string): string => hostRead(path)"#,
            "net" => r#"export fn line(s: string): string => hostExchange(s, "")"#,
            "redis" => r#"export fn ping(): string => hostExchange("PING", "")"#,
            "process" => r#"export fn run(args: list): any => hostProcess(args)"#,
            _ => unreachable!(),
        };
        fs::write(dest.join("kscript.json"), manifest.to_string()).unwrap();
        fs::write(dest.join("src/index.kscript"), format!("{code}\n")).unwrap();
        return;
    }
    let file = std::env::var_os("KSCRIPT_CATALOG")
        .expect("set KSCRIPT_CATALOG as described in docs/status.md");
    let catalog: serde_json::Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    for key in ["kscript.json", "src/index.kscript"] {
        let source = catalog["files"][format!("kscript-{name}/{key}")]
            .as_str()
            .unwrap();
        fs::write(dest.join(key), source).unwrap();
    }
}
