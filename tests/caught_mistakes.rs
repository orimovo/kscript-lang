//! Failures that a program catches by their name: a mistake in a value only
//! where a `catch` names it, and a failure outside like any exception.
use crate::support::program::{Program, documented, rejects};
use std::process::Command;

/// Every line of `expected` in the VM and in both built programs.
fn prints(source: &str, expected: &str) {
    Program::new(source).prints(expected);
}

#[test]
fn a_catch_that_names_a_mistake_takes_it() {
    prints(
        r#"
let total = 10
let parts = 0
let xs = [1, 2]
let row = {name: "Ada"}
let person: any = null
let big = 9223372036854775807
echo xs[3] catch Index => 0
echo row["city"] catch Key => "unknown"
echo total / parts catch Math => 0.5
echo big + total catch Math => -1
echo person.name->upper() catch Null => "-"
echo person->upper() catch Null => "method"
echo person + 1 catch Null => "operator"
echo person[0] catch Null => "index"
echo xs[9] catch Math | Key | Index => "list"
fn deep(n: int): any => n == 0 ? [1][7 + 0] : deep(n - 1)
echo deep(20) catch Index => "from a call"
"#,
        "0\nunknown\n0.5\n-1\n-\nmethod\noperator\nindex\nlist\nfrom a call",
    );
}

#[test]
fn a_catch_without_the_name_lets_a_mistake_end_the_program() {
    for (source, code) in [
        ("echo [1][3 + 0] catch => 0", "KS_INDEX"),
        ("echo [1][3 + 0] catch Key => 0", "KS_INDEX"),
        (
            "try { echo 1 / (1 - 1) } catch { echo \"no\" }",
            "KS_DIV_ZERO",
        ),
        (
            "try { echo 1 / (1 - 1) } catch err { echo err }",
            "KS_DIV_ZERO",
        ),
        (
            "try { echo 1 / (1 - 1) } catch Error { echo \"no\" }",
            "KS_DIV_ZERO",
        ),
        (
            "try { echo 1 / (1 - 1) } catch Index { echo 1 } catch { echo 2 }",
            "KS_DIV_ZERO",
        ),
        (
            "let row = {a: 1}\ntry { echo row[\"b\"] } finally { echo \"end\" }",
            "KS_KEY",
        ),
        (
            "let p: any = null\ntry { try { echo p.x } catch Null as e { throw e } } catch { echo 1 }",
            "KS_FIELD",
        ),
        (
            "let p: any = null\ntry { echo p.x } catch Null { throw }",
            "KS_FIELD",
        ),
    ] {
        Program::new(source).stops(code);
    }
}

#[test]
fn a_mistake_that_nothing_takes_keeps_its_first_place() {
    let source = "fn share(n: int): int => 10->divFloor(n)\n\
                  fn all(): int {\n    try { return share(0) } catch Math as e { throw e }\n}\n\
                  echo all()\n";
    let program = Program::new(source);
    let (failed, native) = program.stops("KS_DIV_ZERO");
    assert_eq!(failed["span"]["line"], 1, "{failed}");
    let text = String::from_utf8(native.stderr).unwrap();
    assert!(text.starts_with("KS_DIV_ZERO main.kscript:1:"), "{text}");
}

/// The report of a stop names the `catch` that takes it.
#[test]
fn a_stop_says_which_catch_takes_it() {
    for (source, name) in [
        ("echo [1][3 + 0]", "Index"),
        ("let row = {a: 1}\necho row[\"b\"]", "Key"),
        ("echo 1 / (1 - 1)", "Math"),
        ("echo 9223372036854775807 + [1][0]", "Math"),
        ("let person: any = null\necho person.name->upper()", "Null"),
    ] {
        let failed = Program::new(source).invoke("run", &[], 3);
        let help = failed["help"].as_str().unwrap();
        assert!(help.contains(&format!("catch {name}")), "{failed}");
    }
}

#[test]
fn finally_runs_once_and_the_program_still_ends() {
    let program = Program::new(
        "fn f(): int {\n    try { return [1][4 + 0] } catch NotFound { return 1 } finally { echo \"end\" }\n}\n\
         try { echo f() } catch Index as e { echo e.code }",
    );
    program.prints("end\nKS_INDEX");
}

