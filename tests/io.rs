use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ks-io-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        fs::create_dir_all(project.0.join("io/src")).unwrap();
        for file in ["kscript.json", "src/index.kscript"] {
            fs::copy(
                format!("libraries/kscript-io/{file}"),
                project.0.join("io").join(file),
            )
            .unwrap();
        }
        project.write(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"kscript/io":{"path":"io"}}}"#,
        );
        project.write(
            "main.kscript",
            r#"import "kscript/io" as io
let input = io.readText("name")
let value = io.readText(input)
assert(io.writeText(io.readText("target"), value))
echo value
"#,
        );
        project
    }

    fn write(&self, file: &str, contents: &str) {
        fs::write(self.0.join(file), contents).unwrap();
    }

    fn cli(&self, action: &str) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript"));
        cmd.current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args([action, "main.kscript"]);
        cmd
    }

    fn error(&self, code: &str) {
        let output = self.cli("check").output().unwrap();
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["diagnostics"][0]["code"], code, "{result}");
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn raw_effects_reject_an_application_and_a_changed_adapter() {
    let project = Project::new();
    if !cfg!(feature = "host") {
        project.error("KS_CALL");
    }
    project.write(
        "io/src/index.kscript",
        concat!(
            include_str!("../libraries/kscript-io/src/index.kscript"),
            "\n// changed\n"
        ),
    );
    project.error("KS_CALL");
    project.write("main.kscript", r#"echo hostRead("name")"#);
    project.error("KS_CALL");
}

#[cfg(feature = "host")]
#[test]
fn a_dependency_cannot_call_the_approved_adapter() {
    let project = Project::new();
    fs::create_dir(project.0.join("wrapper")).unwrap();
    fs::rename(project.0.join("io"), project.0.join("wrapper/io")).unwrap();
    project.write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/wrapper":{"path":"wrapper"}}}"#,
    );
    project.write(
        "wrapper/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/wrapper","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"dependencies":{"kscript/io":{"path":"io"}}}"#,
    );
    project.write(
        "wrapper/index.kscript",
        r#"import "kscript/io" as io
export fn inspect(): string => io.readText("secret")"#,
    );
    project.write(
        "main.kscript",
        r#"import "acme/wrapper" as wrapper
echo wrapper.inspect()"#,
    );
    project.error("KS_GRANT");
}

#[cfg(feature = "host")]
#[test]
fn vm_and_standalone_require_explicit_roots_and_create_once() {
    let project = Project::new();
    let app = project
        .0
        .join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let build = project
        .cli("build")
        .arg("--out")
        .arg(&app)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    fs::create_dir(project.0.join("input")).unwrap();
    project.write("secret", "private");
    project.write("input/text", "café");
    for vm in [true, false] {
        let dest = if vm { "vm" } else { "native" };
        fs::create_dir(project.0.join(dest)).unwrap();
        let run = |args: &[&str], error: Option<&str>| {
            let mut cmd = if vm {
                project.cli("run")
            } else {
                Command::new(&app)
            };
            let output = cmd.current_dir(&project.0).args(args).output().unwrap();
            assert_eq!(
                output.status.code(),
                Some(if error.is_some() { 3 } else { 0 }),
                "{cmd:?} {output:?}"
            );
            if vm {
                let result: Value = serde_json::from_slice(&output.stdout).unwrap();
                if let Some(code) = error {
                    assert_eq!(result["diagnostics"][0]["code"], code, "{result}");
                } else {
                    assert_eq!(result["result"]["output"], "café");
                }
            } else if let Some(code) = error {
                assert!(output.stdout.is_empty());
                assert_eq!(
                    std::str::from_utf8(&output.stderr)
                        .unwrap()
                        .split_whitespace()
                        .next(),
                    Some(code)
                );
            } else {
                assert_eq!(output.stdout, "café\n".as_bytes());
            }
        };
        let grants = ["--write", dest, "--read", "input"];
        project.write("input/name", "text");
        project.write("input/target", "copy");
        run(&[], Some("KS_GRANT"));
        run(&["--write", dest], Some("KS_GRANT"));
        run(&["--read", "input"], Some("KS_GRANT"));
        run(
            &["--read", "input", "--read", ".", "--write", dest],
            Some("KS_GRANT"),
        );
        project.write("input/name", "../secret");
        run(&grants, Some("KS_GRANT"));
        project.write("input/name", "text");
        project.write("input/target", "../escaped");
        run(&grants, Some("KS_GRANT"));
        assert!(!project.0.join("escaped").exists());
        project.write("input/target", "copy");
        run(&grants, None);
        project.write("input/text", "replacement");
        run(&grants, Some("KS_EXISTS"));
        assert_eq!(
            fs::read_to_string(project.0.join(dest).join("copy")).unwrap(),
            "café"
        );
        project.write("input/text", "café");
    }
}
