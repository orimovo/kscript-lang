//! A minus beside a number, and the condition of `throw if`.
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("ks-rulings-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn run(&self, source: &str, command: &str) -> (bool, String) {
        fs::write(self.0.join("main.kscript"), source).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .args([command, "main.kscript"])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        (out.status.success(), said.into_owned())
    }

    /// What the script printed.
    fn printed(&self, source: &str) -> String {
        let (ran, said) = self.run(source, "run");
        assert!(ran, "{source} {said}");
        let report: Value = serde_json::from_str(said.trim()).unwrap();
        report["result"]["output"].as_str().expect(&said).to_owned()
    }

    fn warned(&self, source: &str) -> usize {
        let (_, said) = self.run(source, "check");
        let report: Value = serde_json::from_str(said.trim()).unwrap();
        let found = report["result"]["diagnostics"].as_array().expect(&said);
        found.iter().filter(|d| d["code"] == "KS_MINUS").count()
    }
}

#[test]
fn a_minus_apart_from_its_number_is_the_operator() {
    let folder = Folder::new("minus");
    for (source, printed, warnings) in [
        ("echo -5->abs()\n", "5\n", 1),
        ("echo (-5)->abs()\n", "5\n", 0),
        ("echo -(5->abs())\n", "-5\n", 0),
        ("echo - 5->abs()\n", "-5\n", 0),
        ("let x = 5\necho -x->abs()\n", "-5\n", 0),
        ("echo -2 ** 2\n", "-4\n", 1),
        ("echo - 2 ** 2\n", "-4\n", 0),
        ("echo (-2) ** 2\n", "4\n", 0),
        // A minus with a value on its left is the operator, as before.
        ("let a = 9\necho a - 5->abs()\n", "4\n", 0),
        ("echo 3 - -5\n", "8\n", 0),
        ("let a = 9\necho a -5\n", "4\n", 0),
        ("echo [-5, 1]\necho - 5\n", "[-5, 1]\n-5\n", 0),
        ("echo 2.5 + -1.5->abs()\n", "4.0\n", 1),
    ] {
        assert_eq!(folder.printed(source), printed.trim_end(), "{source}");
        // `check` gives no warnings in a build without the editor.
        let expected = if cfg!(feature = "lsp") { warnings } else { 0 };
        assert_eq!(folder.warned(source), expected, "{source}");
    }
}

#[test]
fn a_brace_after_the_condition_of_throw_if_opens_the_fields() {
    let folder = Folder::new("throw");
    let fields = "{ type: \"Bad\", message: \"no\" }";
    for condition in [
        "bad",
        "(bad)",
        "check()",
        "(check())",
        "row.bad",
        "(row.bad)",
        "n > 0",
        "not off",
        "(not off)",
        "row.bad and check({ bad: true }.bad)",
    ] {
        let source = format!(
            "let bad = true\nlet off = false\nlet n = 1\nlet row = {{bad: true}}\nfn check(value: bool = true): bool => value\ntry {{\n    throw if {condition} {fields}\n    echo \"ran on\"\n}} catch Bad {{\n    echo \"thrown\"\n}}\n"
        );
        assert_eq!(folder.printed(&source), "thrown", "{condition}");
    }
    let (ran, said) = folder.run("let bad = true\nthrow if bad\n", "check");
    assert!(!ran && said.contains("Expected error fields"), "{said}");
}
