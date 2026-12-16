use serde_json::Value;
use std::{fs, process::Command};

// Cross-check both paths with values that change each iteration as well
// as inputs with a short period. Failure paths must keep their error code.
#[test]
fn reductions_and_checked_remainder_match_vm() {
    let temp = std::env::temp_dir().join(format!("ks-native-text-{}", std::process::id()));
    fs::create_dir(&temp).unwrap();
    let source = temp.join("case.test.kscript");
    let cli = env!("CARGO_BIN_EXE_kscript");
    let nested = r#"type User with [handle] {
  min: 2
  not: [@blocked]
}
type Id with [int] { min: 1 }
let users = ["@Leo","@AnNa"]
let labels = ["猫","é🎸"]
var total = 0
for i in 0..12 {
    let id: Id = i + 1
    let key = i % 2
    let user: User = users[key]
    for j in 2..5 {
        var label = user.name
        let length = label.length
        let col = j % 2
        label = labels[col]
        total += length + label.length + j + id
    }
}
echo total"#;
    let denied = nested.replace("@AnNa", "@blocked");
    for (i, (script, expected)) in [
        (nested, "516"),
        (denied.as_str(), "KS_REFINEMENT"),
        (
            r#"let rows = ["a|é!", "b|猫猫!", "c|🎸ab!", "d|Z", "e|!", "absent"]
let expected = ["é", "猫猫", "🎸ab", "Z", "", "absent"]
var state = 73
var total = 0
for i in 0..1000 {
    state = (state * 48271) % 2147483647
    let index = state % 6
    let field = rows[index]->after("|")->before("!")
    assert(field == expected[index])
    total += field.length
}
echo total
echo state"#,
            "2159\n1265624296",
        ),
        (
            r#"let rows = ["x|a", "b"]
var total = 0
for i in 0..4 {
    total += 1
    let field = rows[i]->after("|")
    total += field.length
}"#,
            "KS_INDEX",
        ),
        (
            r#"let rows = ["x|a", "b"]
var total = 0
for i in 0..4 {
    total += 1
    let field = rows[i]->after("|")
    assert(field == "a")
}"#,
            "KS_ASSERT",
        ),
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
            "let rows = [\"é\"]\nvar n = 9223372036854775806\nfor i in 0..200 { let t = rows[0]\nn += t.length }\necho n",
            "KS_OVERFLOW",
        ),
        (
            "let rows = [\"a\"]\nvar n = 3\nfor i in 2..-2 by -1 { let t = rows[0]\nn = n % i }\necho n",
            "KS_DIV_ZERO",
        ),
        (
            "var n = 9223372036854775806\nfor i in 0..200 { n += i % 3 }\necho n",
            "KS_OVERFLOW",
        ),
        (
            "var n = 3\nfor i in 2..-2 by -1 { n = n % i }\necho n",
            "KS_DIV_ZERO",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        fs::write(&source, script).unwrap();
        if i == 0 {
            let emitted = Command::new(cli).arg("emit-rust").arg(&source).output().unwrap();
            let code: Value = serde_json::from_slice(&emitted.stdout).unwrap();
            let body = code["result"]["source"].as_str().unwrap();
            // The 49-op outer iteration includes one 27-op inner iteration.
            // Add two more, a final header and three fused fields per pass.
            assert!(body.contains("s.remaining/113"));
            assert!(body.contains(".len() as i64"));
            assert!(body.contains(".chars().count() as i64"));
        }
        if i == 2 {
            let emitted = Command::new(cli).arg("emit-rust").arg(&source).output().unwrap();
            let code: Value = serde_json::from_slice(&emitted.stdout).unwrap();
            let body = code["result"]["source"].as_str().unwrap();
            assert!(body.contains("cache0.get(idx)"));
            assert!(body.contains("values::Text::segment("));
        }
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
