use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const CLI: &str = env!("CARGO_BIN_EXE_kscript");

fn grant<'a>(program: &'a mut Command, src: &Path, dst: &Path) -> &'a mut Command {
    program.arg("--read").arg(src).arg("--write").arg(dst)
}

fn audited(cmd: &mut Command, vm: bool, recursive: bool, expected: Result<u32, (&str, &str)>) {
    let output = cmd.output().unwrap();
    let stderr = std::str::from_utf8(&output.stderr).unwrap();
    let mut lines = stderr.lines();
    let audit: Value = serde_json::from_str(lines.next().expect("audit event")).unwrap();
    let mut event = json!({"operation":"folder.copy","recursive":recursive});
    match expected {
        Ok(files) => {
            assert!(output.status.success(), "{output:?}");
            let value: Value = serde_json::from_slice(&output.stdout).unwrap();
            let count = if vm {
                &value["result"]["files"]
            } else {
                &value
            };
            assert_eq!(count, files);
            event["outcome"] = json!("success");
            event["files"] = json!(files);
        }
        Err((outcome, code)) => {
            assert_eq!(output.status.code(), Some(3));
            if vm {
                let value: Value = serde_json::from_slice(&output.stdout).unwrap();
                assert_eq!(value["diagnostics"][0]["code"], code);
            } else {
                assert!(output.stdout.is_empty());
                assert_eq!(lines.next(), Some(code));
            }
            event["outcome"] = json!(outcome);
            event["code"] = json!(code);
        }
    }
    assert_eq!(audit, json!({"audit": event}));
    assert_eq!(lines.next(), None);
}

fn native(root: &Path, source: &Path) -> PathBuf {
    let emit = Command::new(CLI)
        .arg("emit-rust")
        .arg(source)
        .output()
        .unwrap();
    assert!(emit.status.success());
    let json: Value = serde_json::from_slice(&emit.stdout).unwrap();
    let code = root.join("copy.rs");
    fs::write(&code, json["result"]["source"].as_str().unwrap()).unwrap();
    let app = root.join(format!("copy{}", std::env::consts::EXE_SUFFIX));
    assert!(
        Command::new("rustc")
            .args(["--edition=2024", "-O", "-Dwarnings"])
            .arg(&code)
            .arg("-o")
            .arg(&app)
            .status()
            .unwrap()
            .success()
    );
    app
}

#[test]
fn bytecode_and_native_copy_agree() {
    let root = std::env::temp_dir().join(format!(
        "kscript-copy-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let src = root.join("input");
    fs::create_dir_all(src.join("nested")).unwrap();
    fs::write(src.join("name"), "Joan").unwrap();
    fs::write(src.join("nested/data"), [0, 255]).unwrap();
    let script = root.join("example.kscript");
    for recursive in [false, true] {
        let source = if recursive {
            include_str!("../examples/copy.kscript")
        } else {
            "folder->copy(to: destination, not recursive)"
        };
        fs::write(&script, source).unwrap();
        let binary = native(&root, &script);
        for vm in [true, false] {
            let program = || {
                if vm {
                    let mut cmd = Command::new(CLI);
                    cmd.arg("run").arg(&script);
                    cmd
                } else {
                    Command::new(&binary)
                }
            };
            let dst = root.join(format!("out-{vm}-{recursive}"));
            let denied = program().arg("--write").arg(&dst).output().unwrap();
            assert_eq!(denied.status.code(), Some(3));
            assert_eq!(
                denied.stderr,
                if vm { &b""[..] } else { &b"KS_GRANT\n"[..] }
            );
            let check =
                |cmd: &mut Command, expected| audited(cmd.arg("--audit"), vm, recursive, expected);
            check(
                program().arg("--write").arg(&dst),
                Err(("denied", "KS_GRANT")),
            );
            check(
                program().arg("--read").arg(&src),
                Err(("denied", "KS_GRANT")),
            );
            check(
                program()
                    .current_dir(&root)
                    .arg("--read")
                    .arg(&src)
                    .arg("--write"),
                Err(("denied", "KS_GRANT")),
            );
            assert!(!root.join("--audit").exists());
            check(
                grant(&mut program(), &src, &dst).arg("--audit"),
                Err(("denied", "KS_GRANT")),
            );
            check(
                grant(&mut program(), &root.join("missing"), &dst),
                Err(("denied", "KS_SOURCE")),
            );
            check(
                grant(&mut program(), &src, &dst).args(["--timeout-ms", "invalid"]),
                Err(("failed", "KS_TIMEOUT")),
            );
            audited(
                grant(&mut program(), &src, &dst).args(["--audit", "--timeout-ms", "0"]),
                vm,
                recursive,
                Err(("cancelled", "KS_CANCELLED")),
            );
            assert!(!dst.exists());
            let inside = src.join("inside");
            check(
                grant(&mut program(), &src, &inside),
                Err(("denied", "KS_DESTINATION")),
            );
            assert!(!inside.exists());
            check(
                grant(&mut program(), &src, &dst).args(["--timeout-ms", "60000"]),
                Ok(if recursive { 2 } else { 1 }),
            );
            assert_eq!(fs::read(dst.join("name")).unwrap(), b"Joan");
            assert_eq!(dst.join("nested").exists(), recursive);
            if recursive {
                assert_eq!(fs::read(dst.join("nested/data")).unwrap(), [0, 255]);
            }
            check(
                grant(&mut program(), &src, &dst),
                Err(("denied", "KS_DESTINATION")),
            );
            assert_eq!(fs::read(dst.join("name")).unwrap(), b"Joan");
            let plain = root.join(format!("plain-{vm}-{recursive}"));
            let output = grant(&mut program(), &src, &plain).output().unwrap();
            assert!(output.status.success(), "{output:?}");
            assert!(output.stderr.is_empty());
            assert_eq!(fs::read(plain.join("name")).unwrap(), b"Joan");
            #[cfg(unix)]
            {
                let link = src.join("external");
                std::os::unix::fs::symlink(&script, &link).unwrap();
                let failed = root.join("failed");
                check(
                    grant(&mut program(), &src, &failed),
                    Err(("failed", "KS_COPY")),
                );
                assert!(!failed.exists());
                fs::remove_file(link).unwrap();
                // A trailing separator or dot must not hide a linked source.
                let alias = root.join("alias");
                std::os::unix::fs::symlink(&src, &alias).unwrap();
                for name in ["alias", "alias/", "alias/."] {
                    let refused = root.join("refused");
                    check(
                        grant(&mut program(), &root.join(name), &refused),
                        Err(("denied", "KS_SOURCE")),
                    );
                    assert!(!refused.exists(), "{name}");
                }
                fs::remove_file(alias).unwrap();
            }
        }
    }
    fs::remove_dir_all(root).unwrap();
}
