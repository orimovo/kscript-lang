//! `kscript run` with sidecars and steps from the released library, and
//! programs that only write down how they were started.
#![cfg(all(unix, feature = "host"))]
use crate::support;
use serde_json::Value;
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    /// `setup` is what the `local` environment returns.
    fn new(label: &str, setup: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-managed-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        for (name, extra) in [
            (
                "docker",
                "if [ \"$1\" = run ]; then printf '%064d\\n' 1; fi",
            ),
            ("record", ""),
        ] {
            let path = project.0.join(name);
            // Words stay apart: a start is one line, its arguments have a tab between them.
            let script = format!(
                "#!/bin/sh\nset -e\n{{\n    printf '%s\\t%s\\t%s' {name} \"${{APP_MODE-}}\" \"${{APP_KEY-}}\"\n    printf '\\t%s' \"$@\"\n    echo\n}} >>'{}/trace'\n{extra}\n",
                project.0.display()
            );
            fs::write(&path, script).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        project.run(&["lib", "add", "kscript/run"]).unwrap();
        fs::write(project.0.join("main.kscript"), "echo 'done'\n").unwrap();
        fs::write(project.0.join(".env.local"), "APP_KEY=fixture\n").unwrap();
        fs::write(
            project.0.join("environments.kscript"),
            format!(
                "import \"kscript/run\" as environment\nenvironment local(default) {{\n    fn build(setup: Setup) {{\n        let image = \"registry.example.org/team/app@sha256:\" + \"a\"->repeat(64)\n        return {setup}\n    }}\n}}\n"
            ),
        )
        .unwrap();
        project.run(&["deploy", "--lock"]).unwrap();
        project
    }

    /// The result, or the code of the refusal.
    fn run(&self, args: &[&str]) -> Result<Value, String> {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", self.0.join("home"))
            .args(args)
            .output()
            .unwrap();
        let mut reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        if output.status.success() {
            return Ok(reply["result"].take());
        }
        let code = reply["diagnostics"][0]["code"].as_str().unwrap();
        Err(code.to_owned())
    }

    fn managed(&self, program: (&str, &str), names: &[&str]) -> Result<Value, String> {
        let path = self.0.join(program.1);
        let mut args = vec!["run", program.0, path.to_str().unwrap()];
        for name in names {
            args.extend(["--pass-env", name]);
        }
        self.run(&args)
    }

    /// How each program was started: its name, the two variables, its arguments.
    fn trace(&self) -> Vec<Vec<String>> {
        let text = fs::read_to_string(self.0.join("trace")).unwrap_or_default();
        text.lines()
            .map(|line| line.split('\t').map(str::to_owned).collect())
            .collect()
    }
}

// A value that the project file sets reaches a program only when the caller
// names it too: `LD_PRELOAD` would be such a name.
#[test]
fn a_step_gets_a_variable_of_the_setup_only_when_it_is_passed() {
    support::needs_released_catalogue!();
    let project = Project::new(
        "variables",
        "setup->env(set: {APP_MODE: \"careful\"}, require: [\"APP_KEY\"])->steps(before: [[\"record\", \"first\"]], after: [[\"record\", \"last\"]])",
    );
    let step = ("--step-exec", "record");
    for names in [
        &[][..],
        &["APP_KEY"],
        &["APP_MODE"],
        &["APP_KEY", "APP_MODE", "APP_OTHER"],
    ] {
        let result = project.managed(step, names);
        assert_eq!(result, Err("KS_GRANT".to_owned()), "{names:?}");
        assert!(project.trace().is_empty(), "{names:?}");
    }
    project.managed(step, &["APP_KEY", "APP_MODE"]).unwrap();
    assert_eq!(
        project.trace(),
        [
            ["record", "careful", "fixture", "first"],
            ["record", "careful", "fixture", "last"]
        ]
    );
}

#[test]
fn a_read_only_service_starts_with_a_read_only_file_system() {
    support::needs_released_catalogue!();
    let project = Project::new(
        "read-only",
        "setup->service(name: \"locked\", image: image, readOnly: true, command: [\"locked\"])->service(name: \"open\", image: image, readOnly: false, command: [\"open\"])->service(name: \"plain\", image: image, command: [\"plain\"])",
    );
    project.managed(("--docker", "docker"), &[]).unwrap();
    let trace = project.trace();
    let starts: Vec<_> = trace.iter().filter(|start| start[3] == "run").collect();
    assert_eq!(starts.len(), 3);
    for start in starts {
        // What comes after the image goes to the service, not to Docker.
        let image = start.iter().position(|word| word.contains("@sha256:"));
        let (options, service) = start.split_at(image.unwrap());
        let locked = options.iter().any(|word| word == "--read-only");
        assert_eq!(locked, service[1] == "locked", "{start:?}");
    }
}
