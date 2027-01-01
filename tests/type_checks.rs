// `check:` on a type: a function that typed input runs. It must never use a
// right, call the host or run without bound, so the denied cases come first.
use serde_json::Value;
#[cfg(feature = "host")]
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ks-type-checks-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        for (file, text) in files {
            project.write(file, text);
        }
        project
    }

    fn script(source: &str) -> Self {
        Self::new(&[("main.kscript", source)])
    }

    fn write(&self, file: &str, contents: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn run(&self, program: &str, args: &[&str]) -> Output {
        Command::new(program)
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap()
    }

    fn cli(&self, args: &[&str]) -> Output {
        self.run(env!("CARGO_BIN_EXE_kscript"), args)
    }

    /// The code of the first diagnostic of a command that must fail.
    fn refused(&self, args: &[&str]) -> Value {
        let output = self.cli(args);
        assert_eq!(
            output.status.code(),
            if args[0] == "check" { Some(1) } else { Some(3) },
            "{output:?}"
        );
        let mut result: Value = serde_json::from_slice(&output.stdout).unwrap();
        result["diagnostics"][0].take()
    }

    fn printed(&self, args: &[&str]) -> String {
        let output = self.cli(args);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        result["result"]["output"]
            .as_str()
            .unwrap()
            .trim_end()
            .into()
    }

    /// What the VM and every built program of this CLI print.
    fn everywhere(&self, lines: &[&str]) {
        let expected = lines.join("\n");
        assert_eq!(self.printed(&["run", "main.kscript"]), expected);
        for app in self.built() {
            let output = self.run(&app, &[]);
            assert_eq!(output.status.code(), Some(0), "{app}: {output:?}");
            let text = String::from_utf8_lossy(&output.stdout);
            assert_eq!(text.trim_end(), expected, "{app}");
        }
    }

    fn built(&self) -> Vec<String> {
        let mut modes = vec!["--native"];
        if cfg!(feature = "fast-build") {
            modes.push("--fast");
        }
        modes
            .into_iter()
            .map(|mode| {
                let app = self
                    .0
                    .join(format!("app{mode}{}", std::env::consts::EXE_SUFFIX));
                let app = app.to_str().unwrap().to_owned();
                let built = self.cli(&["build", "main.kscript", "--out", &app, mode]);
                assert!(built.status.success(), "{mode}: {built:?}");
                app
            })
            .collect()
    }
}

/// The source must not build, and for the check.
fn denied(source: &str) {
    let project = Project::script(source);
    let found = project.refused(&["check", "main.kscript"]);
    assert_eq!(found["code"], "KS_CHECK", "{source}\n{found}");
}

#[test]
fn a_check_that_writes_output_does_not_build() {
    denied(
        "fn noisy(value: string): bool {\n    echo value\n    return true\n}\n\
         type Code with [string] { check: noisy }\n",
    );
}

#[test]
fn a_check_cannot_reach_its_own_type() {
    for source in [
        // By its parameter.
        "fn same(value: Code): bool => true\ntype Code with [string] { check: same }\n",
        // By a binding inside it.
        "fn again(value: string): bool {\n    let code: Code = value\n    return code == \"\"\n}\n\
         type Code with [string] { check: again }\n",
        // Through another type that holds it.
        "struct Box { code: Code }\n\
         fn boxed(value: string): bool {\n    let box = Box(code: value)\n    return box.code == \"\"\n}\n\
         type Code with [string] { check: boxed }\n",
        // Two types that check each other.
        "fn one(value: string): bool {\n    let other: Two = value\n    return other == \"\"\n}\n\
         fn two(value: string): bool {\n    let other: One = value\n    return other == \"\"\n}\n\
         type One with [string] { check: one }\ntype Two with [string] { check: two }\n",
    ] {
        denied(source);
    }
}

