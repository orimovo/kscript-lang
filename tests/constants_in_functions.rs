//! A top-level constant that a function reads.
use crate::support::program::Program;

#[test]
fn a_function_sees_a_constant_of_any_literal() {
    Program::new(
        r#"const wait = 70ms
const price = GBP12.50
const owner = @ann
const banner = ```
    two
    lines
```
const day: date = "2027-01-01"
export const limit = 5s
fn show() {
    echo wait + wait
    echo price
    echo owner.name
    echo banner
    echo day
    echo limit
}
show()
echo wait
"#,
    )
    .prints("0.14s\nGBP12.50\nann\n    two\n    lines\n2027-01-01\n5s\n0.07s");
    let program = Program::new("import \"./lib.kscript\" as lib\necho lib.pause + lib.pause");
    std::fs::write(
        program.0.join("lib.kscript"),
        "export const pause = 2s\nexport fn own(): duration => pause\n",
    )
    .unwrap();
    program.prints("4s");
}

#[test]
fn a_top_level_name_that_a_function_cannot_see_says_why() {
    const WHY: &str = "is a value of the script body, which a function cannot see";
    for (source, part) in [
        ("let size = 2\nfn f() { echo size }\nf()", None),
        ("var size = 2\nfn f() { echo size }\nf()", None),
        ("const size = [1]\nfn f() { echo size }\nf()", Some("[1]")),
        (
            "const n = 1\nconst size = \"n {n}\"\nfn f() { echo size }\nf()",
            Some("\"n {n}\""),
        ),
    ] {
        let failed = Program::new(source).invoke("check", &[], 1);
        assert_eq!(failed["code"], "KS_NAME", "{source}");
        let message = failed["message"].as_str().unwrap();
        assert!(
            message.starts_with("size ") && message.contains(WHY),
            "{message}"
        );
        let at = |of: &serde_json::Value| {
            let at = |key: &str| of[key].as_u64().unwrap() as usize;
            source[at("start")..at("end")].to_owned()
        };
        assert!(at(&failed).contains("size"), "{failed}");
        let declared = at(&failed["related"]);
        match part {
            Some(part) => assert_eq!(declared, part, "{source}"),
            None => assert!(declared.contains("size"), "{declared}"),
        }
    }
}
