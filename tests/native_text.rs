use serde_json::Value;
use std::{fs, process::Command};

// Cross-check both paths with values that change each iteration as well
// as inputs with a short period. Failure paths must keep their error code.
#[test]
fn reductions_and_checked_remainder_match_vm() {
    let temp = std::env::temp_dir().join(format!("ks-native-text-{}", std::process::id()));
    fs::create_dir(&temp).unwrap();
    let source = temp.join("case.kscript");
    let cli = env!("CARGO_BIN_EXE_kscript");
    for (i, (script, expected)) in [
        (
            r#"let parts = ["a|é", "b|猫猫", "c|🎸!"]
var total = 0
for i in 0..301 {
    let text = parts[i % 3]->after("|")
    assert(text->containsOnly("é猫🎸!"))
    total += text.length
}
echo total
var state = 73
for i in 0..100000 {
    state = (state * 48271) % 2147483647
    total += state
}
echo total"#,
            "501\n107359481574426",
        ),
        (
            "var n = 9223372036854775806\nfor i in 0..200 { n += i % 3 }\necho n",
            "KS_OVERFLOW",
        ),
        (
            "var n = 3\nfor i in 2..-2 { n = n % i }\necho n",
            "KS_DIV_ZERO",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        fs::write(&source, script).unwrap();
        let vm = Command::new(cli).arg("run").arg(&source).output().unwrap();
        let result: Value = serde_json::from_slice(&vm.stdout).unwrap();
        let exe = temp.join(format!("trial{i}{}", std::env::consts::EXE_SUFFIX));
        let build = Command::new(cli)
            .arg("build")
            .arg(&source)
            .arg("--out")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(build.status.success(), "{build:?}");
        let native = Command::new(exe).output().unwrap();
        assert_eq!(native.status.code(), vm.status.code(), "{result}");
        if vm.status.success() {
            assert_eq!(result["result"]["output"], expected);
            assert_eq!(
                String::from_utf8(native.stdout).unwrap(),
                format!("{expected}\n")
            );
        } else {
            assert_eq!(result["diagnostics"][0]["code"], expected, "{result}");
            assert!(
                String::from_utf8(native.stderr)
                    .unwrap()
                    .starts_with(expected)
            );
        }
    }
    fs::remove_dir_all(temp).unwrap();
}