#[test]
fn a_check_takes_the_base_type_and_gives_a_bool() {
    for source in [
        "fn size(value: string): int => value.length\ntype Code with [string] { check: size }\n",
        "fn even(value: int): bool => true\ntype Code with [string] { check: even }\n",
    ] {
        let project = Project::script(source);
        let found = project.refused(&["check", "main.kscript"]);
        assert_eq!(found["code"], "KS_TYPE", "{source}\n{found}");
    }
    let project = Project::script(
        "fn two(a: string, b: string): bool => true\ntype Code with [string] { check: two }\n",
    );
    let found = project.refused(&["check", "main.kscript"]);
    assert_eq!(found["code"], "KS_MISSING", "{found}");
    let project = Project::script("type Code with [string] { check: nothing }\n");
    let found = project.refused(&["check", "main.kscript"]);
    assert_eq!(found["code"], "KS_CALL", "{found}");
    for rules in ["check: 1", "check: f(1)", "check: fn(v: string) => true"] {
        let project = Project::script(&format!("type Code with [string] {{ {rules} }}\n"));
        let found = project.refused(&["check", "main.kscript"]);
        assert_eq!(found["code"], "KS_SYNTAX", "{rules}: {found}");
    }
}

#[test]
fn an_exported_constant_cannot_have_a_type_with_a_check() {
    // Making one would run the check while the program is built.
    let project = Project::new(&[
        (
            "codes.kscript",
            "fn ok(value: string): bool => true\nexport type Code with [string] { check: ok }\n\
             export const CODE: Code = \"a\"\n",
        ),
        (
            "main.kscript",
            "import \"./codes.kscript\" as codes\necho codes.CODE\n",
        ),
    ]);
    let found = project.refused(&["check", "main.kscript"]);
    assert_eq!(found["code"], "KS_CHECK", "{found}");
}

// `import {..}` gives a name its alias, and a type has to get it too.
#[test]
fn a_type_can_name_a_listed_import_for_tidy_and_check() {
    let project = Project::new(&[
        (
            "lib.kscript",
            "export fn squish(text: string): string => text->trim()\nexport fn short(text: string): bool => text.length < 4\n",
        ),
        (
            "main.kscript",
            "import \"./lib.kscript\" { squish, short }\ntype Name with [string] { tidy: squish, check: short }\nfn show(name: Name) {\n    echo \"[{name}]\"\n}\nshow(\" ab \")\n",
        ),
    ]);
    project.everywhere(&["[ab]"]);
}

#[test]
fn a_written_value_of_a_script_is_checked_when_it_runs_and_not_before() {
    // A constant, a binding and a default that the check refuses all build.
    for use_it in [
        "const CODE: Code = \"b\"\necho CODE\n",
        "let code: Code = \"b\"\necho code\n",
        "struct Pet {\n    code: Code = \"b\"\n}\nlet pet: Pet = {}\necho pet.code\n",
        "struct Pet {\n    code: Code = \"b\"\n}\necho Pet().code\n",
        "fn show(code: Code = \"b\") {\n    echo code\n}\nshow()\n",
        "struct Pet {\n    code: Code\n}\nlet pet: Pet = {code: \"b\"}\necho pet.code\n",
        "struct Pet {\n    code: Code\n}\necho Pet(code: \"b\").code\n",
        "struct Pet {\n    code: Code\n}\nlet home: list<Pet> = [{code: \"b\"}]\necho home.length\n",
        "let all: list<Code> = [\"b\"]\necho all.length\n",
        "let code: Code? = \"b\"\necho code\n",
        "var code: Code = \"a\"\ncode = \"b\"\necho code\n",
        "var all: list<Code> = [\"a\"]\nall->push(\"b\")\necho all.length\n",
        "fn give(): Code => \"b\"\necho give()\n",
        "fn show(code: Code) {\n    echo code\n}\nshow(\"b\")\n",
    ] {
        let project = Project::script(&format!(
            "fn isA(value: string): bool => value == \"a\"\ntype Code with [string] {{ check: isA }}\n{use_it}"
        ));
        assert_eq!(
            project.cli(&["check", "main.kscript"]).status.code(),
            Some(0),
            "{use_it}"
        );
        let found = project.refused(&["run", "main.kscript"]);
        assert_eq!(found["code"], "KS_REFINEMENT", "{use_it}\n{found}");
    }
}

