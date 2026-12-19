// `import "x" { a, b }`: only the listed exports enter scope.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const LIB: &str = r#"
export fn double(n: int) -> int {
    return n * 2
}
export fn quad(n: int) -> int => double(double(n))
fn hidden() -> int => 1
export type Name with [string] { min: 1 }
export enum Colour { red, green }
export interface Box {
    size: int = 3
    fn grown(): int => double(this.size)
}
export const LIMIT: int = 7
"#;

struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(args: &[&str], status: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(status), "{args:?} {out:?}");
    let mut doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    if status == 0 {
        doc["result"].take()
    } else {
        doc["diagnostics"][0].take()
    }
}

impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-named-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.kscript"), source).unwrap();
        let script = Self(dir);
        script.write("lib.kscript", LIB);
        script
    }
    fn write(&self, name: &str, source: &str) {
        fs::write(self.0.join(name), source).unwrap();
    }
    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let path = self.0.join("main.kscript");
        cli(&[&[action, path.to_str().unwrap()], args].concat(), status)
    }
    fn parity(&self, expected: &str) {
        assert_eq!(self.invoke("run", &[], 0)["output"], expected);
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap(), "--native"], 0);
        let native = Command::new(binary).output().unwrap();
        assert!(native.status.success(), "{native:?}");
        assert_eq!(String::from_utf8_lossy(&native.stdout).trim_end(), expected);
    }
}

fn fails(source: &str, code: &str, at: &str) {
    let error = Script::new(source).invoke("check", &[], 3);
    assert_eq!(error["code"], code, "{error}");
    let start = source.rfind(at).unwrap();
    assert_eq!(error["start"], start, "{error}");
    assert_eq!(error["end"], start + at.len(), "{error}");
}

#[test]
fn every_kind_of_export_can_be_named() {
    Script::new(
        r#"
import "./lib.kscript" { quad, Name, Colour, Box, LIMIT }
let name: Name = "a"
let colour = Colour.green
let box = Box()
echo "{quad(LIMIT)} {name} {colour} {box->grown()}"
"#,
    )
    .parity("28 a green 6");
}

#[test]
fn one_statement_can_alias_and_list() {
    Script::new(
        r#"
import "./lib.kscript" as lib { double }
echo "{double(lib.LIMIT)}"
"#,
    )
    .parity("14");
}

#[test]
fn a_module_can_use_named_imports_itself() {
    let script = Script::new(
        r#"
import "./mid.kscript" { twice }
echo "{twice(2)}"
"#,
    );
    script.write(
        "mid.kscript",
        "import \"./lib.kscript\" { double }\nexport fn twice(n: int) -> int => double(n)\n",
    );
    script.parity("4");
}

#[test]
fn unknown_and_private_names_fail_at_their_span() {
    fails(
        "import \"./lib.kscript\" { double, missing }\n",
        "KS_IMPORT",
        "missing",
    );
    fails(
        "import \"./lib.kscript\" { hidden }\n",
        "KS_PRIVATE",
        "hidden",
    );
}

#[test]
fn only_listed_names_enter_scope() {
    for source in [
        "import \"./lib.kscript\" { double }\necho quad(1)\n",
        "import \"./lib.kscript\" { double }\necho lib.double(1)\n",
    ] {
        Script::new(source).invoke("check", &[], 3);
    }
}

#[test]
fn a_clash_with_a_local_or_another_import_fails() {
    // A local declaration is reported at its statement or parameter.
    for local in [
        "fn double(n: int) -> int => n",
        "let double = 1",
        "const double = 1",
        "fn f(double: int) -> int => 1",
        "for double in [1] {}",
        "let g = fn(double) => 1",
        "if true { let double = 1 }",
    ] {
        let source = format!("import \"./lib.kscript\" {{ double }}\n{local}\n");
        let error = Script::new(&source).invoke("check", &[], 3);
        assert!(
            matches!(error["code"].as_str(), Some("KS_DUPLICATE")),
            "{local}: {error}"
        );
    }
    fails(
        "import \"./lib.kscript\" { double, double }\n",
        "KS_DUPLICATE_IMPORT",
        "double",
    );
    fails(
        "import \"./lib.kscript\" as double { double }\n",
        "KS_DUPLICATE_IMPORT",
        "double",
    );
    // One statement per module: list the names beside its alias instead.
    Script::new("import \"./lib.kscript\" as lib\nimport \"./lib.kscript\" { double }\n").invoke(
        "check",
        &[],
        3,
    );
}

#[test]
fn unlisted_types_and_methods_stay_out_of_scope() {
    for source in [
        "import \"./lib.kscript\" { double }\nlet n: Name = \"a\"\n",
        "import \"./lib.kscript\" { double }\nlet c = Colour.red\n",
    ] {
        Script::new(source).invoke("check", &[], 3);
    }
    let script = Script::new("import \"./ext.kscript\" { one }\necho 2->twice()\n");
    script.write(
        "ext.kscript",
        "export fn one() -> int => 1\nexport fn twice(self: int) -> int => self * 2\n",
    );
    assert_eq!(script.invoke("check", &[], 3)["code"], "KS_METHOD");
    script.write(
        "main.kscript",
        "import \"./ext.kscript\" { twice }\necho 2->twice()\n",
    );
    script.parity("4");
}