#[test]
fn a_caught_mistake_says_what_and_where() {
    prints(
        "fn average(xs: list<int>): int {\n    return xs[0]->divFloor(0)\n}\n\
         fn walk(n: int): int => n == 0 ? average([4]) : walk(n - 1)\n\
         try { echo walk(2) } catch Math as e {\n    \
         echo e.type\n    echo e.code\n    echo e->where()?.file\n    echo e->where()?.line\n    \
         echo e->where()?.calls?->map(fn(c) => \"{c.function}:{c.line}\")\n    \
         echo e.message.length > 0\n    echo e->keys()\n}",
        "Math\n\
         KS_DIV_ZERO\n\
         main.kscript\n\
         2\n\
         [walk:4, walk:4, walk:4, :5]\n\
         true\n\
         [type, message, code]",
    );
}

#[test]
fn a_change_that_failed_leaves_the_value() {
    prints(
        r#"
var xs = [1, 2, 3]
var row: map = {list: [1, 2], name: "a"}
for i in 0..2 {
    try { xs = xs->insert(5->divFloor(i), 9) } catch Math { echo "zero" }
    try { xs[9] = 1 } catch Index { echo xs.length }
    try { row["no"]["x"] = 1 } catch Key { echo row }
    try { row.list[7] = 1 } catch Index { echo row.list }
}
try { xs = xs->push(1)->push(xs[40]) } catch Index { echo xs }
try { xs = xs->push(xs[40]) } catch Index { echo xs }
try { xs = xs->push("x"->toInt()) } catch Type { echo xs }
"#,
        "zero\n3\n{list: [1, 2], name: a}\n[1, 2]\n4\n{list: [1, 2], name: a}\n[1, 2]\n\
         [1, 2, 3, 9]\n[1, 2, 3, 9]\n[1, 2, 3, 9]",
    );
}

#[test]
fn a_loop_goes_on_after_every_mistake() {
    prints(
        r#"
var bad = 0
var good = 0
for i in 0..1000 {
    try {
        good += 100->divFloor(i % 4)
    } catch Math { bad += 1 }
}
echo bad
echo good
var kept: list<int> = []
for i in 0..300 { kept->push([1, 2][i % 3] catch Index => 0) }
echo kept->sum()
"#,
        "250\n45750\n300",
    );
}

#[test]
fn an_exception_of_a_program_is_no_mistake() {
    prints(
        "try { throw Math \"by hand\" } catch err { echo err.message }\n\
         echo (fn() => \"x\")() catch Math => 1",
        "by hand\nx",
    );
}

#[cfg(feature = "lsp")]
#[test]
fn a_catch_that_can_never_run_is_a_warning() {
    let notes = |source: &str| {
        let program = Program::new(source);
        let found = program.run(&["check", "main.kscript"]);
        let list = found["result"]["diagnostics"].as_array().cloned();
        let codes = list.unwrap_or_default();
        codes.iter().map(|d| d["code"].clone()).collect::<Vec<_>>()
    };
    assert_eq!(
        notes("let a = 1\necho a + 1 catch Index => 0"),
        ["KS_CATCH_UNUSED"]
    );
    assert_eq!(
        notes("let a = [1]\necho a[1] catch Math => 0"),
        ["KS_CATCH_UNUSED"]
    );
    // One of the two can happen here.
    let both = "let a = [1]\necho a[1] catch Math | Index => 0";
    assert_eq!(notes(both), ["KS_CATCH_UNUSED"]);
    for quiet in [
        "let a = 1\necho a + 1 catch Math => 0",
        "fn f(): int => 1\necho f() catch Index => 0",
    ] {
        assert!(!notes(quiet).contains(&"KS_CATCH_UNUSED".into()), "{quiet}");
    }
    let slip = notes("let a = [1]\necho a[1] catch Idnex => 0");
    assert!(slip.contains(&"KS_ERROR_NAME".into()), "{slip:?}");
}

#[test]
fn a_program_has_no_error_with_such_a_name() {
    for name in ["Index", "Key", "Math", "Null"] {
        rejects(&format!("error {name} {{}}\necho 1"), "KS_NAME", name);
        rejects(
            &format!("export error {name} {{}}\necho 1"),
            "KS_NAME",
            name,
        );
    }
}

#[cfg(feature = "host")]
mod outside {
    use super::*;
    use serde_json::json;
    use std::process::Command;