#[test]
fn a_check_that_does_not_end_stops_the_run_and_cannot_be_caught() {
    let source = "fn spin(value: string): bool {\n    var n = 0\n    for i in 0..100000000 {\n        n = n + 1\n    }\n    return n > 0\n}\n\
         type Code with [string] { check: spin }\n\
         let input = '\"x\"'->parseJson()\n\
         let code: Code? = input catch Type => null\n\
         echo \"reached\"\n";
    let project = Project::script(source);
    // Building and checking run no code of the program.
    assert_eq!(
        project.cli(&["check", "main.kscript"]).status.code(),
        Some(0)
    );
    let found = project.refused(&["run", "main.kscript"]);
    assert_eq!(found["code"], "KS_STEP_LIMIT", "{found}");
    for app in project.built() {
        let output = project.run(&app, &[]);
        assert_eq!(output.status.code(), Some(3), "{app}: {output:?}");
        assert!(output.stdout.is_empty(), "{app}: {output:?}");
        let text = String::from_utf8_lossy(&output.stderr);
        assert!(text.contains("KS_STEP_LIMIT"), "{app}: {text}");
    }
}

#[test]
fn the_steps_of_a_check_count_against_the_run() {
    // Each call is within its own limit, and all of them are not.
    let source = "fn slow(value: string): bool {\n    var n = 0\n    for i in 0..50000 {\n        n = n + 1\n    }\n    return n > 0\n}\n\
         type Code with [string] { check: slow }\n\
         let input = '\"x\"'->parseJson()\n\
         for i in 0..2000 {\n    let code: Code = input\n}\n\
         echo \"reached\"\n";
    let project = Project::script(source);
    let found = project.refused(&["run", "main.kscript", "--steps", "50000000"]);
    assert_eq!(found["code"], "KS_STEP_LIMIT", "{found}");
}

/// One instruction checks the whole list, for more steps than a request has.
#[test]
fn a_list_of_checks_has_the_steps_of_its_run() {
    let source = "fn slow(value: string): bool {\n    var n = 0\n    for i in 0..50000 {\n        n = n + 1\n    }\n    return n > 0\n}\n\
         type Code with [string] { check: slow }\n\
         let input = (0..600)->map(fn(n: int) => \"{n}\")->toJson()->parseJson()\n\
         let codes: list<Code> = input\n\
         echo codes.length\n";
    let project = Project::script(source);
    let found = project.refused(&["run", "main.kscript", "--steps", "50000000"]);
    assert_eq!(found["code"], "KS_STEP_LIMIT", "{found}");
    assert_eq!(project.printed(&["run", "main.kscript"]), "600");
}

