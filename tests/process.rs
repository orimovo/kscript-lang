use crate::support;
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let dir = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "process-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&dir).unwrap();
        let project = Self(dir);
        for adapter in ["process", "io"] {
            support::adapter(adapter, &project.0.join(adapter));
        }
        project.write(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{
                "kscript/process":{"path":"process"},"kscript/io":{"path":"io"}
            }}"#,
        );
        project.write(
            "main.test.kscript",
            "import \"kscript/process\" as p\necho p.run([])",
        );
        project
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.0.join(file), text).unwrap();
    }

    fn cli(&self, action: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args([action, "main.test.kscript"]);
        command
    }

    fn check_error(&self, code: &str) {
        let output = self.cli("check").output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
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
fn only_the_reviewed_adapter_can_call_host_process() {
    support::needs_released_catalogue!();
    let project = Project::new();
    if !cfg!(feature = "host") {
        project.check_error("KS_CALL");
    }
    let path = "process/src/index.kscript";
    let mut altered = fs::read_to_string(project.0.join(path)).unwrap();
    altered.push_str("\n// changed\n");
    project.write(path, &altered);
    project.check_error("KS_CALL");
    project.write("main.test.kscript", "echo hostProcess([])");
    project.check_error("KS_CALL");
}

#[cfg(feature = "host")]
#[test]
fn argument_types_and_transitive_access_are_checked_before_execution() {
    support::needs_released_catalogue!();
    let project = Project::new();
    for args in [r#""one string""#, r#"["text", 42]"#] {
        project.write(
            "main.test.kscript",
            &format!("import \"kscript/process\" as p\necho p.run({args})"),
        );
        project.check_error("KS_TYPE");
    }
    project.write(
        "wrapper.kscript",
        "import \"kscript/process\" as p\nexport fn invoke(): map => p.run([])",
    );
    project.write(
        "main.test.kscript",
        "import \"./wrapper.kscript\" as wrap\necho wrap.invoke()",
    );
    // The application's own wrapper has the entry's rights. Package files do
    // not: see app_file_grants.rs.
    let output = project.cli("check").output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[cfg(feature = "host")]
#[test]
fn standalone_includes_the_runner_only_for_process_operations() {
    support::needs_released_catalogue!();
    let project = Project::new();
    for needs_process in [true, false] {
        if !needs_process {
            project.write(
                "main.test.kscript",
                "import \"kscript/io\" as io\necho io.readText(\"file\")",
            );
        }
        let output = project.cli("emit-rust").output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        let source = result["result"]["source"].as_str().unwrap();
        assert_eq!(
            source.contains(include_str!("../src/process.rs")),
            needs_process
        );
    }
}

#[cfg(feature = "host")]
#[test]
fn locked_vm_and_standalone_run_only_the_granted_program_with_bounded_io() {
    support::needs_released_catalogue!();
    use std::{
        env::consts::EXE_SUFFIX,
        thread,
        time::{Duration, Instant},
    };

    let project = Project::new();
    let helper = project.0.join(format!("bin/trusted helper{EXE_SUFFIX}"));
    let app = project.0.join(format!("app{EXE_SUFFIX}"));
    fs::create_dir(project.0.join("bin")).unwrap();
    project.write("bin/hold", "");
    // Use a portable, known executable with no shell or external commands.
    project.write(
        "fixture.rs",
        r#"
use std::{env, io::{self, Read, Write}, process, thread, time::Duration};
fn main() {
    let args = env::args().skip(1).collect::<Vec<_>>();
    assert!(env::var_os("KSCRIPT_TEST_SECRET").is_none());
    assert_eq!(io::stdin().read(&mut [0]).unwrap(), 0);
    assert_eq!(env::current_dir().unwrap().file_name().unwrap(), "bin");
    match args.first().map(String::as_str) {
        None => (),
        Some("literal") => {
            assert_eq!(args, ["literal", "two words", "café", "", "$(echo x); *", "a\"b"]);
            print!("exact");
            eprint!("warning");
            process::exit(7);
        }
        Some("full") => {
            io::stderr().write_all(&vec![b'e'; 1 << 20]).unwrap();
            io::stdout().write_all(&vec![b'o'; 1 << 20]).unwrap();
        }
        Some("overflow") => {
            io::stdout().write_all(&vec![b'x'; (1 << 20) + 1]).unwrap();
            io::stdout().flush().unwrap();
            thread::sleep(Duration::from_secs(60));
        }
        Some("invalid") => io::stderr().write_all(&[255]).unwrap(),
        Some("slow") => thread::sleep(Duration::from_secs(60)),
        Some("inherit") => {
            process::Command::new(env::current_exe().unwrap()).arg("holder").spawn().unwrap();
        }
        Some("holder") => {
            for _ in 0..6000 {
                if !std::path::Path::new("hold").exists() { break; }
                thread::sleep(Duration::from_millis(10));
            }
        }
        _ => panic!("unexpected input"),
    }
}
"#,
    );
    let build_fixture = Command::new("rustc")
        .current_dir(&project.0)
        .args(["--edition=2024", "fixture.rs", "-o"])
        .arg(&helper)
        .output()
        .unwrap();
    assert!(build_fixture.status.success(), "{build_fixture:?}");
    // The first launch of a new executable can outlast the 5 s host deadline on
    // a loaded Windows runner (inferred: antivirus scan). Pay that here, not in
    // the first `p.run`. The deadline and the slow cases are unchanged.
    let start = Instant::now();
    let warm = Command::new(&helper)
        .current_dir(project.0.join("bin"))
        .env_clear()
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(warm.status.success(), "{warm:?}");
    eprintln!("first helper launch: {:?}", start.elapsed());
    project.write(
        "main.test.kscript",
        r#"import "kscript/process" as p
import "kscript/io" as io

let mode = io.readText("mode")
if mode == "ok" {
    let empty = p.run([])
    assert(empty.code == 0 and empty.output == "" and empty.errors == "")
    let result = p.run(args: ["literal", "two words", "café", "", "$(echo x); *", "a\"b"])
    assert(result.code == 7 and result.output == "exact" and result.errors == "warning")
    let full = p.run(["full"])
    assert(full.output.length == 1048576 and full.errors.length == 1048576)
    echo "pass"
} else {
    var args = [mode]
    if mode == "type" { args = [1] }
    if mode == "count" { args = "x"->repeat(65)->chars() }
    if mode == "bytes" { args = ["é"->repeat(8192), "x"] }
    if mode == "nul" { args = ["a\u0000b"] }
    echo p.run(args).code
}
"#,
    );
    let lock = project.cli("lock").output().unwrap();
    assert!(lock.status.success(), "{lock:?}");
    let build = project
        .cli("build")
        .arg("--out")
        .arg(&app)
        .arg("--locked")
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");

    let run = |mode: &str, flags: &[&str], error: Option<&str>| {
        project.write("mode", mode);
        thread::scope(|scope| {
            for vm in [true, false] {
                let mut command = if vm {
                    project.cli("run")
                } else {
                    Command::new(&app)
                };
                command
                    .current_dir(&project.0)
                    .stdin(fs::File::open(project.0.join("mode")).unwrap())
                    .env("KSCRIPT_TEST_SECRET", "private")
                    .args(["--read", "."])
                    .args(flags);
                if vm {
                    command.arg("--locked");
                }
                scope.spawn(move || {
                    let start = Instant::now();
                    // The holder can inherit the test runner's own capture
                    // pipes: on Windows its own, and on macOS those of the run
                    // that starts beside it, because a pipe there is made and
                    // marked private in two steps. Measure the CLI's exit
                    // independently of EOF on those outer pipes. The helper's
                    // two inner pipes must still be drained under the original
                    // host deadline.
                    let output = if mode == "inherit" {
                        let directory = command.get_current_dir().unwrap();
                        let stdout = directory.join(format!("out-{vm}"));
                        let stderr = directory.join(format!("err-{vm}"));
                        let status = command
                            .stdout(fs::File::create(&stdout).unwrap())
                            .stderr(fs::File::create(&stderr).unwrap())
                            .status()
                            .unwrap();
                        std::process::Output {
                            status,
                            stdout: fs::read(stdout).unwrap(),
                            stderr: fs::read(stderr).unwrap(),
                        }
                    } else {
                        command.output().unwrap()
                    };
                    // Below the helpers' 60 s lifetime, so a missed host deadline
                    // still fails; wide enough for a loaded CI runner.
                    assert!(
                        start.elapsed() < Duration::from_secs(30),
                        "{mode}: {command:?}"
                    );
                    assert_eq!(
                        output.status.code(),
                        Some(if error.is_some() { 3 } else { 0 }),
                        "{mode}: {command:?} {output:?}"
                    );
                    if vm {
                        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
                        if let Some(code) = error {
                            assert_eq!(result["diagnostics"][0]["code"], code, "{mode}: {result}");
                        } else {
                            assert_eq!(result["result"]["output"], "pass");
                        }
                    } else if let Some(code) = error {
                        assert!(output.stdout.is_empty());
                        assert_eq!(
                            std::str::from_utf8(&output.stderr)
                                .unwrap()
                                .lines()
                                // A refused `--exec` says why first.
                                .find(|line| !line.starts_with("--exec "))
                                .and_then(|line| line.split_whitespace().next()),
                            Some(code),
                            "{mode}: {output:?}"
                        );
                    } else {
                        assert_eq!(output.stdout, b"pass\n");
                    }
                });
            }
        });
    };
    let path = helper.to_str().unwrap();
    let grant = ["--exec", path];
    run("ok", &[], Some("KS_GRANT"));
    run("ok", &["--exec", "relative"], Some("KS_GRANT"));
    run("ok", &["--exec", &format!("{path}/")], Some("KS_GRANT"));
    run(
        "ok",
        &["--exec", project.0.to_str().unwrap()],
        Some("KS_GRANT"),
    );
    run("ok", &["--exec", path, "--exec", path], Some("KS_GRANT"));
    #[cfg(unix)]
    {
        let link = project.0.join("link");
        std::os::unix::fs::symlink(&helper, &link).unwrap();
        // The link is followed once, as the run starts.
        run("ok", &["--exec", link.to_str().unwrap()], None);
        let script = project.0.join("fixture.rs");
        run(
            "ok",
            &["--exec", script.to_str().unwrap()],
            Some("KS_GRANT"),
        );
    }
    #[cfg(windows)]
    {
        project.write("fixture.cmd", "exit 0");
        run(
            "ok",
            &["--exec", project.0.join("fixture.cmd").to_str().unwrap()],
            Some("KS_GRANT"),
        );
    }
    run("ok", &grant, None);
    for (mode, code) in [
        ("type", "KS_TYPE"),
        ("count", "KS_VALUE_LIMIT"),
        ("bytes", "KS_VALUE_LIMIT"),
        ("nul", "KS_ARGUMENT"),
        ("invalid", "KS_UTF8"),
        ("overflow", "KS_VALUE_LIMIT"),
        ("slow", "KS_PROCESS_TIMEOUT"),
        ("inherit", "KS_PROCESS_TIMEOUT"),
    ] {
        run(mode, &grant, Some(code));
    }
    fs::remove_file(project.0.join("bin/hold")).unwrap();
    // Allow independently exiting descendants to release the Windows executable.
    #[cfg(windows)]
    for _ in 0..100 {
        if fs::remove_file(&helper).is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// A program that is named in full and reached by no link runs without a line
/// on standard error, however the system writes its path.
#[cfg(feature = "host")]
#[test]
fn a_program_named_in_full_runs_without_a_line() {
    let folder = format!("ks-exec-quiet-{}", std::process::id());
    // As typed: Windows would write this with `\\?\` and long names.
    let typed = std::env::temp_dir();
    // macOS keeps it behind a link.
    #[cfg(unix)]
    let typed = typed.canonicalize().unwrap();
    let dir = typed.join(folder);
    fs::create_dir_all(&dir).unwrap();
    let tool = dir.join(format!("tool{}", std::env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_kscript"), &tool).unwrap();
    fs::write(dir.join("main.kscript"), "echo 1\n").unwrap();
    let dot = dir.join(".").join(tool.file_name().unwrap());
    for path in [&tool, &dot] {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&dir)
            .env_remove("KSCRIPT_ENV")
            // `echo` calls no host, so only a budget makes it read the flags.
            .args(["run", "main.kscript", "--steps", "1000000"])
            .args(["--exec", path.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stderr), "", "{path:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}
