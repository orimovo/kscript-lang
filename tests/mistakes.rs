//! Every mistake of a program at once, from the real command. A mistake that
//! follows from another is not one, so these cases count them exactly.
use serde_json::{Value, json};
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
        let name = format!(
            "ks-mistakes-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&root).unwrap();
        for (name, text) in files {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        Self(root)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .env_remove("KSCRIPT_ENV")
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let out = self.run(args);
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{out:?}"))
    }

    /// File, line and code of each mistake, the first one first.
    fn check(&self, file: &str) -> Vec<(String, u64, String)> {
        listed(&self.json(&["check", file, "--json"]))
    }
}

fn listed(report: &Value) -> Vec<(String, u64, String)> {
    let all = report["diagnostics"].as_array();
    all.into_iter()
        .flatten()
        .map(|e| {
            let file = PathBuf::from(e["file"].as_str().unwrap_or_default());
            (
                file.file_name().unwrap().to_string_lossy().into_owned(),
                e["span"]["line"].as_u64().unwrap(),
                e["code"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn one(source: &str) -> Vec<(u64, String)> {
    let project = Project::new(&[("main.kscript", source)]);
    let mut found: Vec<_> = project
        .check("main.kscript")
        .into_iter()
        .map(|(_, line, code)| (line, code))
        .collect();
    found.sort();
    found
}

fn expect(source: &str, expected: &[(u64, &str)]) {
    let expected: Vec<_> = expected
        .iter()
        .map(|(line, code)| (*line, (*code).to_owned()))
        .collect();
    assert_eq!(one(source), expected, "{source}");
}

#[test]
fn a_mistake_in_each_kind_of_body_is_listed_once() {
    expect(
        r#"let price: int = "a"
echo price + 1
for item in [1, 2] {
    let half: bool = 2
    echo missing
}
if price > 1 {
    if price > 2 {
        echo absent
    }
}
let size = match price {
    1 => gone
    _ => 2
}
echo size
let twice = fn(n: int) {
    return unknown(n)
}
echo twice(1)
fn later(n: int): string {
    let text: string = n
    return text
}
echo later(2)
while lost {
    echo 1
}
"#,
        &[
            (1, "KS_TYPE"),
            (4, "KS_TYPE"),
            (5, "KS_NAME"),
            (9, "KS_NAME"),
            (13, "KS_NAME"),
            (18, "KS_CALL"),
            (22, "KS_TYPE"),
            (26, "KS_NAME"),
        ],
    );
}

#[test]
fn what_follows_from_a_mistake_is_not_listed() {
    // A name without a type is unknown, and so is all that comes from it.
    expect(
        "let total = totl\nlet more = total + 1\necho more\nfor n in total { echo n }\nif total > 1 { echo total }\n",
        &[(1, "KS_NAME")],
    );
    // So is a parameter of an unknown type, and a result that failed.
    expect(
        "fn a(n: Nothing) => n.size\nfn b() => totl\necho a(1)\nlet c: int = b()\necho c + 1\n",
        &[(1, "KS_TYPE"), (2, "KS_NAME")],
    );
    expect(
        "struct P { a: Missing }\nfn f(p: P): P => P(a: p.a)\necho f(P(a: 1)).a\n",
        &[(1, "KS_TYPE")],
    );
    // The test for null is gone with the statement that held it.
    expect(
        "fn f(a: int?): int {\n    if a == null and totl { return 0 }\n    return a + 1\n}\necho f(1)\n",
        &[(2, "KS_NAME")],
    );
    // A `throw` that is wrong itself still ends its block.
    for thrown in ["totl", "{ type: \"Bad\", message: totl }"] {
        expect(
            &format!(
                "fn f(a: int?): int {{\n    if a == null {{ throw {thrown} }}\n    return a + 1\n}}\necho f(1)\n"
            ),
            &[(2, "KS_NAME")],
        );
    }
}

#[test]
fn a_name_that_was_given_a_type_keeps_it() {
    expect(
        "let price: int = \"a\"\nlet text: string = price\n",
        &[(1, "KS_TYPE"), (2, "KS_TYPE")],
    );
}

#[test]
fn syntax_mistakes_are_listed_together_and_hide_the_types() {
    let source = "let = 1\nlet a: int = \"x\"\nfn f(a: int {)\n    return a\n}\nlet b = 2 +* 3\nif a {\n    let 5 = b\n    echo b\n}\necho a\n";
    let lines = [1, 3, 6, 8].map(|line| (line, "KS_SYNTAX"));
    expect(source, &lines);
    // Nothing after a text or a bracket that stays open can be read.
    expect("let a = 1\nlet b = [1, 2\nlet = 2\n", &[(3, "KS_SYNTAX")]);
    expect(
        "let = 1\nfn f(a: int {\n    let = 2\n}\n",
        &[(1, "KS_SYNTAX"), (2, "KS_SYNTAX")],
    );
    expect("echo \"open\nlet = 2\n", &[(1, "KS_SYNTAX")]);
}

const TAX: &str = "export fn round(n: float): int => rond(n)\nexport const RATE = 20\n";

#[test]
fn each_file_keeps_its_own_mistakes() {
    let project = Project::new(&[
        ("lib/tax.kscript", TAX),
        (
            "main.kscript",
            "import \"./lib/tax.kscript\" as tax\nlet price: int = \"a\"\nlet rate = tax.round(2.0)\necho rate * 2\necho totl\n",
        ),
    ]);
    let mut found = project.check("main.kscript");
    found.sort();
    let entry = |file: &str, line, code: &str| (file.to_owned(), line, code.to_owned());
    assert_eq!(
        found,
        [
            entry("main.kscript", 2, "KS_TYPE"),
            entry("main.kscript", 5, "KS_NAME"),
            entry("tax.kscript", 1, "KS_CALL"),
        ]
    );
    // An import that cannot be read, or whose text is broken, is one mistake.
    for (text, expected) in [
        ("export fn round(n: float: int => 1\n", "tax.kscript"),
        ("", "main.kscript"),
    ] {
        let path = project.0.join("lib/tax.kscript");
        fs::remove_file(&path).unwrap();
        if !text.is_empty() {
            fs::write(&path, text).unwrap();
        }
        let mut found = project.check("main.kscript");
        found.sort();
        let files: Vec<_> = found
            .iter()
            .map(|(file, line, _)| (&**file, *line))
            .collect();
        assert_eq!(files.len(), 3, "{found:?}");
        assert!(files.contains(&(expected, 1)), "{found:?}");
        assert!(files.contains(&("main.kscript", 2)));
        assert!(files.contains(&("main.kscript", 5)));
    }
}

#[test]
fn the_first_one_is_the_one_that_stops_the_compiler() {
    // The checker reads a type before the lines above it.
    let project = Project::new(&[(
        "main.kscript",
        "echo totl\nstruct P { a: Missing }\necho 1 + nope\n",
    )]);
    let report = project.json(&["check", "main.kscript", "--json"]);
    let all = report["diagnostics"].as_array().unwrap();
    assert_eq!(report["schemaVersion"], 1);
    assert!(report.get("more").is_none());
    assert_eq!(all.len(), 3);
    assert_eq!(all[0]["span"]["line"], 2);
    for mistake in all {
        assert!(mistake["help"].is_string() && mistake["file"].is_string());
        assert!(mistake.get("also").is_none());
    }
}

#[test]
fn every_command_that_compiles_lists_them() {
    let project = Project::new(&[
        ("main.kscript", "echo totl\nlet a: int = \"x\"\n"),
        (
            "main.test.kscript",
            "fn testA() { assert(totl == 1) }\nfn testB() {\n    let a: int = \"x\"\n    assert(a == 1)\n}\n",
        ),
    ]);
    let expected = project.check("main.kscript");
    assert_eq!(expected.len(), 2);
    for args in [
        &["run", "main.kscript"][..],
        &["build", "main.kscript", "--out", "app"],
        &["lock", "main.kscript"],
        &["main.kscript"],
        #[cfg(feature = "host")]
        &["serve", "main.kscript"],
    ] {
        let mut args = args.to_vec();
        args.push("--json");
        assert_eq!(listed(&project.json(&args)), expected, "{args:?}");
    }
    #[cfg(feature = "testing")]
    {
        let report = project.json(&["test", "main.test.kscript", "--json"]);
        let cases = report["result"]["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 2);
        assert_eq!(listed(&cases[0]).len(), 2, "{report}");
        assert_eq!(cases[0]["diagnostics"][0], cases[0]["diagnostic"]);
        assert!(cases[1].get("diagnostics").is_none());
        assert_eq!(cases[1]["passed"], false);
    }
}

#[test]
fn a_missing_lock_hides_no_mistake() {
    let project = Project::new(&[("main.kscript", "echo totl\nlet a: int = \"x\"\n")]);
    let report = project.json(&["run", "main.kscript", "--locked", "--json"]);
    let all = report["diagnostics"].as_array().unwrap();
    let codes: Vec<_> = all.iter().map(|e| &e["code"]).collect();
    assert_eq!(codes, ["KS_LOCK_MISSING", "KS_NAME", "KS_TYPE"]);
    assert!(all[0]["span"].is_null());
}

#[test]
fn a_long_list_is_cut_and_the_rest_is_counted() {
    let many = |n: usize| {
        (0..n)
            .map(|i| format!("echo nope{i}\n"))
            .collect::<String>()
    };
    let project = Project::new(&[("main.kscript", &many(70))]);
    let report = project.json(&["check", "main.kscript", "--json"]);
    assert_eq!(report["diagnostics"].as_array().unwrap().len(), 50);
    assert_eq!(report["more"], 20);

    let mut main = String::new();
    let mut files = vec![];
    for i in 0..6 {
        main += &format!("import \"./part{i}.kscript\" as part{i}\n");
        let part: String = (0..60)
            .map(|n| format!("export fn f{n}() => nope{n}\n"))
            .collect();
        files.push((format!("part{i}.kscript"), part));
    }
    let mut files: Vec<_> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    files.push(("main.kscript", &main));
    let project = Project::new(&files);
    let report = project.json(&["check", "main.kscript", "--json"]);
    assert_eq!(report["diagnostics"].as_array().unwrap().len(), 200);
    assert_eq!(report["more"], 160);
}

#[cfg(feature = "lsp")]
#[test]
fn a_correct_file_is_the_same_program_and_the_exit_code_stays() {
    let project = Project::new(&[
        (
            "lib/tax.kscript",
            "export fn double(n: int): int => n * 2\n",
        ),
        (
            "main.kscript",
            "import \"./lib/tax.kscript\" as tax\nlet Total = tax.double(21)\necho Total\n",
        ),
        ("bad.kscript", "echo a\necho b\n"),
    ]);
    let checked = project.json(&["check", "main.kscript", "--json"]);
    assert_eq!(checked["result"]["diagnostics"][0]["code"], "KS_NAMING");
    let first = project.run(&["emit-rust", "main.kscript"]);
    assert!(first.status.success());
    assert_eq!(
        first.stdout,
        project.run(&["emit-rust", "main.kscript"]).stdout
    );
    let ran = project.json(&["run", "main.kscript", "--json"]);
    assert_eq!(ran["result"]["output"], json!("42"));
    assert_eq!(
        project.run(&["check", "bad.kscript"]).status.code(),
        Some(1)
    );
}

#[cfg(feature = "lsp")]
#[test]
fn warnings_fail_a_check_only_when_asked() {
    let project = Project::new(&[
        ("main.kscript", "let Total = 1\necho Total\n"),
        ("clean.kscript", "echo 1\n"),
    ]);
    let checked = |file: &str, more: &[&str]| {
        let out = project.run(&[&["check", file], more, &["--json"]].concat());
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        (out.status.code(), report)
    };
    assert_eq!(checked("main.kscript", &[]).0, Some(0));
    // The same report, so that the log of a build names the warning.
    let (code, report) = checked("main.kscript", &["--warnings-as-errors"]);
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(report["result"]["diagnostics"][0]["code"], "KS_NAMING");
    assert_eq!(
        checked("clean.kscript", &["--warnings-as-errors"]).0,
        Some(0)
    );
    // Only `check` has the flag. To a script it is an option that it lacks.
    let ran = project.run(&["run", "clean.kscript", "--warnings-as-errors"]);
    assert_eq!(ran.status.code(), Some(2), "{ran:?}");
}

/// 1,000 functions of six lines. Every `step`-th one is wrong.
fn large(step: usize) -> String {
    let one = |n: usize| {
        let bad = if step > 0 && n.is_multiple_of(step) {
            "totl"
        } else {
            "1"
        };
        format!(
            "fn f{n}(a: int, b: int): int {{\n    let sum = a + b\n    if sum > 10 => return sum\n    let more = sum * 2 + {bad}\n    return more\n}}\n"
        )
    };
    (0..1000).map(one).collect()
}

/// Reading the whole program again for each mistake took 25 times as long.
#[test]
fn a_large_file_with_many_mistakes_takes_a_few_readings() {
    let project = Project::new(&[("one.kscript", &large(1000)), ("many.kscript", &large(20))]);
    let time = |file: &str, count: usize| {
        let runs = (0..3).map(|_| {
            let start = std::time::Instant::now();
            assert_eq!(project.check(file).len(), count);
            start.elapsed()
        });
        runs.min().unwrap()
    };
    let one = time("one.kscript", 1);
    let many = time("many.kscript", 50);
    assert!(many < one * 6, "{one:?} for one, {many:?} for fifty");
}

/// Looking for the statement of each one read the whole file again: 5,000 such
/// functions took 18 seconds, and 10 times as many took 100 times as long.
#[test]
fn thousands_of_mistakes_do_not_take_longer_and_longer() {
    let source = |count: usize| {
        let one = |n: usize| format!("fn f{n}(a: Gone{n}, b: Lost{n}): Away{n} {{ return a }}\n");
        (0..count).map(one).collect::<String>()
    };
    let project = Project::new(&[
        ("some.kscript", &source(300)),
        ("many.kscript", &source(3000)),
    ]);
    let time = |file: &str| {
        let start = std::time::Instant::now();
        let report = project.json(&["check", file]);
        assert_eq!(listed(&report).len(), 50);
        assert!(report["more"].as_u64().unwrap() > 0);
        start.elapsed()
    };
    let some = time("some.kscript").min(time("some.kscript"));
    let many = time("many.kscript").min(time("many.kscript"));
    assert!(many < some * 30, "{some:?} for 300, {many:?} for 3,000");
}

/// A script has room for so many variables. Every later line is over it too.
#[test]
fn a_file_that_is_too_large_says_so_once() {
    let mut source = String::from("let first = totl\n");
    source.extend((0..4200).map(|n| format!("let v{n} = {n}\n")));
    let found = one(&source);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0], (1, "KS_NAME".to_owned()));
    assert_eq!(found[1].1, "KS_LIMIT");
}

#[test]
fn a_later_line_is_doubted_only_when_it_shares_a_name() {
    // `total` failed, so nothing is said about it. `size` and `n` are known.
    expect(
        "let total = totl\nlet size = 2\ntotal.nothing()\nlet text: string = size\nfor n in [1] {\n    let b: bool = 2\n}\necho total.none\necho gone\n",
        &[
            (1, "KS_NAME"),
            (4, "KS_TYPE"),
            (6, "KS_TYPE"),
            (9, "KS_NAME"),
        ],
    );
    // A test for null that failed takes what depended on it along.
    expect(
        "let a: int? = 1\nif a == null or totl { throw Bad \"x\" }\necho a + 1\necho nope\n",
        &[(2, "KS_NAME"), (4, "KS_NAME")],
    );
}

#[test]
fn mistakes_with_bytes_are_listed_together() {
    expect(
        "let data = \"ab\"->toBytes()\nlet text: string = data\necho \"x\" + data\necho data->slice(\"a\")\nlet size: int = data.length\necho data->toJson()\necho size\n",
        &[
            (2, "KS_TYPE"),
            (3, "KS_TYPE"),
            (4, "KS_TYPE"),
            (6, "KS_METHOD"),
        ],
    );
}

#[test]
fn mistakes_in_doc_comments_are_told_by_every_build() {
    expect(
        "/// - nope: x\nexport fn f(a: int): int => a\n\n@see(gone)\nexport fn g(): int => 1\n",
        &[(1, "KS_DOC"), (4, "KS_DOC_LINK")],
    );
}

/// Each edit of a mistake as `from -> to`, and whether it is certain.
fn edits(source: &str) -> Vec<(String, String, bool)> {
    let report = Project::new(&[("main.kscript", source)]).json(&["check", "main.kscript"]);
    let all = report["diagnostics"].as_array().unwrap();
    all.iter()
        .filter(|mistake| mistake["edits"].is_array())
        .map(|mistake| {
            let edit = &mistake["edits"][0];
            let at = |key: &str| edit[key].as_u64().unwrap() as usize;
            (
                source[at("start")..at("end")].to_owned(),
                edit["text"].as_str().unwrap().to_owned(),
                mistake["certain"].as_bool().unwrap(),
            )
        })
        .collect()
}

#[test]
fn a_mistake_carries_the_edit_that_puts_it_right() {
    let edit = |from: &str, to: &str, certain| (from.to_owned(), to.to_owned(), certain);
    let user =
        "struct User { name: string, tags: list<int> }\nlet user = User(name: \"é\", tags: [1])\n";
    let source = format!(
        "{user}echo user.nam\necho user.name->toUpperCase()\necho user.tags->size()\necho usr\necho user.tags->sort()\necho len(user.name)\necho \"a\"->tirm()\necho nothing\n"
    );
    assert_eq!(
        edits(&source),
        [
            edit("nam", "name", false),
            edit("toUpperCase", "upper", true),
            edit("->size()", ".length", true),
            edit("usr", "user", false),
            edit("sort", "sortBy", false),
            edit("len(user.name)", "user.name.length", true),
            edit("tirm", "trim", false),
        ]
    );
    assert_eq!(
        edits("fn f(all: int[]) { echo all }\n"),
        [edit("int[]", "list<int>", true)]
    );
    // An arm that was left out has no value yet, so it is not certain.
    let open =
        "enum State { On, Off }\nlet state = State.On\necho match state {\n    State.On => 1\n}\n";
    let found = edits(open);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(!found[0].2 && found[0].1.contains("Off"), "{found:?}");
}

#[test]
fn words_from_other_languages_are_answered_with_ours() {
    for (source, from, to) in [
        ("print(\"a\")\n", "print", "echo"),
        ("console.log(\"a\")\n", "console.log", "echo"),
        ("function f() { return 1 }\n", "function", "fn"),
        ("func add(a: int) { return a }\n", "func", "fn"),
        ("def f() {}\n", "def", "fn"),
        ("var x = 1\nx++\n", "++", " += 1"),
        ("var x = 1\nx--\necho x\n", "--", " -= 1"),
        ("let x = nil\n", "nil", "null"),
        ("let x = None\n", "None", "null"),
        ("let x = undefined\n", "undefined", "null"),
        ("if true {} elif false {}\n", "elif", "else if"),
    ] {
        // A tool never writes these by itself: the place may want more.
        let expected = (from.to_owned(), to.to_owned(), false);
        assert_eq!(edits(source), [expected], "{source}");
    }
    // The same words stay names of the project's own.
    for source in [
        "fn print(text: string): string => text\necho print(\"a\")\n",
        "let nil = 1\necho nil\n",
        "let x = 1\necho x - -1\necho x--1\n",
    ] {
        assert_eq!(one(source), [], "{source}");
    }
}

#[cfg(feature = "lsp")]
mod fix {
    use super::*;

    impl Project {
        fn text(&self, file: &str) -> String {
            fs::read_to_string(self.0.join(file)).unwrap()
        }

        fn fix(&self, args: &[&str]) -> (Option<i32>, Value) {
            let out = self.run(&[&["check"], args, &["--fix", "--json"]].concat());
            let report = serde_json::from_slice(&out.stdout);
            (
                out.status.code(),
                report.unwrap_or_else(|_| panic!("{out:?}")),
            )
        }
    }

    #[test]
    fn what_is_certain_is_written_and_the_rest_is_reported() {
        let project = Project::new(&[
            (
                "main.kscript",
                "import \"./lib/a.kscript\" as a\r\nstruct U { tags: int[] }\r\nlet e = \"é\"\r\necho U(tags: [1]).tags->len() + len(e)\r\necho a.size([1])\r\n",
            ),
            (
                "lib/a.kscript",
                "export fn size(all: list<int>): int {\n    return all->size()\n}\n",
            ),
        ]);
        let (status, report) = project.fix(&["main.kscript"]);
        assert_eq!(status, Some(0), "{report}");
        // The type hid the calls, which a second round finds.
        assert_eq!(report["result"]["fixed"].as_array().unwrap().len(), 4);
        assert_eq!(
            project.text("main.kscript"),
            "import \"./lib/a.kscript\" as a\r\nstruct U { tags: list<int> }\r\nlet e = \"é\"\r\necho U(tags: [1]).tags.length + e.length\r\necho a.size([1])\r\n"
        );
        assert!(project.text("lib/a.kscript").contains("all.length"));
        assert!(project.check("main.kscript").is_empty());
        // Nothing is left to do.
        let (status, report) = project.fix(&["main.kscript"]);
        assert_eq!((status, &report["result"]["fixed"]), (Some(0), &json!([])));

        let source = "let total = 1\necho totl\necho \"a\"->tirm()\necho \"a\"->uppercase()\n";
        let project = Project::new(&[("main.kscript", source)]);
        let (status, report) = project.fix(&["main.kscript"]);
        assert_eq!(status, Some(1));
        assert_eq!(report["fixed"].as_array().unwrap().len(), 1);
        assert_eq!(
            listed(&report)
                .into_iter()
                .map(|(_, line, code)| (line, code))
                .collect::<Vec<_>>(),
            [(2, "KS_NAME".to_owned()), (3, "KS_METHOD".to_owned())]
        );
        assert_eq!(
            project.text("main.kscript"),
            source.replace("uppercase", "upper")
        );
    }

    #[test]
    fn only_files_of_the_project_are_changed() {
        let bad = "export fn f(all: int[]): int { return 1 }\n";
        let project = Project::new(&[
            (
                "app/kscript.json",
                "{\"name\":\"me/app\",\"version\":\"0.1.0\",\"main\":\"main.kscript\"}",
            ),
            (
                "app/main.kscript",
                "import \"../shared.kscript\" as s\necho s.f([1])\n",
            ),
            ("shared.kscript", bad),
        ]);
        let (status, report) = project.fix(&["app/main.kscript"]);
        assert_eq!(status, Some(1), "{report}");
        assert_eq!(project.text("shared.kscript"), bad);
        // Released code is not changed.
        let project = Project::new(&[("main.kscript", bad)]);
        let (status, report) = project.fix(&["main.kscript", "--env", "prod"]);
        assert_eq!(status, Some(3));
        assert_eq!(report["diagnostics"][0]["code"], "KS_TOOL_ENVIRONMENT");
        assert_eq!(project.text("main.kscript"), bad);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_and_a_locked_file_are_left_as_they_are() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let bad = "echo \"a\"->uppercase()\n";
        let project = Project::new(&[("real/other.kscript", bad), ("main.kscript", bad)]);
        fs::set_permissions(
            project.0.join("main.kscript"),
            fs::Permissions::from_mode(0o444),
        )
        .unwrap();
        assert_eq!(project.fix(&["main.kscript"]).0, Some(1));
        assert_eq!(project.text("main.kscript"), bad);
        symlink("real/other.kscript", project.0.join("link.kscript")).unwrap();
        // What a link leads to can be any file.
        let (status, report) = project.fix(&["link.kscript"]);
        assert_eq!(status, Some(2));
        assert_eq!(report["diagnostics"][0]["code"], "KS_INPUT");
        assert_eq!(project.text("real/other.kscript"), bad);
        assert!(project.0.join("link.kscript").is_symlink());
    }

    /// The compiler offers these too, but a person has to look at them.
    #[test]
    fn a_change_that_could_mean_something_else_is_left_to_the_person() {
        let track = "struct Track { length: int }\nlet t = Track(length: 300)\necho len(t)\n";
        for source in [
            "echo \"a/\"->strip(\"/\")\n",
            "let n = 5\necho n->str(2)\n",
            "echo \"a\"->length(\n// Why\n)\n",
            "let a = \"a\"\necho len(/* why */ a)\n",
            track,
        ] {
            let project = Project::new(&[("main.kscript", source)]);
            let (status, report) = project.fix(&["main.kscript"]);
            assert_eq!(
                (status, &report["fixed"]),
                (Some(1), &json!([])),
                "{report}"
            );
            assert_eq!(project.text("main.kscript"), source);
        }
    }
}

#[cfg(not(feature = "lsp"))]
#[test]
fn the_small_command_leaves_the_source_alone() {
    let source = "echo \"a\"->uppercase()\n";
    let project = Project::new(&[("main.kscript", source)]);
    let report = project.json(&["check", "main.kscript", "--fix"]);
    assert_eq!(report["diagnostics"][0]["code"], "KS_FIX_UNAVAILABLE");
    let left = fs::read_to_string(project.0.join("main.kscript")).unwrap();
    assert_eq!(left, source);
}

// Warnings are the developer command's. This one lists mistakes, and says so
// where a warning was to fail the check, so nothing passes that should not.
#[cfg(not(feature = "lsp"))]
#[test]
fn the_small_command_never_passes_where_a_warning_was_to_fail() {
    let source = "let unused = 1\necho \"a\"\n";
    let project = Project::new(&[("main.kscript", source)]);
    let report = project.json(&["check", "main.kscript"]);
    assert_eq!(report["result"]["diagnostics"], json!([]), "{report}");
    let report = project.json(&["check", "main.kscript", "--warnings-as-errors"]);
    assert_eq!(report["diagnostics"][0]["code"], "KS_LINT_UNAVAILABLE");
    let manifest = r#"{"schemaVersion":1,"main":"main.kscript","check":{"KS_UNUSED":"error"}}"#;
    let project = Project::new(&[("main.kscript", source), ("kscript.json", manifest)]);
    let report = project.json(&["check", "main.kscript"]);
    assert_eq!(report["diagnostics"][0]["code"], "KS_LINT_UNAVAILABLE");
}

// Every build says what a response leaves out, the small command too, and only
// a comment on the line takes that away.
#[test]
fn every_build_says_what_is_left_out_of_a_response() {
    let orm = "export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }\n\
        export interface Model { table: string }\n\
        export fn block(name: string, table: string = \"t\", exposed: bool = false): Model => {table: table}\n\
        export fn field(self: Model, name: string, type: FieldType): Model => self\n";
    let routes = "export interface State { url: string, path: string }\n\
        export fn block(url: string): State => {url: url, path: \"\"}\n\
        export fn get(self: State, path: string): State => {url: self.url, path: path}\n\
        export fn matches(self: State): bool => self.url == self.path\n\
        export fn handle(self: State, value: any): string => value->toJson()\n\
        export fn finish(self: State): string => \"miss\"\n";
    let codes = |comment: &str| {
        let source = format!(
            "import './orm.kscript' as orm\nimport './routes.kscript' as routes\n\
             orm Book {{ id: int }}\norm Shelf(exposed) {{ id: int, book: Book }}\n\
             fn show(): Shelf => {{id: 5, book: {{id: 1}}}}\n\
             fn serve(): string {{\n    return routes(\"/a\") {{\n{comment}        get(\"/a\", show)\n    }}\n}}\n\
             echo serve()\n"
        );
        let project = Project::new(&[
            ("orm.kscript", orm),
            ("routes.kscript", routes),
            ("main.kscript", &source),
        ]);
        let report = project.json(&["check", "main.kscript"]);
        let found = report["result"]["diagnostics"]
            .as_array()
            .expect("a result");
        found
            .iter()
            .filter(|note| note["code"] == "KS_SKIPPED")
            .count()
    };
    assert_eq!(codes(""), 1);
    let allowed = "        // kscript: allow KS_SKIPPED the shelf shows no book\n";
    assert_eq!(codes(allowed), 0);
}