#[test]
fn a_check_that_fails_refuses_the_value_and_says_nothing_of_it() {
    let source = "fn loud(value: string): bool {\n    if value != \"ok\" {\n        throw {type: \"Bad\", message: \"saw {value}\"}\n    }\n    return true\n}\n\
         type Code with [string] { check: loud else \"Not that code\" }\n\
         let input = '\"secret\"'->parseJson()\n\
         fn report(error: map) {\n    echo error->toJson()\n    return null\n}\n\
         let code: Code? = input catch Type => report(err)\n\
         let good: Code = '\"ok\"'->parseJson()\n\
         echo good\n";
    let project = Project::script(source);
    let printed = project.printed(&["run", "main.kscript"]);
    assert!(!printed.contains("secret"), "{printed}");
    assert!(printed.contains(r#""rule":"check""#), "{printed}");
    assert!(printed.ends_with("ok"), "{printed}");
}

#[cfg(feature = "host")]
mod host {
    use super::*;

    const LIBRARY: &str = r#"
export fn has(name: string): bool => hostRead(name) != ""
export fn time(value: string): bool => hostClock() > 0
export fn lucky(value: string): bool => hostRandom(1) != ""
export fn peek(name: string): string => hostRead(name)
"#;

    fn project(library: &str, main: &str) -> Project {
        let manifest = json!({"schemaVersion":1,"dependencies":{
            "acme/lib":{"path":"lib","host":["read"]}}});
        Project::new(&[
            ("data/note.txt", "secret"),
            ("kscript.json", &manifest.to_string()),
            (
                "lib/kscript.json",
                r#"{"schemaVersion":1,"name":"acme/lib","kind":"library","version":"1.0.0",
                "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
            ),
            ("lib/index.kscript", library),
            (
                "main.kscript",
                &format!("import \"acme/lib\" as lib\n{main}"),
            ),
        ])
    }

    /// The package has the right and the application grants it. Still no check
    /// may come near it.
    fn denied_with_the_right(library: &str, main: &str) {
        let project = project(&format!("{LIBRARY}{library}"), main);
        let found = project.refused(&["lock", "main.kscript"]);
        assert_eq!(found["code"], "KS_CHECK", "{library}\n{main}\n{found}");
    }

    #[test]
    fn a_check_cannot_call_the_host_by_any_path() {
        for check in [
            // The function of the package itself.
            "check: lib.has",
            "check: lib.time",
            "check: lib.lucky",
        ] {
            denied_with_the_right("", &format!("type Code with [string] {{ {check} }}\n"));
        }
        for main in [
            // A function of the application that calls it.
            "fn mine(value: string): bool => lib.has(value)\n",
            // Two calls away.
            "fn two(value: string): bool => lib.has(value)\n\
             fn mine(value: string): bool => two(value)\n",
            // A closure.
            "fn mine(value: string): bool {\n    let f = fn(name: string): bool => lib.has(name)\n    return f(value)\n}\n",
            // A function value that is handed on.
            "fn run(f: fn(string): bool, value: string): bool => f(value)\n\
             fn mine(value: string): bool => run(lib.has, value)\n",
            // A function value from a list.
            "fn mine(value: string): bool {\n    let all = [lib.has]\n    return all[0](value)\n}\n",
            // A callback of a built-in.
            "fn mine(value: string): bool {\n    let names = [value]\n    let found = names->filter(fn(n) => lib.has(n))\n    return found.length > 0\n}\n",
            // A method.
            "struct Door {\n    fn open(name: string): bool => lib.has(name)\n}\n\
             fn mine(value: string): bool => Door()->open(value)\n",
            // A method through a contract.
            "interface Opens {\n    fn open(name: string): bool\n}\n\
             struct Door {\n    fn open(name: string): bool => lib.has(name)\n}\n\
             fn use(door: Opens, value: string): bool => door->open(value)\n\
             fn mine(value: string): bool => use(Door(), value)\n",
        ] {
            denied_with_the_right(
                "",
                &format!("{main}type Code with [string] {{ check: mine }}\n"),
            );
        }
    }

    #[test]
    fn a_type_of_a_package_cannot_call_the_host_either() {
        denied_with_the_right(
            "export type Code with [string] { check: has }\n",
            "let input = '\"note.txt\"'->parseJson()\nlet code: lib.Code = input\n",
        );
        denied_with_the_right(
            "export struct Ticket { code: string with { check: has } }\n",
            "echo 1\n",
        );
    }

    #[test]
    fn a_tidy_cannot_call_the_host_either() {
        for main in [
            "type Code with [string] { tidy: lib.peek }\n",
            "fn mine(value: string): string => lib.peek(value)\n\
             type Code with [string] { tidy: mine }\n",
            "fn mine(value: string): string {\n    let all = [lib.peek]\n    return all[0](value)\n}\n\
             type Code with [string] { tidy: mine }\n",
        ] {
            denied_with_the_right("", main);
        }
        denied_with_the_right(
            "export type Code with [string] { tidy: peek }\n",
            "let input = '\"note.txt\"'->parseJson()\nlet code: lib.Code = input\n",
        );
    }

    // A call on an untyped value picks a built-in, never a method of the
    // value, so a check cannot reach one that way.
    #[test]
    fn an_untyped_call_in_a_check_runs_no_method() {
        let main = "struct Door {\n    fn open(name: string): bool => lib.has(name)\n}\n\
             fn mine(value: string): bool {\n    let door: any = Door()\n    return door->open(value)\n}\n\
             type Code with [string] { check: mine }\n\
             let input = '\"note.txt\"'->parseJson()\n\
             let code: Code = input\n\
             echo \"passed\"\n";
        let project = project(LIBRARY, main);
        let locked = project.cli(&["lock", "main.kscript"]);
        // Either the call does not build, or it fails without reading.
        if locked.status.success() {
            let output = project.cli(&["run", "main.kscript", "--read", "data"]);
            assert_eq!(output.status.code(), Some(3), "{output:?}");
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(!text.contains("passed"), "{text}");
        }
    }

    #[test]
    fn a_pure_check_of_a_package_runs() {
        let library = "export fn even(value: int): bool => value % 2 == 0\n\
             export type Even with [int] { check: even else \"An even number\" }\n";
        let main = "let input = '3'->parseJson()\n\
             fn report(error: map) {\n    echo error.errors[0]->get(\"message\")\n    return null\n}\n\
             let a: lib.Even? = input catch Type => report(err)\n\
             type Mine with [int] { check: lib.even }\n\
             let b: Mine? = input catch Type => null\n\
             let c: Mine = '4'->parseJson()\n\
             echo \"{b} {c}\"\n";
        let project = project(library, main);
        assert!(project.cli(&["lock", "main.kscript"]).status.success());
        assert_eq!(
            project.printed(&["run", "main.kscript"]),
            "An even number\nnull 4"
        );
    }
}

// Each line is `path|rule|message` of one entry of `errors`.
const REPORT: &str = r#"
fn report(error: map) {
    for field in error.errors {
        echo "{field.path}|{field->get("rule") ?? "-"}|{field->get("message") ?? "-"}"
    }
    return null
}
"#;

// The check digits of an IBAN: ISO 13616, the letters as numbers, modulo 97.
const IBAN: &str = r#"
fn isIban(text: string): bool {
    let letters = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"
    let moved = "{text->slice(4)}{text->slice(0, 4)}"
    var rest = 0
    for i in 0..moved.length {
        let value = letters->indexOf(moved->slice(i, i + 1)) ?? -1
        if value < 0 {
            return false
        }
        rest = (rest * (value > 9 ? 100 : 10) + value) % 97
    }
    return rest == 1
}
type Iban with [string] {
    min: 15
    max: 34
    check: isIban else "That IBAN is not right"
}
"#;

#[test]
fn typed_input_runs_the_check_and_says_the_message() {
    let source = format!(
        r#"{IBAN}{REPORT}
struct Payment {{
    iban: Iban
    others: list<Iban> = []
}}
let good = '{{"iban": "GB82WEST12345698765432", "others": []}}'->parseJson()
let bad = '{{"iban": "GB82WEST12345698765433", "others": ["GB82WEST12345698765432", "DE00000000000000"]}}'->parseJson()
let short = '{{"iban": "GB82", "others": []}}'->parseJson()
let a: Payment = good
echo a.iban
let b: Payment? = bad catch Type => report(err)
let c: Payment? = short catch Type => report(err)
"#
    );
    Project::script(&source).everywhere(&[
        "GB82WEST12345698765432",
        "iban|check|That IBAN is not right",
        "others[1]|check|That IBAN is not right",
        "iban|min|-",
    ]);
}

#[test]
fn a_field_and_an_argument_run_it_too() {
    let source = format!(
        r#"fn isLuhn(digits: string): bool {{
    var sum = 0
    for i in 0..digits.length {{
        let at = digits.length - 1 - i
        var n = digits->slice(at, at + 1)->toInt() ?? 0
        if i % 2 == 1 {{
            n = n * 2
        }}
        sum = sum + (n > 9 ? n - 9 : n)
    }}
    return sum % 10 == 0
}}
{REPORT}
struct Order {{
    card: string with {{ pattern: /[0-9]+/, check: isLuhn else "Check the card number" }}
}}
fn pay(order: Order): string => order.card
let good = '{{"card": "4111111111111111"}}'->parseJson()
let bad = '{{"card": "4111111111111112"}}'->parseJson()
echo pay(good)
let refused: Order? = bad catch Type => report(err)
"#
    );
    Project::script(&source).everywhere(&["4111111111111111", "card|check|Check the card number"]);
}

