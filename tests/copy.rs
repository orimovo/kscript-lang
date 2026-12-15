use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const CLI: &str = env!("CARGO_BIN_EXE_kscript");

fn grant(program: &mut Command, src: &Path, dst: &Path) {
    program.arg("--read").arg(src).arg("--write").arg(dst);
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
            let run = |to: &Path, expected: Option<&str>| {
                let mut cmd = program();
                grant(&mut cmd, &src, to);
                let out = cmd.output().unwrap();
                if let Some(code) = expected {
                    assert_eq!(out.status.code(), Some(3));
                    let msg = if vm { out.stdout } else { out.stderr };
                    assert!(String::from_utf8_lossy(&msg).contains(code));
                } else {
                    assert!(out.status.success(), "{out:?}");
                    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
                    let count = if vm {
                        &value["result"]["files"]
                    } else {
                        &value
                    };
                    assert_eq!(count, if recursive { 2 } else { 1 });
                }
            };
            let dst = root.join(format!("out-{vm}-{recursive}"));
            let denied = program().arg("--write").arg(&dst).output().unwrap();
            assert_eq!(denied.status.code(), Some(3));
            assert!(!dst.exists());
            run(&src.join("inside"), Some("KS_DESTINATION"));
            run(&dst, None);
            assert_eq!(fs::read(dst.join("name")).unwrap(), b"Joan");
            assert_eq!(dst.join("nested").exists(), recursive);
            if recursive {
                assert_eq!(fs::read(dst.join("nested/data")).unwrap(), [0, 255]);
            }
            run(&dst, Some("KS_DESTINATION"));
            assert_eq!(fs::read(dst.join("name")).unwrap(), b"Joan");
            #[cfg(unix)]
            {
                let link = src.join("external");
                std::os::unix::fs::symlink(&script, &link).unwrap();
                let failed = root.join("failed");
                run(&failed, Some("KS_COPY"));
                assert!(!failed.exists());
                fs::remove_file(link).unwrap();
            }
        }
    }
    fs::remove_dir_all(root).unwrap();
}
