//! `build --out PATH --native --release`: only the final executable of a
//! one-shot native build is optimised across the whole program.
use serde_json::Value;
use std::{
    env::consts::EXE_SUFFIX,
    fs,
    path::PathBuf,
    process::{Command, Output},
};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(label: &str, source: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-release-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        fs::write(root.join("main.kscript"), source).unwrap();
        Self(root)
    }

    fn cli(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(["build", "main.kscript"])
            .args(args);
        command
    }
}

fn code(output: &Output) -> String {
    assert!(!output.status.success(), "{output:?}");
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    reply["diagnostics"][0]["code"].as_str().unwrap().to_owned()
}

#[test]
fn a_release_build_is_smaller_and_stops_in_the_same_place() {
    let project = Project::new(
        "same",
        "fn double(n: int): int => n * 2\necho double(21)\nlet most = 9223372036854775807\necho double(most)",
    );
    let build = |name: &str, extra: &[&str]| {
        let name = format!("{name}{EXE_SUFFIX}");
        let args = [&["--out", &name, "--native"], extra].concat();
        // Compare with the optimised default, not the tests' unoptimised one.
        let output = project
            .cli(&args)
            .env_remove("KSCRIPT_TEST_NO_OPT")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let app = project.0.join(name);
        let run = Command::new(&app).output().unwrap();
        (fs::metadata(app).unwrap().len(), run)
    };
    let (size, plain) = build("plain", &[]);
    let (small, release) = build("release", &["--release"]);
    assert!(small < size, "{small} is not below {size}");
    assert_eq!(plain.status.code(), Some(3), "{plain:?}");
    assert_eq!(release, plain);
}

#[test]
fn sessions_and_the_bundled_runtime_refuse_it() {
    let project = Project::new("refuse", "echo 1");
    for args in [
        &["--session", "--native", "--release"][..],
        &["--session", "--release"],
        &["--out", "app", "--fast", "--release"],
        &["--out", "app", "--release"],
        &["--out", "app", "--release", "--native"],
        &["--out", "app", "--native", "--release", "--release"],
    ] {
        let output = project.cli(args).output().unwrap();
        assert_eq!(code(&output), "KS_USAGE", "{args:?}");
        assert!(!project.0.join("app").exists(), "{args:?}");
    }
}

/// A stand-in compiler records what it is asked for.
#[cfg(unix)]
#[test]
fn only_the_released_executable_gets_the_flags() {
    use std::{io::Write, os::unix::fs::PermissionsExt, process::Stdio};
    let project = Project::new("flags", "echo 1");
    let tools = project.0.join("tools");
    fs::create_dir(&tools).unwrap();
    let rustc = tools.join("rustc");
    fs::write(
        &rustc,
        "#!/bin/sh\ncat >/dev/null\necho \"$*\" >>\"$KS_CALLS\"\nfor last; do :; done\necho built >\"$last\"\n",
    )
    .unwrap();
    fs::set_permissions(&rustc, fs::Permissions::from_mode(0o755)).unwrap();
    let calls = |args: &[&str], input: &str| -> Vec<bool> {
        let log = project.0.join("calls");
        let _ = fs::remove_file(&log);
        let mut child = project
            .cli(args)
            .env("PATH", format!("{}:/bin:/usr/bin", tools.display()))
            .env("KS_CALLS", &log)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        assert!(child.wait().unwrap().success());
        let text = fs::read_to_string(log).unwrap();
        for call in text.lines() {
            assert!(call.contains("overflow-checks=yes") && call.contains("strip=symbols"));
            assert_eq!(call.contains("lto=fat"), call.contains("codegen-units=1"));
        }
        text.lines().map(|call| call.contains("lto=fat")).collect()
    };
    assert_eq!(calls(&["--out", "a", "--native", "--release"], ""), [true]);
    assert_eq!(calls(&["--out", "b", "--native"], ""), [false]);
    assert_eq!(
        calls(&["--session", "--native"], "{\"out\":\"c\"}\n"),
        [false, false]
    );
}
