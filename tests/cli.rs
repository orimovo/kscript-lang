use crate::support;
use serde_json::Value;
use std::{env, fs, process::Command};

#[test]
fn installed_command_preserves_plain_output_and_uses_its_own_global_root() {
    let root = env::temp_dir().join(format!("ks cli-{}", std::process::id()));
    let bin = root.join("bin");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&bin).unwrap();
    let cli = bin.join(format!("kscript{}", env::consts::EXE_SUFFIX));
    fs::write(bin.join(".kscript-install"), "0.1.0").unwrap();
    support::copy_program(env!("CARGO_BIN_EXE_kscript"), &cli);
    fs::write(
        root.join("kscript.json"),
        include_str!("../examples/starter/kscript.json"),
    )
    .unwrap();
    let invoke = |args: &[&str]| {
        let r = Command::new(&cli)
            .current_dir(&bin)
            .env_remove("KSCRIPT_HOME")
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        assert!(r.status.success(), "{args:?}: {r:?}");
        String::from_utf8(r.stdout).unwrap()
    };
    assert_eq!(
        invoke(&["--version"]),
        format!("kscript {}\n", env!("CARGO_PKG_VERSION"))
    );
    let version: Value = serde_json::from_str(&invoke(&["-V", "--json"])).unwrap();
    assert_eq!(version["result"]["version"], env!("CARGO_PKG_VERSION"));
    invoke(&["lib", "get", "--global", "--omit=local"]);
    assert!(root.join("kscript.libs.lock").is_file());
    let file = "demo script.kscript";
    fs::write(bin.join(file), "let x = 7").unwrap();
    assert_eq!(invoke(&[file]), "");
    fs::write(bin.join(file), "echo 'Joan'\necho ''").unwrap();
    assert_eq!(invoke(&[file]), "Joan\n\n");
    assert_eq!(invoke(&[file, "--json"]), invoke(&["run", file]));
    fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "host")]
#[test]
fn web_starter_is_offline_locked_and_refuses_replacement() {
    support::needs_released_catalogue!();
    // macOS may expose its private temporary directory through /var.
    // Resolve the test harness root while keeping the starter's refusal
    // of linked destination directories intact.
    let root = env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("ks-web-starter-{}", std::process::id()));
    let cli = env!("CARGO_BIN_EXE_kscript");
    let create = || {
        Command::new(cli)
            .args(["make", "app", "--web"])
            .arg(&root)
            .output()
            .unwrap()
    };
    let created = create();
    assert!(created.status.success(), "{created:?}");
    let app = root.join("web.kscript");
    let check = Command::new(cli)
        .arg("check")
        .arg(&app)
        .arg("--locked")
        .output()
        .unwrap();
    assert!(check.status.success(), "{check:?}");
    fs::write(&app, "echo 42").unwrap();
    assert!(!create().status.success());
    assert_eq!(fs::read_to_string(app).unwrap(), "echo 42");
    fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "host")]