#[test]
fn editing_the_list_keeps_the_lock() {
    let script = Script::new("import \"./lib.kscript\" { double }\necho double(1)\n");
    script.invoke("lock", &[], 0);
    let lock = fs::read(script.0.join("kscript.lock")).unwrap();
    script.write(
        "main.kscript",
        "import \"./lib.kscript\" { double, quad }\necho quad(double(1))\n",
    );
    script.invoke("lock", &[], 0);
    assert_eq!(fs::read(script.0.join("kscript.lock")).unwrap(), lock);
}

#[test]
fn a_list_may_span_lines_and_format_keeps_it() {
    Script::new("import \"./lib.kscript\" {\n    double,\n    quad,\n}\necho quad(double(1))\n")
        .parity("8");
    for bad in [
        "import \"./lib.kscript\" {}\n",
        "import \"./lib.kscript\"\n",
        "import \"./lib.kscript\" { double as d }\n",
    ] {
        let error = Script::new(bad).invoke("check", &[], 3);
        assert_eq!(error["code"], "KS_SYNTAX", "{error}");
    }
}

#[test]
#[cfg(feature = "lsp")]
fn completion_offers_exports_parameters_and_listed_types() {
    for (source, offered, hidden) in [
        ("import \"./lib.kscript\" { |", "quad", "hidden"),
        ("import \"./lib.kscript\" { double, |", "Colour", "double"),
        ("import \"./lib.kscript\" { double }\ndouble(|", "n", "quad"),
        (
            "import \"./lib.kscript\" { Name }\nlet x: |\n",
            "Name",
            "Colour",
        ),
        (
            "import \"./lib.kscript\" { Colour }\nColour.|",
            "green",
            "red_",
        ),
    ] {
        let at = source.find('|').unwrap();
        let script = Script::new(&source.replacen('|', "", 1));
        let found = script.invoke("complete", &[&at.to_string()], 0);
        let items = found["items"].as_array().unwrap();
        let has = |name: &str| items.iter().any(|i| i.as_str().unwrap().starts_with(name));
        assert!(has(offered) && !has(hidden), "{source}: {found}");
    }
}

#[test]
fn a_listed_name_never_stands_for_a_bare_word() {
    let lib = "export const dryRun: bool = false\nexport const red: string = \"green\"\n\
               export const last: bool = false\n\
               export fn apply(n: int, dryRun: bool = false) -> string => \"{n} {dryRun}\"\n";
    for source in [
        "import \"./words.kscript\" as l { dryRun }\necho l.apply(1, dryRun)\n",
        "import \"./words.kscript\" as l { dryRun }\necho l.apply(1, not dryRun)\n",
        "import \"./words.kscript\" { red }\nenum C { red, green }\nfn f(c: C) -> C => c\necho f(red)\n",
        "import \"./words.kscript\" { red }\nenum C { red, green }\nlet c = C.green\necho c == red\n",
        "import \"./words.kscript\" { last }\necho \"aba\"->indexOf(\"a\", last)\n",
    ] {
        let script = Script::new(source);
        script.write("words.kscript", lib);
        assert_eq!(
            script.invoke("check", &[], 3)["code"],
            "KS_ARGUMENT",
            "{source}"
        );
    }
    let script = Script::new(
        "import \"./words.kscript\" { dryRun, apply }\necho apply(1, dryRun: dryRun)\n",
    );
    script.write("words.kscript", lib);
    script.parity("1 false");
}

#[test]
fn a_listed_name_works_as_an_assignment_key() {
    Script::new(
        "import \"./lib.kscript\" { LIMIT }\nvar xs = {}\nxs[\"{LIMIT}\"] = LIMIT\n\
         var ys = [0, 0, 0, 0, 0, 0, 0, 0]\nys[LIMIT] += 2\necho \"{xs} {ys[LIMIT]}\"\n",
    )
    .parity("{7: 7} 2");
}

#[test]
fn a_listed_sealed_type_is_still_created_only_by_its_module() {
    let lib = "export sealed type Html with [string] {}\n\
               export fn rule() -> Html => \"<hr>\"\n";
    for source in [
        "import \"./sealed.kscript\" { Html }\nlet page: Html = \"<script>\"\necho page\n",
        "import \"./sealed.kscript\" { Html }\nfn f(page: Html) -> Html => page\necho f(\"<script>\")\n",
    ] {
        let script = Script::new(source);
        script.write("sealed.kscript", lib);
        assert_eq!(
            script.invoke("check", &[], 3)["code"],
            "KS_SEALED",
            "{source}"
        );
    }
    let script = Script::new(
        "import \"./sealed.kscript\" { Html, rule }\nlet page: Html = rule()\necho page\n",
    );
    script.write("sealed.kscript", lib);
    script.parity("<hr>");
}