#[test]
fn a_written_value_is_checked_when_the_program_runs() {
    let types = "fn lower(value: string): bool => value == value->lower()\n\
         type Name with [string] { min: 2, check: lower else \"Small letters\" }\n";
    let found = Project::script(&format!("{types}let name: Name = \"Ann\"\n"))
        .refused(&["run", "main.kscript"]);
    assert_eq!(found["code"], "KS_REFINEMENT", "{found}");
    // A rule without code is still found while building.
    let found = Project::script(&format!("{types}let name: Name = \"a\"\n"))
        .refused(&["check", "main.kscript"]);
    assert_eq!(found["code"], "KS_REFINEMENT", "{found}");
    Project::script(&format!(
        "{types}struct Pet {{ name: Name = \"rex\" }}\n\
         fn call(name: Name = \"tom\"): string => name\n\
         let name: Name = \"ann\"\necho \"{{name}} {{Pet().name}} {{call()}}\"\n"
    ))
    .everywhere(&["ann rex tom"]);
    let found = Project::script(&format!(
        "{types}fn call(name: Name = \"Tom\"): string => name\necho call()\n"
    ))
    .refused(&["run", "main.kscript"]);
    assert_eq!(found["code"], "KS_REFINEMENT", "{found}");
}

#[test]
fn describe_names_the_check() {
    let project = Project::script(
        "fn ok(value: string): bool => true\n\
         type Code with [string] { check: ok else \"Not that one\" }\n\
         struct Card { pin: string with { check: ok } }\n",
    );
    let output = project.cli(&["describe", "main.kscript"]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    for part in [r#""check":"ok""#, r#""messages":{"check":"Not that one"}"#] {
        assert!(text.contains(part), "{part} in {text}");
    }
}

// `tidy:` gives the value to keep: after `trim` and `lower`, before the other
// rules.
const PHONE: &str = r#"
fn digits(value: string): string => value->replace("x", "")->replace(" ", "")
fn noBlank(value: string): bool => not value->contains(" ")
type Phone with [string] {
    trim
    lower
    tidy: digits
    min: 3 else "Too short"
    max: 4
    pattern: /[0-9]+/
    check: noBlank
}
"#;

#[test]
fn a_tidied_value_is_the_value_everywhere() {
    let source = format!(
        r#"{PHONE}{REPORT}
struct Pet {{
    phone: Phone
    others: list<Phone> = []
    spare: Phone = " 9 9 9 "
    rule phone != spare else "Two numbers"
}}
fn show(phone: Phone) {{
    echo phone
}}
let input = '{{"phone": " X 12 34 ", "others": ["x 5 6 7"], "spare": " 9 9 9 "}}'->parseJson()
let pet: Pet = input
echo "{{pet.phone}} {{pet.others[0]}} {{pet.spare}}"
echo pet->toJson()
let literal: Pet = {{phone: " 5 5 5 "}}
echo "{{literal.phone}} {{literal.spare}}"
let written: Phone = "  X 4 5 6  "
echo written
let loose: any = " 7 8 9 "
show(loose)
show("x 1 1 1")
var all: list<Phone> = [" 2 2 2 "]
all->push(" 3 3 3 ")
echo all->join(",")
let short = '{{"phone": " x 1 x ", "others": [], "spare": "999"}}'->parseJson()
let same = '{{"phone": "99 9", "others": [], "spare": "999"}}'->parseJson()
let a: Pet? = short catch Type => report(err)
let b: Pet? = same catch Type => report(err)
"#
    );
    Project::script(&source).everywhere(&[
        "1234 567 999",
        r#"{"phone":"1234","others":["567"],"spare":"999"}"#,
        "555 999",
        "456",
        "789",
        "111",
        "222,333",
        "phone|min|Too short",
        "|-|Two numbers",
    ]);
}

#[test]
fn a_tidy_that_throws_is_a_problem_of_the_field() {
    let source = format!(
        r#"fn number(value: string): string {{
    if not value->matches(/^[0-9]+$/) {{
        throw {{type: "Bad", message: "saw {{value}}"}}
    }}
    return value
}}
type Code with [string] {{ tidy: number else "Not a number" }}
{REPORT}
struct Pair {{
    left: Code
    right: Code
}}
let input = '{{"left": "secret", "right": "1"}}'->parseJson()
let pair: Pair? = input catch Type => report(err)
echo "after"
"#
    );
    let project = Project::script(&source);
    project.everywhere(&["left|tidy|Not a number", "after"]);
}