    /// A program whose package reads and writes files for it.
    fn with_files(source: &str) -> Program {
        let project = json!({"schemaVersion": 1, "dependencies":
            {"acme/files": {"path": "files", "host": ["read", "write", "edit", "exec"]}}});
        let manifest = json!({"schemaVersion": 1, "name": "acme/files", "kind": "library",
            "version": "1.0.0", "exports": {".": "index.kscript"}});
        let program = Program::new(&format!("import \"acme/files\" as files\n{source}"))
            .file("kscript.json", &project.to_string())
            .file("files/kscript.json", &manifest.to_string())
            .file(
                "files/index.kscript",
                "export fn read(name: string): string => hostRead(name)\n\
                 export fn lines(name: string): any => hostReadLines(name, 0, null, null)\n\
                 export fn write(name: string, text: string): any => hostWrite(name, text)\n\
                 export fn copy(from: string, to: string): any => hostCopy(from, to)\n\
                 export fn run(args: list<string>): any => hostProcess(args, 50ms)\n",
            )
            .file("data/taken.txt", "x");
        program.run(&["lock", "main.kscript"]);
        program
    }

    fn both(program: &Program, flags: &[&str], expected: &str) {
        let mut args = vec!["run", "main.kscript"];
        args.extend(flags);
        let found = program.run(&args);
        assert_eq!(found["result"]["output"], expected, "{found}");
        let app = program
            .0
            .join(format!("app{}", std::env::consts::EXE_SUFFIX));
        program.invoke("build", &["--out", app.to_str().unwrap()], 0);
        let output = Command::new(app)
            .current_dir(&program.0)
            .args(flags)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert_eq!(text, format!("{expected}\n"), "{output:?}");
    }

    #[test]
    fn a_missing_file_is_an_ordinary_failure() {
        let program = with_files(
            r#"
echo files.read("notes.txt") catch FileNotFound => "none"
echo files.read("notes.txt") catch => "bare"
try { echo files.read("sub/notes.txt") } catch FileNotFound as err {
    echo err.path
    echo err.code
}
echo files.lines("taken.txt").items
try { echo files.lines("sub/lines.txt") } catch FileNotFound as err { echo err.path }
try { files.write("taken.txt", "y") } catch FileExists as err { echo err.path }
try { files.copy("taken.txt", "taken.txt") } catch FileExists | IO as err { echo err.path }
try { files.copy("gone.txt", "new.txt") } catch FileNotFound as err { echo err.path }
"#,
        );
        both(
            &program,
            &["--edit", "data", "--read", "data"],
            "none\nbare\nsub/notes.txt\nKS_FILE_MISSING\n[x]\nsub/lines.txt\ntaken.txt\ntaken.txt\ngone.txt",
        );
    }

    #[test]
    fn io_takes_every_failure_of_a_file() {
        let program = with_files(
            r#"
try { echo files.read("gone.txt") } catch IO as err { echo err.type }
try { files.write("taken.txt", "y") } catch IO as err { echo err.type }
try { throw {type: "Timeout", message: "late"} } catch IO { echo "no" } catch Timeout { echo "late" }
"#,
        );
        both(
            &program,
            &["--edit", "data", "--read", "data"],
            "FileNotFound\nFileExists\nlate",
        );
        rejects(
            "try { echo 1 } catch IO { echo 2 } catch FileNotFound { echo 3 }",
            "KS_UNREACHABLE",
            "FileNotFound",
        );
        // An error of the program with such a name is another one.
        let own = "error FileNotFound { path: string }\n\
             try { throw FileNotFound {message: \"no\", path: \"a\"} } catch IO { echo 1 } catch FileNotFound { echo 2 }";
        Program::new(own).prints("2");
    }

    #[test]
    fn a_refused_right_is_never_caught() {
        let program = with_files(
            "try { echo files.read(\"taken.txt\") } catch { echo \"no\" } finally { echo \"end\" }",
        );
        let found = program.run(&["run", "main.kscript"]);
        assert_eq!(found["diagnostics"][0]["code"], "KS_GRANT", "{found}");
    }

    #[test]
    fn a_failure_that_nothing_takes_ends_with_its_own_code() {
        let program = with_files(
            "try { echo files.read(\"no.txt\") } catch FileNotFound as err { throw err }",
        );
        let found = program.run(&["run", "main.kscript", "--read", "data"]);
        assert_eq!(
            found["diagnostics"][0]["code"], "KS_FILE_MISSING",
            "{found}"
        );
        let text = found.to_string();
        let data = program.0.join("data").canonicalize().unwrap();
        assert!(!text.contains(data.to_str().unwrap()), "{text}");
    }
}

#[test]
fn the_examples_of_the_chapter_run() {
    documented("errors.md", "## Catch a mistake in a value");
}

