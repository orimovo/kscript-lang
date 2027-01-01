//! A fenced block is without the indentation of its closing fence, as in C#.
use serde_json::Value;
use std::{env, fs, path::PathBuf, process::Command};

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn new(name: &str, source: &str) -> Self {
        let root = env::temp_dir().join(format!("ks-indent-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("main.kscript"), source).unwrap();
        Self(root)
    }

    fn run(&self, args: &[&str]) -> (bool, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        (out.status.success(), said.into_owned())
    }

    fn printed(&self) -> String {
        let (ran, said) = self.run(&["main.kscript"]);
        assert!(ran, "{said}");
        said
    }

    fn refused(&self) -> Value {
        let (ran, said) = self.run(&["check", "main.kscript", "--json"]);
        assert!(!ran, "{said}");
        let report: Value = serde_json::from_str(said.trim()).unwrap();
        report["diagnostics"][0].clone()
    }
}

/// Each block is printed between `|`, as `escape` would show it.
const VALUES: &str = "fn show(text: string) {\n    echo \"|\" + text->replace(\"\\n\", \"/\")->replace(\"\\t\", \"T\")->replace(\"\\r\", \"R\") + \"|\"\n}\nfn run() {\n    show(```text\n    a\n      b\n\n    c\n    ```)\n    show(```\n\t\tone\n\t\t\ttwo\n\t\t```)\n    show(```text\n      first\n  \n    \n          \n      last\n      ```)\n    show(````text\n      ```kscript\n      x\n      ```\n      ````)\n    show(```text\n    ```)\n    show(```text\n  kept\n```)\n    show(```text\n    {not} \\n filled\n    ```)\n}\nrun()\n";

const PRINTED: &str = "|a/  b//c|\n|one/Ttwo|\n|first///    /last|\n|```kscript/x/```|\n||\n|  kept|\n|{not} \\n filled|\n";

#[test]
fn a_value_is_without_the_indentation_of_its_closing_fence() {
    for (name, source) in [
        ("lf", VALUES.to_owned()),
        ("crlf", VALUES.replace('\n', "\r\n")),
    ] {
        let folder = Folder::new(name, &source);
        assert_eq!(folder.printed().replace('\r', ""), PRINTED, "{name}");
        // The formatter moves no fence, so every value stays.
        let (formatted, said) = folder.run(&["fmt", "main.kscript"]);
        assert!(formatted, "{said}");
        assert_eq!(
            folder.printed().replace('\r', ""),
            PRINTED,
            "{name} formatted"
        );
    }
}

#[test]
fn a_line_indented_less_than_the_closing_fence_is_refused_where_it_stands() {
    let folder = Folder::new("less", "let t = ```text\n    a\n  b\n    ```\necho t\n");
    let refused = folder.refused();
    assert_eq!(refused["code"], "KS_SYNTAX", "{refused}");
    assert_eq!(refused["span"]["line"], 3, "{refused}");
    assert!(
        refused["help"].as_str().unwrap().contains("closing fence"),
        "{refused}"
    );
    // Tabs and spaces do not stand for each other.
    let folder = Folder::new("mixed", "let t = ```text\n    a\n\t```\necho t\n");
    assert_eq!(folder.refused()["span"]["line"], 2);
}

#[test]
fn a_position_inside_an_indented_block_is_that_of_the_file() {
    let source = "struct Repo {\n    stars: int\n}\nfn run() {\n    let repo = ```json Repo\n      {\"stars\":\n         oops}\n      ```\n    echo repo.stars\n}\nrun()\n";
    for (name, source) in [
        ("position", source.to_owned()),
        ("position-crlf", source.replace('\n', "\r\n")),
    ] {
        let folder = Folder::new(name, &source);
        let refused = folder.refused();
        assert_eq!(refused["code"], "KS_BAD_JSON", "{refused}");
        assert_eq!(refused["span"]["line"], 7, "{refused}");
        assert_eq!(refused["span"]["column"], 10, "{refused}");
    }
}

#[test]
fn a_built_program_has_the_same_value() {
    let folder = Folder::new("built", VALUES);
    let out = format!("app{}", env::consts::EXE_SUFFIX);
    assert!(folder.run(&["lock", "main.kscript"]).0);
    let (built, said) = folder.run(&["build", "main.kscript", "--out", &out, "--locked"]);
    assert!(built, "{said}");
    let run = Command::new(folder.0.join(&out)).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout), PRINTED);
}