#[test]
fn a_web_project_checks_after_a_clone_with_autocrlf() {
    support::needs_released_catalogue!();
    let base = env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("ks-autocrlf-{}", std::process::id()));
    fs::create_dir_all(&base).unwrap();
    let cli = env!("CARGO_BIN_EXE_kscript");
    let git = |folder: &std::path::Path, args: &[&str]| {
        let out = Command::new("git")
            .current_dir(folder)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", &base)
            .args(["-c", "user.name=Ada", "-c", "user.email=ada@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
    };
    let check = |folder: &std::path::Path| {
        let out = Command::new(cli)
            .current_dir(folder)
            .env_remove("KSCRIPT_ENV")
            .args(["check", "web.kscript", "--locked"])
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    let cloned = |to: &str| {
        let args = ["clone", "-q", "-c", "core.autocrlf=true", "made", to];
        git(&base, &args);
        base.join(to)
    };
    let made = base.join("made");
    let out = Command::new(cli)
        .args(["make", "app", "--web"])
        .arg(&made)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    git(&made, &["init", "-q"]);
    git(&made, &["add", "-A"]);
    git(&made, &["commit", "-q", "-m", "new"]);

    // A new project tells Git to keep its line ends.
    let new = cloned("new");
    let entry = fs::read_to_string(new.join("web.kscript")).unwrap();
    assert!(!entry.contains('\r'));
    let (passed, said) = check(&new);
    assert!(passed, "{said}");

    // An older one has no such line, and its libraries are no longer signed.
    git(&made, &["rm", "-q", ".gitattributes"]);
    git(&made, &["commit", "-q", "-m", "old"]);
    let old = cloned("old");
    let (passed, said) = check(&old);
    assert!(!passed);
    assert!(
        said.contains("Git changed the line ends of kscript/io"),
        "{said}"
    );
    assert!(
        said.contains("git checkout HEAD -- \\\"kscript-io\\\""),
        "{said}"
    );
    assert!(!said.contains("KS_LOCK_DRIFT"), "{said}");

    // What the message says gets them back.
    fs::write(old.join(".gitattributes"), "* text=auto eol=lf\n").unwrap();
    git(&old, &["add", ".gitattributes"]);
    git(&old, &["commit", "-q", "-m", "lf"]);
    for folder in ["kscript-io", "kscript-http", "kscript-html"] {
        git(&old, &["rm", "-r", "-q", "--cached", folder]);
        git(&old, &["checkout", "HEAD", "--", folder]);
    }
    let (passed, said) = check(&old);
    assert!(passed, "{said}");
    fs::remove_dir_all(base).unwrap();
}

#[cfg(feature = "host")]
#[test]
fn serve_checks_locks_and_grants_before_listening() {
    support::needs_released_catalogue!();
    let root = env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("ks-serve-{}", std::process::id()));
    let cli = env!("CARGO_BIN_EXE_kscript");
    let create = Command::new(cli)
        .args(["make", "app", "--web"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(create.status.success(), "{create:?}");
    // Exercise startup without accepting a connection, even on a startup failure.
    let script = root.join("web.kscript");
    let source = fs::read_to_string(&script).unwrap();
    let imports = source
        .lines()
        .take_while(|line| line.starts_with("import "))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(
        &script,
        format!("{imports}\necho io.readText(\"name.txt\")\nthrow Startup 'Startup failed'"),
    )
    .unwrap();
    let denied = |flags: &[&str], code| {
        let output = Command::new(cli)
            .current_dir(&root)
            .env_remove("KSCRIPT_ENV")
            .arg("serve")
            .args(if flags.first().is_some_and(|f| f.ends_with(".kscript")) {
                &[][..]
            } else {
                &["web.kscript"][..]
            })
            .args(flags)
            .arg("--json")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(3), "{flags:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            result["diagnostics"][0]["code"], code,
            "{flags:?}: {result}"
        );
    };
    denied(&["--locked"], "KS_GRANT");
    denied(&["--read", "data", "--locked"], "KS_THROW");
    // `--locked` counts before another option too.
    denied(&["--locked", "--read", "data"], "KS_THROW");
    denied(&["--port", "0", "--locked", "--workers", "2"], "KS_GRANT");
    for flags in [
        &["--port", "65536"][..],
        &["--port", "0", "--listen", "127.0.0.1:0"],
        &["--listen-public", "127.0.0.1:0", "--port", "1"],
        &["--listen", "192.0.2.7:8000"],
        &["--listen", "0.0.0.0:8000"],
        &["--workers", "0"],
        &["--workers", "33"],
        &["--serve"],
    ] {
        let mut grants = vec!["--read", "data"];
        grants.extend_from_slice(flags);
        denied(&grants, "KS_GRANT");
    }
    denied(&["--env", "dev", "--locked"], "KS_LOCK_MISSING");
    fs::write(root.join("kscript.lock"), "{}").unwrap();
    denied(&["--locked"], "KS_LOCK_DRIFT");
    fs::remove_file(root.join("kscript.lock")).unwrap();
    denied(&["--locked"], "KS_LOCK_MISSING");
    fs::write(
        root.join("main.kscript"),
        r#"import "kscript/io" as io
if not io.writeText("unrelated", "x") => throw Write "Failed to write file""#,
    )
    .unwrap();
    denied(&["main.kscript", "--write", "data"], "KS_SERVE");
    assert!(!root.join("data/unrelated").exists());
    fs::remove_dir_all(root).unwrap();
}