#[test]
fn a_runtime_error_in_a_tidy_or_check_keeps_its_own_code() {
    for (name, result, value) in [("check", "bool", "n > 0"), ("tidy", "string", "\"{n}\"")] {
        let source = format!(
            "fn over(value: string): {result} {{\n    var n = 9223372036854775807\n    n += value.length\n    return {value}\n}}\n\
             type Code with [string] {{ {name}: over else \"Not shown\" }}\n\
             let input = '\"x\"'->parseJson()\n"
        );
        let found = Project::script(&format!("{source}let code: Code = input\n"))
            .refused(&["run", "main.kscript"]);
        assert_eq!(found["code"], "KS_OVERFLOW", "{name}: {found}");
        // A typed boundary reports that code, and no rule of the type.
        let caught = format!(
            "{source}fn report(error: map) {{\n    echo error->toJson()\n    return null\n}}\n\
             let code: Code? = input catch Type => report(err)\n"
        );
        let printed = Project::script(&caught).printed(&["run", "main.kscript"]);
        let error: Value = serde_json::from_str(&printed).unwrap();
        assert_eq!(
            error["errors"][0]["code"], "KS_OVERFLOW",
            "{name}: {printed}"
        );
        assert!(error["errors"][0]["rule"].is_null(), "{name}: {printed}");
    }
}

