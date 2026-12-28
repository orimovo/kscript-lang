//! `"databases"` beside `kscript/sql` lists the further databases that a
//! program may reach. The compiler and the host both refuse any other.
#![cfg(all(unix, feature = "ide"))]

use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Output, Stdio},
};

// Answers each frame with nothing, and writes down that it was asked.
const PROVIDER: &str = r#"#!/bin/sh
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" 2>/dev/null >/dev/null
    echo frame >> frames
    printf '\004\000\000\000\000\000\000\000'
done
"#;

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("kscript-named-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for folder in ["sql", "tool"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let project = Self(root.canonicalize().unwrap());
        for (folder, id, code) in [
            (
                "sql",
                "kscript/sql",
                "export fn on(name: written string): string => name\n",
            ),
            (
                "tool",
                "acme/tool",
                "export fn ask(fields: list<string>): any => hostService(fields)\n\
                 export fn read(fields: list<string>): any => hostServiceRead(fields)\n",
            ),
        ] {
            let manifest = json!({"schemaVersion": 1, "kind": "library", "name": id,
                "version": "1.0.0", "exports": {".": "index.kscript"}});
            project.put(&format!("{folder}/kscript.json"), &manifest.to_string());
            project.put(&format!("{folder}/index.kscript"), code);
        }
        project.lists(json!(["reports"]));
        project.put("provider", PROVIDER);
        let mode = fs::Permissions::from_mode(0o700);
        fs::set_permissions(project.0.join("provider"), mode).unwrap();
        // A Mac scans a new script before its first start.
        let warm = Command::new(project.0.join("provider"))
            .current_dir(&project.0)
            .stdin(Stdio::null())
            .status()
            .unwrap();
        assert!(warm.success());
        project
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    /// `databases` as the application writes it beside `kscript/sql`.
    fn lists(&self, databases: Value) {
        let mut manifest = json!({"schemaVersion": 1, "dependencies": {
            "kscript/sql": {"path": "sql", "service": true},
            "acme/tool": {"path": "tool", "host": ["service"]}}});
        if !databases.is_null() {
            manifest["dependencies"]["kscript/sql"]["databases"] = databases;
        }
        self.put("kscript.json", &manifest.to_string());
    }

    fn kscript(&self, words: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(words)
            .current_dir(&self.0)
            .env_remove("CI")
            .env_remove("KSCRIPT_ENV")
            .output()
            .unwrap()
    }

    /// Whether the run worked, and what it said. The entry imports both.
    fn run(&self, body: &str) -> (bool, String) {
        self.put(
            "main.kscript",
            &format!("import \"kscript/sql\" as sql\nimport \"acme/tool\" as tool\n{body}\n"),
        );
        let _ = fs::remove_file(self.0.join("frames"));
        if !self.0.join("kscript.lock").exists() {
            self.kscript(&["lock", "main.kscript"]);
        }
        let service = self.0.join("provider");
        let output = self.kscript(&[
            "run",
            "main.kscript",
            "--service",
            service.to_str().unwrap(),
        ]);
        let said = [&output.stdout[..], &output.stderr[..]].concat();
        (
            output.status.success(),
            String::from_utf8_lossy(&said).into_owned(),
        )
    }

    fn asked(&self) -> bool {
        self.0.join("frames").exists()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ask(fields: &str) -> String {
    format!("tool.ask([{fields}])")
}

#[test]
fn only_a_listed_database_is_reached() {
    let project = Project::new("listed");
    let (ok, said) = project.run(&ask(r#""sql.on", "reports", "sql.query""#));
    assert!(ok && project.asked(), "{said}");
    let (ok, said) = project.run("echo sql.on(\"reports\")");
    assert!(ok, "{said}");
    // Written in the source: the compiler refuses it, and nothing runs.
    for body in ["echo sql.on(\"secret\")", "echo sql.on(name: \"secret\")"] {
        let (ok, said) = project.run(&format!("{}\n{body}", ask(r#""sql.query""#)));
        assert!(!ok && said.contains("KS_GRANT"), "{said}");
        assert!(!project.asked(), "{said}");
    }
    // Only the run knows the name, or no `sql.on` of the library is used.
    for fields in [
        r#""sql.on", "secret", "sql.query""#,
        r#""sql.on", "", "sql.query""#,
        r#""sql.on", "reports,secret", "sql.query""#,
        r#""sql.on""#,
        r#""stream", "1", "1000", "sql.on", "secret", "sql.query""#,
        r#""within", "1", "1000", "read", "sql.query""#,
    ] {
        let (ok, said) = project.run(&ask(fields));
        assert!(!ok && said.contains("KS_GRANT"), "{fields}: {said}");
        assert!(!project.asked(), "{fields}: {said}");
    }
    // Without a list there is none.
    project.lists(Value::Null);
    let (ok, said) = project.run(&ask(r#""sql.on", "reports", "sql.query""#));
    assert!(
        !ok && said.contains("KS_GRANT") && !project.asked(),
        "{said}"
    );
}

#[test]
fn the_list_is_checked_and_locked() {
    let project = Project::new("locked");
    for wrong in [
        json!([]),
        json!("reports"),
        json!(["Reports"]),
        json!(["reports", "reports"]),
        json!(["a,b"]),
        json!([1]),
        json!((0..17).map(|n| format!("d{n}")).collect::<Vec<_>>()),
    ] {
        project.lists(wrong.clone());
        let (ok, said) = project.run("");
        assert!(!ok && said.contains("KS_MANIFEST"), "{wrong}: {said}");
    }
    // Only beside `kscript/sql`, and only with the service.
    for dependencies in [
        json!({"acme/tool": {"path": "tool", "service": true, "databases": ["reports"]}}),
        json!({"kscript/sql": {"path": "sql", "databases": ["reports"]}}),
    ] {
        let manifest = json!({"schemaVersion": 1, "dependencies": dependencies});
        project.put("kscript.json", &manifest.to_string());
        let output = project.kscript(&["lock", "main.kscript"]);
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(said.contains("KS_MANIFEST"), "{said}");
    }
    // One name more is a new right, which a person accepts with `kscript lock`.
    project.lists(json!(["reports"]));
    let (ok, said) = project.run("");
    assert!(ok, "{said}");
    project.lists(json!(["reports", "secret"]));
    let (ok, said) = project.run("");
    assert!(!ok && said.contains("KS_LOCK_DRIFT"), "{said}");
    assert!(said.contains("database:secret"), "{said}");
}

#[test]
fn a_built_program_keeps_the_list() {
    let project = Project::new("built");
    let secret = ask(r#""sql.on", "secret", "sql.query""#);
    let body = format!(
        "{}\necho \"listed\"\n{secret}",
        ask(r#""sql.on", "reports", "sql.query""#)
    );
    project.run(&body);
    let output = project.kscript(&["build", "main.kscript", "--out", "app"]);
    assert!(output.status.success(), "{output:?}");
    let output = Command::new(project.0.join("app"))
        .args(["--service".as_ref(), project.0.join("provider").as_os_str()])
        .current_dir(&project.0)
        .output()
        .unwrap();
    let said = [&output.stdout[..], &output.stderr[..]].concat();
    let said = String::from_utf8_lossy(&said);
    assert!(!output.status.success(), "{said}");
    assert!(
        said.contains("listed") && said.contains("KS_GRANT"),
        "{said}"
    );
}

#[test]
fn a_listed_database_is_read_also_side_by_side() {
    let project = Project::new("reads");
    let read = |name: &str, op: &str| format!(r#"tool.read(["sql.on", "{name}", "{op}"])"#);
    let listed = read("reports", "sql.query");
    let entries = format!("let found = parallel {{ one: {listed}, two: {listed} }}\necho 1");
    for body in [listed.as_str(), entries.as_str()] {
        let (ok, said) = project.run(body);
        assert!(ok && project.asked(), "{body}: {said}");
    }
    for (body, code) in [
        (read("secret", "sql.query"), "KS_GRANT"),
        (
            format!(
                "let found = parallel {{ one: {listed}, two: {} }}",
                read("secret", "sql.query")
            ),
            "KS_GRANT",
        ),
        // A read sends nothing that writes.
        (read("reports", "sql.execute"), "KS_READ_ONLY"),
        (read("reports", "sql.executeReturning"), "KS_READ_ONLY"),
    ] {
        let (ok, said) = project.run(&body);
        assert!(!ok && said.contains(code), "{body}: {said}");
    }
}
