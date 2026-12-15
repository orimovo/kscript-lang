use serde_json::Value;
use std::{fs, process::Command};

const PICK: &str = r#"
fn pick(add|remove: string): string => add ?? remove
fn missing() => false
fn boolean(value: bool): bool => value
"#;

#[test]
fn dynamic_absence_precedes_choice_coercion_on_both_backends() {
    let root = std::env::temp_dir().join(format!(
        "ks-choice-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let script = root.join("choice.kscript");
    for (index, (body, expected, code)) in [
        (
            r#"
echo pick(add: missing(), remove: "yes")
echo pick(add: boolean(false), remove: "yes")
echo pick(add: false, remove: "yes")
echo boolean(false)"#,
            "yes\nyes\nyes\nfalse",
            0,
        ),
        ("echo pick(add: missing())", "KS_MISSING", 3),
        ("echo pick(add: boolean(true))", "KS_TYPE", 3),
        (
            r#"fn real() => "x"
echo pick(add: real(), remove: "y")"#,
            "KS_GROUP_CONFLICT",
            3,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        fs::write(&script, format!("{PICK}\n{body}")).unwrap();
        let cli = env!("CARGO_BIN_EXE_kscript");
        let vm = Command::new(cli).arg("run").arg(&script).output().unwrap();
        let data: Value = serde_json::from_slice(&vm.stdout).unwrap();
        assert_eq!(vm.status.code(), Some(code), "{data}");
        let field = if code == 0 {
            &data["result"]["output"]
        } else {
            &data["diagnostics"][0]["code"]
        };
        assert_eq!(field, expected, "{data}");
        let exe = root.join(format!("app{index}{}", std::env::consts::EXE_SUFFIX));
        let build = Command::new(cli)
            .arg("build")
            .arg(&script)
            .arg("--out")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(build.status.success(), "{build:?}");
        let native = Command::new(exe).output().unwrap();
        assert_eq!(native.status.code(), Some(code));
        if code == 0 {
            assert_eq!(native.stdout, format!("{expected}\n").as_bytes());
        } else {
            assert!(
                String::from_utf8(native.stderr)
                    .unwrap()
                    .starts_with(expected)
            );
        }
    }
    fs::remove_dir_all(root).unwrap();
}