#[test]
fn a_tidy_is_held_to_the_same_limits_as_a_check() {
    for source in [
        // Output.
        "fn noisy(value: string): string {\n    echo value\n    return value\n}\n\
         type Code with [string] { tidy: noisy }\n",
        // Its own type, and another type that runs code.
        "fn again(value: string): string {\n    let code: Code = value\n    return code\n}\n\
         type Code with [string] { tidy: again }\n",
        "fn same(value: string): string => value\ntype Other with [string] { tidy: same }\n\
         fn via(value: string): bool {\n    let other: Other = value\n    return true\n}\n\
         type Code with [string] { check: via }\n",
        // A constant of an imported file would run it while building.
        "fn same(value: string): string => value\ntype Code with [string] { tidy: same }\n\
         fn give(value: string): string => value\nstruct Box { code: Code }\n\
         fn boxed(value: string): string => Box(code: value).code\n\
         type Outer with [string] { tidy: boxed }\n",
    ] {
        denied(source);
    }
    let project = Project::script(
        "fn size(value: string): int => value.length\ntype Code with [string] { tidy: size }\n",
    );
    let found = project.refused(&["check", "main.kscript"]);
    assert_eq!(found["code"], "KS_TYPE", "{found}");
    let project = Project::new(&[
        (
            "codes.kscript",
            "fn same(value: string): string => value\nexport type Code with [string] { tidy: same }\n\
             export const CODE: Code = \"a\"\n",
        ),
        (
            "main.kscript",
            "import \"./codes.kscript\" as codes\necho codes.CODE\n",
        ),
    ]);
    let found = project.refused(&["check", "main.kscript"]);
    assert_eq!(found["code"], "KS_CHECK", "{found}");
    let spin = "fn spin(value: string): string {\n    var n = 0\n    for i in 0..100000000 {\n        n = n + 1\n    }\n    return value\n}\n\
         type Code with [string] { tidy: spin }\n\
         let code: Code = '\"x\"'->parseJson()\n";
    let found = Project::script(spin).refused(&["run", "main.kscript"]);
    assert_eq!(found["code"], "KS_STEP_LIMIT", "{found}");
}