/// What a built program says about a stop, with `flags` for the build and
/// `words` for the program.
fn stop(program: &Program, flags: &[&str], words: &[&str]) -> String {
    let name = format!("stop{}{}", flags.len(), std::env::consts::EXE_SUFFIX);
    let binary = program.0.join(name);
    if !binary.exists() {
        let args = [&["--out", binary.to_str().unwrap()], flags].concat();
        program.invoke("build", &args, 0);
    }
    let output = Command::new(&binary).args(words).output().unwrap();
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

const CHAIN: &str = "fn last(xs: list<int>): int {
    return xs[4]
}
fn down(n: int): int {
    if n == 0 => return last([1])
    return down(n - 1)
}
echo down(30)";

#[test]
fn a_mistake_names_every_call_that_led_to_it() {
    let program = Program::new(CHAIN);
    let failed = program.invoke("run", &[], 3);
    let calls = failed["calls"].as_array().unwrap();
    let told: Vec<_> = calls
        .iter()
        .map(|call| (call["span"]["line"].as_i64(), call["times"].as_i64()))
        .collect();
    assert_eq!(
        told,
        [(Some(5), None), (Some(6), Some(30)), (Some(8), None)]
    );
    let said = stop(&program, &[], &[]);
    assert_eq!(stop(&program, &["--native"], &[]), said);
    for place in [
        "main.kscript:2:12",
        "main.kscript:5:25",
        "main.kscript:6:12",
        "main.kscript:8:6",
    ] {
        assert_eq!(said.matches(place).count(), 1, "{said}");
    }
    assert!(said.starts_with("KS_INDEX "), "{said}");
}

#[test]
fn a_limit_names_every_call_through_a_finally() {
    let program = Program::new(
        "fn far(): int {
    return 'ab'->repeat(2000000000).length
}
fn near(): int {
    try { return far() } finally { echo 'no' }
}
echo near()",
    );
    let said = stop(&program, &[], &[]);
    assert_eq!(stop(&program, &["--native"], &[]), said);
    for place in ["main.kscript:2:12", "main.kscript:5:18", "main.kscript:7:6"] {
        assert_eq!(said.matches(place).count(), 1, "{said}");
    }
}

#[test]
fn whoever_starts_a_program_can_ask_for_every_call() {
    // Without a terminal every call is there anyway. The script never sees the option.
    let program = Program::new(CHAIN);
    let failed = program.invoke("run", &["--stack-trace"], 3);
    assert_eq!(failed["calls"], program.invoke("run", &[], 3)["calls"]);
    let said = stop(&program, &[], &["--stack-trace"]);
    assert_eq!(said, stop(&program, &[], &[]));
}

#[test]
fn a_build_can_leave_the_places_out() {
    let program = Program::new(CHAIN);
    for flags in [&["--no-places"][..], &["--native", "--no-places"]] {
        let said = stop(&program, flags, &[]);
        assert!(said.starts_with("KS_INDEX "), "{said}");
        assert!(
            !said.contains(".kscript") && !said.contains("down"),
            "{said}"
        );
    }
}

#[test]
fn leaving_a_finally_does_not_drop_a_mistake() {
    for source in [
        "fn check(): bool => [true][1 + 0]\n\
         fn guard(): bool {\n    var ok = true\n    try { ok = check() } finally { return ok }\n}\n\
         echo guard()",
        "for i in 0..2 {\n    try { echo [1][3 + 0] } finally { continue }\n}\necho \"past\"",
        "for i in 0..2 {\n    try { echo [1][3 + 0] } finally { break }\n}\necho \"past\"",
        "fn f(): int {\n    try { echo [1][3 + 0] } finally {\n        try { return 1 } finally { echo \"end\" }\n    }\n}\n\
         echo f()",
    ] {
        Program::new(source).stops("KS_INDEX");
    }
    // A thrown failure and an ordinary way out are left as before.
    prints(
        "fn boom(): int {\n    throw \"no\"\n}\n\
         fn f(): int {\n    try { return boom() } finally { return 1 }\n}\n\
         fn g(): int {\n    try { return 2 } finally { return 3 }\n}\n\
         fn h(): int {\n    for i in 0..3 { try { echo i } finally { break } }\n    \
         try { return [4][0] } finally { echo \"end\" }\n}\n\
         echo f()\necho g()\necho h()",
        "1\n3\n0\nend\n4",
    );
}
