//! What `kscript check` warns about and how a project sets it.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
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
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ks-lint-{}-{number}", std::process::id());
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        for (name, text) in files {
            project.write(name, text);
        }
        project
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn run(&self, args: &[&str]) -> (Option<i32>, Value) {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .env_remove("KSCRIPT_ENV")
            .current_dir(&self.0)
            .args(args)
            .arg("--json")
            .output()
            .unwrap();
        let report = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{out:?}"));
        (out.status.code(), report)
    }

    /// The line, the code and the severity of each warning.
    fn warnings(&self, file: &str) -> Vec<(u64, String, String)> {
        let (_, report) = self.run(&["check", file]);
        let found = report["result"]["diagnostics"].as_array();
        let found = found.unwrap_or_else(|| panic!("{report}"));
        found
            .iter()
            .map(|w| {
                (
                    w["span"]["line"].as_u64().unwrap(),
                    w["code"].as_str().unwrap().to_owned(),
                    w["severity"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    fn codes(&self, file: &str) -> Vec<(u64, String)> {
        let found = self.warnings(file).into_iter();
        found.map(|(line, code, _)| (line, code)).collect()
    }
}

fn expect(found: &[(u64, String)], wanted: &[(u64, &str)]) {
    let found: Vec<_> = found.iter().map(|(line, code)| (*line, &**code)).collect();
    assert_eq!(found, wanted);
}

#[cfg(feature = "lsp")]
const HELPERS: &str = "export fn twice(n: int): int => n * 2\n";
#[cfg(feature = "lsp")]
const OTHERS: &str = "export fn more(n: int): int => n\nexport fn less(n: int): int => n\n";

#[cfg(feature = "lsp")]
#[test]
fn what_nothing_uses_is_warned_about() {
    let main = r#"import "./helpers.kscript" as helpers
import "./others.kscript" { more, less }

fn alone(n: int): int => n
fn half(n: int, extra: int, _later: int): int => n
fn run(total: int) {
    let kept = 1
    let lost = 2
    var count = 0
    count += 1
    for i in 0..total {
        echo kept
    }
}
run(half(less(1), 2, 3))
let spare = 3
"#;
    let project = Project::new(&[
        ("main.kscript", main),
        ("helpers.kscript", HELPERS),
        ("others.kscript", OTHERS),
    ]);
    expect(
        &project.codes("main.kscript"),
        &[
            (1, "KS_UNUSED"),
            (2, "KS_UNUSED"),
            (4, "KS_UNUSED"),
            (5, "KS_UNUSED"),
            (8, "KS_UNUSED"),
            (9, "KS_UNUSED"),
            (11, "KS_UNUSED"),
            (16, "KS_UNUSED"),
        ],
    );
}

#[cfg(feature = "lsp")]
#[test]
fn a_name_that_something_can_use_stays_quiet() {
    let main = r#"import "./helpers.kscript" as helpers
import "./others.kscript" as others

export fn offered(unused: int): int => 1
fn main(name: string) {
    echo "hello {name}"
}
fn double(n: int, index: int): int => n * 2
fn pick(rows: list<int>): list<int> {
    let by = 3
    let total = rows->map(fn(x) => helpers.twice(x) + by)
    return total
}
let doubled = double
echo pick([doubled(1, 0)])
let first = others.more(1)
echo "{first}"
let _ignored = 2
for _ in 0..2 {
    echo 1
}
"#;
    let tests = "fn testAdds() {\n    assert(1 == 1)\n}\nfn helper() {}\n";
    let project = Project::new(&[
        ("main.kscript", main),
        ("sums.test.kscript", tests),
        ("helpers.kscript", HELPERS),
        ("others.kscript", OTHERS),
    ]);
    expect(&project.codes("main.kscript"), &[]);
    // `kscript test` calls a case by its name, and nothing else in the file.
    expect(&project.codes("sums.test.kscript"), &[(4, "KS_UNUSED")]);
}

#[cfg(feature = "lsp")]
#[test]
fn code_that_never_runs_and_answers_that_are_dropped_are_warned_about() {
    let main = r#"fn name(): string => "Ada"
fn run(total: int): int {
    for i in 0..total {
        i < total
    }
    echo name
    echo "hi {name}"
    return total
    echo total
}
echo run(2)
"#;
    let project = Project::new(&[("main.kscript", main)]);
    expect(
        &project.codes("main.kscript"),
        &[
            (4, "KS_DROPPED"),
            (6, "KS_NOT_CALLED"),
            (7, "KS_NOT_CALLED"),
            (9, "KS_DEAD_CODE"),
        ],
    );
}

/// A library can find the blocks of a program, such as its models and its
/// queues, so a file that has one counts by being imported.
#[test]
fn an_import_of_a_file_with_blocks_is_not_unused() {
    let library = json!({
        "schemaVersion":1,"name":"acme/cards","version":"1.0.0","kind":"library",
        "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}
    });
    let cards = "export interface Card { name: string }\nexport fn block(name: string): Card => {name: name}\n";
    let app = json!({"schemaVersion":1,"dependencies":{"acme/cards":{"path":"cards"}}});
    let main = r#"import "./exported.kscript" as exported
import "./through.kscript" as through
import "./named.kscript" { helper }
import "acme/cards" as card
card lonely {}
export card shown {}
"#;
    let block = |line: &str| format!("import \"acme/cards\" as card\n{line}\n");
    let project = Project::new(&[
        ("main.kscript", main),
        ("kscript.json", &app.to_string()),
        ("cards/kscript.json", &library.to_string()),
        ("cards/index.kscript", cards),
        ("exported.kscript", &block("export card big {}")),
        ("through.kscript", "import \"./deep.kscript\" as deep\n"),
        ("deep.kscript", &block("export card far {}")),
        (
            "named.kscript",
            &block("export card near {}\nexport fn helper(): int => 1"),
        ),
    ]);
    expect(&project.codes("main.kscript"), &[]);
    // `--fix` is part of a build with the editor's tools.
    #[cfg(feature = "lsp")]
    {
        let (code, report) = project.run(&["check", "main.kscript", "--fix"]);
        assert_eq!(code, Some(0), "{report}");
        assert_eq!(project.read("main.kscript"), main);
    }
}

/// A block that a library finds is made again by a function at the end of the
/// file, which has the span of the block. Each binding keeps its own scope.
#[cfg(all(feature = "host", feature = "ide"))]
#[test]
fn a_function_after_a_found_block_keeps_its_own_scope() {
    let library = |name: &str, dependencies: Value| {
        json!({
            "schemaVersion":1,"name":name,"version":"1.0.0","kind":"library",
            "exports":{".":"index.kscript"},"capabilities":[],"dependencies":dependencies
        })
        .to_string()
    };
    let app = json!({"schemaVersion":1,"dependencies":{
        "acme/cards":{"path":"cards"},"acme/deck":{"path":"deck"}
    }});
    let main = r#"import "acme/cards" as card
import "acme/deck" as deck
card small {}

fn first(): int {
    let total = 1
    return 2
}
let total = 3
echo total
echo first()
echo deck.found()
"#;
    let project = Project::new(&[
        ("main.kscript", main),
        ("kscript.json", &app.to_string()),
        ("cards/kscript.json", &library("acme/cards", json!({}))),
        (
            "cards/index.kscript",
            "export interface Card { name: string }\nexport fn block(name: string): Card => {name: name}\n",
        ),
        (
            "deck/kscript.json",
            &library("acme/deck", json!({"acme/cards":{"shared":true}})),
        ),
        (
            "deck/index.kscript",
            "import \"acme/cards\" as cards\nfn models(): list<map> => projectBlocks(\"acme/cards\")\nexport fn found(): int => models().length\n",
        ),
    ]);
    expect(&project.codes("main.kscript"), &[(6, "KS_UNUSED")]);
}

/// The warning is at the `else` of the code, not at the word in a comment.
#[cfg(feature = "lsp")]
#[test]
fn an_else_that_a_doc_comment_mentions_is_not_the_one_warned_about() {
    let main = "fn sign(x: int): int {\n    if x > 0 {\n        /// or else nothing\n        return 1\n    } else {\n        return 2\n    }\n}\necho sign(1)\n";
    let manifest = json!({"schemaVersion":1,"check":{"standard":"strict"}});
    let project = Project::new(&[
        ("main.kscript", main),
        ("kscript.json", &manifest.to_string()),
    ]);
    expect(&project.codes("main.kscript"), &[(5, "KS_ELSE_RETURN")]);
}

#[cfg(feature = "lsp")]
#[test]
fn check_fix_takes_unused_imports_out_and_nothing_else() {
    let main = "import \"./helpers.kscript\" as helpers\nimport \"./others.kscript\" { more }\nlet spare = 1\necho 2\n";
    let project = Project::new(&[
        ("main.kscript", main),
        ("helpers.kscript", HELPERS),
        ("others.kscript", OTHERS),
    ]);
    let (code, report) = project.run(&["check", "main.kscript", "--fix"]);
    assert_eq!(code, Some(0), "{report}");
    assert_eq!(report["result"]["fixed"].as_array().unwrap().len(), 2);
    assert_eq!(project.read("main.kscript"), "let spare = 1\necho 2\n");
    expect(&project.codes("main.kscript"), &[(1, "KS_UNUSED")]);
}

#[cfg(feature = "lsp")]
#[test]
fn a_comment_allows_a_warning_on_the_next_line_only() {
    let main = "// kscript: allow KS_UNUSED the host reads it\nlet first = 1\nlet second = 2\n// kscript: allow KS_NAMING, KS_UNUSED\nlet Third = 3\n// kscript: allow KS_NAMING\necho 1\n";
    let project = Project::new(&[("main.kscript", main)]);
    // The last one allows what nothing says.
    expect(
        &project.codes("main.kscript"),
        &[(3, "KS_UNUSED"), (6, "KS_ALLOW")],
    );
}

#[cfg(feature = "lsp")]
#[test]
fn kscript_json_sets_the_level_of_a_warning() {
    let main = "fn f(a: int): int {\n    if a > 0 {\n        return 1\n    } else {\n        return 2\n    }\n}\nlet spare = f(1)\nlet Total = 2\necho Total\n";
    let project = Project::new(&[("main.kscript", main)]);
    expect(
        &project.codes("main.kscript"),
        &[(9, "KS_NAMING"), (8, "KS_UNUSED")],
    );
    project.write(
        "kscript.json",
        r#"{"schemaVersion":1,"check":{"standard":"strict","KS_UNUSED":"error","KS_NAMING":"off"}}"#,
    );
    let found = project.warnings("main.kscript");
    let found: Vec<_> = found
        .iter()
        .map(|(line, code, severity)| (*line, &**code, &**severity))
        .collect();
    assert_eq!(
        found,
        [(4, "KS_ELSE_RETURN", "warning"), (8, "KS_UNUSED", "error")]
    );
    // An error of a rule stops a build without the flag.
    assert_eq!(project.run(&["check", "main.kscript"]).0, Some(1));
    let (code, report) = project.run(&["check", "main.kscript", "--print-config"]);
    assert_eq!(code, Some(0), "{report}");
    let config = &report["result"]["config"];
    assert_eq!(config["standard"], "strict");
    assert_eq!(
        config["rules"]["KS_UNUSED"],
        json!({"level":"error","from":"kscript.json"})
    );
    assert_eq!(
        config["rules"]["KS_DROPPED"],
        json!({"level":"warning","from":"strict"})
    );
}

#[test]
fn a_compile_error_and_a_guard_of_secrets_cannot_be_switched_off() {
    let project = Project::new(&[("main.kscript", "echo 1\n")]);
    for check in [
        json!({"KS_TYPE":"off"}),
        json!({"KS_SKIPPED":"off"}),
        json!({"KS_UNUSED":"quiet"}),
        json!({"standard":"loose"}),
        json!({"standard":1}),
    ] {
        let manifest = json!({"schemaVersion":1,"check":check});
        project.write("kscript.json", &manifest.to_string());
        let (code, report) = project.run(&["check", "main.kscript"]);
        assert_ne!(code, Some(0), "{report}");
        assert_eq!(report["diagnostics"][0]["code"], "KS_MANIFEST", "{report}");
    }
}

#[cfg(feature = "lsp")]
#[test]
fn a_package_offers_a_standard_as_data() {
    let library = json!({
        "schemaVersion":1,"name":"acme/rules","version":"1.0.0","kind":"library",
        "exports":{".":"src/index.kscript"},"capabilities":[],"dependencies":{},
        "check":{"standard":"strict","KS_NAMING":"off"}
    });
    let app = json!({
        "schemaVersion":1,"dependencies":{"acme/rules":{"path":"rules"}},
        "check":{"standard":"acme/rules"}
    });
    let project = Project::new(&[
        ("main.kscript", "let Total = 1\necho Total\n"),
        ("kscript.json", &app.to_string()),
        ("rules/kscript.json", &library.to_string()),
        ("rules/src/index.kscript", "export fn one(): int => 1\n"),
    ]);
    expect(&project.codes("main.kscript"), &[]);
    let (_, report) = project.run(&["check", "main.kscript", "--print-config"]);
    assert_eq!(
        report["result"]["config"]["rules"]["KS_NAMING"],
        json!({"level":"off","from":"acme/rules"})
    );
    // A standard that no dependency gives is a mistake.
    let manifest = json!({"schemaVersion":1,"check":{"standard":"acme/absent"}});
    project.write("kscript.json", &manifest.to_string());
    let (code, report) = project.run(&["check", "main.kscript"]);
    assert_ne!(code, Some(0));
    assert_eq!(report["diagnostics"][0]["code"], "KS_MANIFEST", "{report}");
}

#[test]
fn a_change_of_the_levels_leaves_the_lock_as_it_is() {
    let library = json!({
        "schemaVersion":1,"name":"acme/math","version":"1.0.0","kind":"library",
        "exports":{".":"src/index.kscript"},"capabilities":[],"dependencies":{}
    });
    let mut app = json!({"schemaVersion":1,"dependencies":{"acme/math":{"path":"math"}}});
    let main = "import \"acme/math\" as math\necho math.one()\n";
    let project = Project::new(&[
        ("main.kscript", main),
        ("kscript.json", &app.to_string()),
        ("math/kscript.json", &library.to_string()),
        ("math/src/index.kscript", "export fn one(): int => 1\n"),
    ]);
    assert_eq!(project.run(&["lock", "main.kscript"]).0, Some(0));
    let lock = project.read("kscript.lock");
    app["check"] = json!({"standard":"strict"});
    project.write("kscript.json", &app.to_string());
    let (code, report) = project.run(&["check", "main.kscript", "--locked"]);
    assert_eq!(code, Some(0), "{report}");
    assert_eq!(project.read("kscript.lock"), lock);
}

/// Parity row 17-007.
#[cfg(feature = "lsp")]
#[test]
fn text_and_comments_that_do_not_do_what_they_look_like_are_warned_about() {
    let project = Project::new(&[(
        "main.kscript",
        "let name = 1\n\
         let count = 2\n\
         echo 'Hi {name}'\n\
         let a = count // 60\n\
         let b = count // name\n\
         echo \"Hi {name} {a} {b}\"\n\
         echo '{id} and { name: 1 }'\n\
         echo count // 2\n\
         let c = count // the number of them\n\
         let d = count    // 2\n\
         echo c + d\n\
         // 60\n\
         echo '\\\\begin{name} and \\\\textbf{count}'\n",
    )]);
    expect(
        &project.codes("main.kscript"),
        &[
            (3, "KS_PLAIN_BRACES"),
            (4, "KS_COMMENT_DIVIDE"),
            (5, "KS_COMMENT_DIVIDE"),
        ],
    );
}

/// Parity rows 14-099, 14-101 and 15-105.
#[cfg(feature = "lsp")]
#[test]
fn a_folder_is_checked_with_the_files_that_nothing_imports() {
    let project = Project::new(&[
        (
            "main.kscript",
            "import \"./lib/a.kscript\" { one }\necho one()\n",
        ),
        ("lib/a.kscript", "export fn one(): int => 1\n"),
        ("lib/unused.kscript", "echo nope\n"),
        ("lib/x.test.kscript", "fn testX() => assert(1 == bad)\n"),
        // Neither a hidden folder nor another project is part of this one.
        (".cache/h.kscript", "echo hidden\n"),
        ("other/kscript.json", "{\"schemaVersion\":1}"),
        ("other/o.kscript", "echo other\n"),
    ]);
    let found = |words: &[&str]| {
        let (code, report) = project.run(words);
        let list = report["diagnostics"].as_array();
        let list = list.or_else(|| report["result"]["diagnostics"].as_array());
        let found: Vec<String> = list
            .unwrap_or_else(|| panic!("{report}"))
            .iter()
            .map(|one| one["message"].as_str().unwrap().to_owned())
            .collect();
        (code, found, report)
    };
    let (code, messages, _) = found(&["check", "."]);
    assert_eq!(code, Some(1));
    assert_eq!(messages, ["Unknown name nope", "Unknown name bad"]);
    // Several files can be named, and a program covers what it imports.
    let (code, messages, _) = found(&["check", "lib/a.kscript", "lib/unused.kscript"]);
    assert_eq!(
        (code, messages),
        (Some(1), vec!["Unknown name nope".to_owned()])
    );
    project.write(
        "lib/unused.kscript",
        "import \"./a.kscript\" { one }\necho 1\n",
    );
    project.write("lib/x.test.kscript", "fn testX() => assert(1 == 1)\n");
    let (code, _, report) = found(&["check", "."]);
    assert_eq!(code, Some(0), "{report}");
    assert_eq!(report["result"]["files"], 4);
    // A file that nothing imports is warned about, and fixed, like any other.
    let (code, _, _) = found(&["check", ".", "--warnings-as-errors"]);
    assert_eq!(code, Some(1));
    // Only the developer CLI writes to files.
    if !cfg!(feature = "lsp") {
        return;
    }
    let (code, messages, report) = found(&["check", ".", "--fix"]);
    assert_eq!((code, messages.len()), (Some(0), 0), "{report}");
    assert_eq!(project.read("lib/unused.kscript"), "echo 1\n");
}

#[cfg(feature = "lsp")]
#[test]
fn a_drawing_that_define_refuses_is_warned_about() {
    let library = "export interface Mask { kind: string }\nexport fn define(kind: string, layout: string, symbols: map? = null): Mask => {kind: kind}\nexport fn docblock(source: string): string => source";
    let project = Project::new(&[
        (
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"kscript/mask":{"path":"mask"}}}"#,
        ),
        (
            "mask/kscript.json",
            r#"{"schemaVersion":1,"name":"kscript/mask","kind":"library","version":"1.0.0","exports":{".":"index.kscript"},"dependencies":{},"capabilities":[]}"#,
        ),
        ("mask/index.kscript", library),
        (
            "main.kscript",
            "import \"kscript/mask\" as mask\nlet d = \"x#x\"\necho mask.define(\"a\", d, {x: 1, y: 2}).kind\necho mask.define(\"b\", \"  \").kind\necho mask.define(\"c\", d, {\"#\": 1}).kind\n",
        ),
    ]);
    project.run(&["lock", "main.kscript"]);
    let found = project.warnings("main.kscript");
    let lines: Vec<_> = found
        .iter()
        .filter(|(_, code, _)| code == "KS_MASK")
        .map(|(line, ..)| *line)
        .collect();
    assert_eq!(lines, [3, 4], "{found:?}");
}

/// Parity rows 14-144 and 17-005.
#[cfg(feature = "lsp")]
#[test]
fn the_strict_standard_warns_of_an_error_nothing_catches() {
    let source = "fn fail() => throw 'no'\nfn through() => fail()\nfn safe(): int => fail() catch => 1\nthrough()\nlet a = fail() catch => 2\ntry { through() } catch { echo 'y' }\necho safe() + a\n";
    let strict = r#"{"schemaVersion":1,"check":{"standard":"strict"}}"#;
    let project = Project::new(&[("main.kscript", source), ("kscript.json", strict)]);
    let found: Vec<_> = project
        .codes("main.kscript")
        .into_iter()
        .filter(|(_, code)| code == "KS_UNCAUGHT")
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, 4);
    let project = Project::new(&[("main.kscript", source)]);
    assert!(
        project
            .codes("main.kscript")
            .iter()
            .all(|(_, code)| code != "KS_UNCAUGHT")
    );
}

/// Also through imports, with the errors that can come out by name.
#[cfg(feature = "lsp")]
#[test]
fn the_strict_standard_follows_imports_and_names_the_errors() {
    let lib = "export error Stock { left: int }\nexport error Payment { code: string }\n\
        fn pay() => throw Payment \"no\" { code: \"x\" }\n\
        export fn order(n: int) {\n    if n == 0 { throw Stock \"none\" { left: 0 } }\n    pay()\n}\n\
        export fn quiet(): int {\n    try { pay() } catch { return 0 }\n    return 1\n}\n";
    let source = "import \"./lib.kscript\" as lib { order }\n\
        lib.order(1)\norder(2)\necho lib.quiet()\nfn mine() => lib.order(3)\nmine()\n\
        try { lib.order(4) } catch { echo \"no\" }\n";
    let strict = r#"{"schemaVersion":1,"check":{"standard":"strict"}}"#;
    let project = Project::new(&[
        ("main.kscript", source),
        ("lib.kscript", lib),
        ("kscript.json", strict),
    ]);
    let (_, report) = project.run(&["check", "main.kscript"]);
    let all = report["result"]["diagnostics"]
        .as_array()
        .expect("a result");
    let found: Vec<_> = all
        .iter()
        .filter(|w| w["code"] == "KS_UNCAUGHT")
        .map(|w| {
            let line = w["span"]["line"].as_u64().unwrap();
            (line, w["message"].as_str().unwrap().to_owned())
        })
        .collect();
    let said = |name: &str| format!("{name} can throw Payment, Stock, and nothing here catches it");
    assert_eq!(
        found,
        [(2, said("order")), (3, said("order")), (6, said("mine"))]
    );
}

// The search once went over every function again for each error that moved, so
// a long ring of calls took minutes.
#[cfg(feature = "lsp")]
#[test]
fn a_long_ring_of_calls_is_checked_in_time() {
    let count = 1500;
    let mut source: String = (0..count)
        .map(|i| {
            let next = (i + 1) % count;
            format!("error E{i} {{ n: int }}\nfn f{i}(n: int) {{\n    if n == 0 {{ throw E{i} \"x\" {{ n: n }} }}\n    f{next}(n - 1)\n}}\n")
        })
        .collect();
    source.push_str("f0(1)\n");
    let strict = r#"{"schemaVersion":1,"check":{"standard":"strict"}}"#;
    let project = Project::new(&[("main.kscript", &source), ("kscript.json", strict)]);
    let started = std::time::Instant::now();
    let (_, report) = project.run(&["check", "main.kscript"]);
    let took = started.elapsed();
    let found = report["result"]["diagnostics"]
        .as_array()
        .expect("a result");
    let uncaught = found
        .iter()
        .find(|w| w["code"] == "KS_UNCAUGHT")
        .expect("a warning");
    let named = uncaught["throws"].as_array().unwrap().len();
    assert_eq!(named, 20);
    let message = uncaught["message"].as_str().unwrap();
    assert!(message.contains(" and more, and nothing"), "{message}");
    assert!(took.as_secs() < 30, "{took:?}");
}

/// Parity row 03-099.
#[cfg(feature = "lsp")]
#[test]
fn a_broken_json_block_is_warned_about() {
    let project = Project::new(&[(
        "main.kscript",
        "let good = ```json\n{\"a\": [1, 2]}\n```\nlet bad = ```json\n{\"a\": 1,}\n```\necho good->parseJson()\necho bad->parseJson()\n",
    )]);
    expect(&project.codes("main.kscript"), &[(4, "KS_BAD_JSON")]);
}

/// Parity row 17-003.
#[cfg(feature = "lsp")]
#[test]
fn a_changed_record_that_nothing_reads_is_warned_about() {
    let source = "struct Popped {\n    stack: Stack\n    value: int\n}\nstruct Stack {\n    items: list<int>\n    fn pop(): Popped => Popped(stack: Stack(items: this.items->slice(1)), value: this.items[0])\n}\nvar a = Stack(items: [1, 2])\nlet first = a->pop()\necho first.value\nvar b = Stack(items: [1, 2])\nlet second = b->pop()\nb = second.stack\necho second.value\n";
    let project = Project::new(&[("main.kscript", source)]);
    let found: Vec<_> = project
        .codes("main.kscript")
        .into_iter()
        .filter(|(_, code)| code == "KS_KEPT_OLD")
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, 10);
}

#[cfg(feature = "lsp")]
const LOG: &str = r#"{"schemaVersion":1,"name":"team/log","kind":"library","version":"1.0.0","exports":{".":"src/index.kscript"}}"#;
#[cfg(feature = "lsp")]
const LOG_SOURCE: &str =
    "export fn loud(text: string): string => text\nexport fn quiet(text: string): string => text\n";
#[cfg(feature = "lsp")]
const HOUSE: &str = r#"{"schemaVersion":1,"name":"team/house","kind":"library","version":"1.0.0","exports":{".":"src/index.kscript"},"check":{"ban":{"team/log.loud":"Use quiet"}}}"#;

#[cfg(feature = "lsp")]
fn house(check: &str) -> Project {
    let app = [
        r#"{"schemaVersion":1,"dependencies":{"team/log":{"path":"log"},"team/house":{"path":"house"}},"check":"#,
        check,
        "}",
    ]
    .concat();
    let project = Project::new(&[
        ("kscript.json", &app),
        ("log/kscript.json", LOG),
        ("log/src/index.kscript", LOG_SOURCE),
        ("house/kscript.json", HOUSE),
        ("house/src/index.kscript", "export fn none(): int => 0\n"),
        (
            "main.kscript",
            "import \"team/log\" as log\nimport \"./part.kscript\" as part\necho log.loud(\"a\")\necho log.quiet(\"b\")\n// kscript: allow KS_BANNED the last one\necho log.loud(\"c\")\necho part.shout()\n",
        ),
        (
            "part.kscript",
            "import \"team/log\" { loud }\nexport fn shout(): string => loud(\"d\")\n",
        ),
    ]);
    let (status, report) = project.run(&["lock", "main.kscript"]);
    assert_eq!(status, Some(0), "{report}");
    project
}

#[cfg(feature = "lsp")]
#[test]
fn a_ban_is_reported_in_every_file_of_the_application() {
    let project = house(r#"{"ban":{"team/log.loud":"Use quiet"}}"#);
    let (status, report) = project.run(&["check", "main.kscript"]);
    assert_eq!(status, Some(0), "{report}");
    let found: Vec<_> = report["result"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["code"] == "KS_BANNED")
        .map(|w| {
            assert_eq!(w["message"], "team/log.loud is banned here: Use quiet");
            let file = w["file"]
                .as_str()
                .unwrap()
                .rsplit(['/', '\\'])
                .next()
                .unwrap();
            (file.to_owned(), w["span"]["line"].as_u64().unwrap())
        })
        .collect();
    assert_eq!(
        found,
        [
            ("main.kscript".to_owned(), 3),
            ("part.kscript".to_owned(), 2)
        ]
    );
}

#[cfg(feature = "lsp")]
#[test]
fn a_standard_of_a_package_bans_and_the_project_only_adds() {
    let project =
        house(r#"{"standard":"team/house","ban":{"team/log":"No logs","team/log.loud":"Mine"}}"#);
    let (_, report) = project.run(&["check", "main.kscript", "--print-config"]);
    let ban = &report["result"]["config"]["ban"];
    assert_eq!(ban["team/log.loud"], "Use quiet", "{report}");
    assert_eq!(ban["team/log"], "No logs", "{report}");
    let banned = |w: &(u64, String)| w.1 == "KS_BANNED";
    let found: Vec<_> = project
        .codes("main.kscript")
        .into_iter()
        .filter(banned)
        .collect();
    assert_eq!(found.iter().map(|w| w.0).collect::<Vec<_>>(), [1, 3, 1, 2]);
    // A standard cannot switch the project's own bans off.
    let project = house(r#"{"standard":"team/house","ban":{"team/log.quiet":"No"}}"#);
    let house_off = HOUSE.replace(r#""check":{"#, r#""check":{"KS_BANNED":"off","#);
    project.write("house/kscript.json", &house_off);
    let (status, report) = project.run(&["lock", "main.kscript"]);
    assert_eq!(status, Some(0), "{report}");
    let found = project.codes("main.kscript");
    assert!(found.contains(&(4, "KS_BANNED".to_owned())), "{found:?}");
    // An error fails the check, like any warning.
    let project = house(r#"{"standard":"team/house","KS_BANNED":"error"}"#);
    let (status, report) = project.run(&["check", "main.kscript"]);
    assert_eq!(status, Some(1), "{report}");
}

#[test]
fn a_ban_list_is_names_and_reasons() {
    for bad in [
        r#"[]"#,
        r#"{"log":"why"}"#,
        r#"{"team/log.":"why"}"#,
        r#"{"team/log.a.b":"why"}"#,
        r#"{"./part.kscript":"why"}"#,
        r#"{"team/log":""}"#,
        r#"{"team/log":1}"#,
    ] {
        let manifest = [r#"{"schemaVersion":1,"check":{"ban":"#, bad, "}}"].concat();
        let project = Project::new(&[("kscript.json", &manifest), ("main.kscript", "echo 1\n")]);
        let (status, report) = project.run(&["check", "main.kscript"]);
        assert_ne!(status, Some(0), "{bad} {report}");
        assert!(report.to_string().contains("KS_MANIFEST"), "{bad} {report}");
    }
}

/// What `check` says of one text block: the codes it warns with.
#[cfg(feature = "lsp")]
fn of_block(label: &str, body: &str) -> Vec<(u64, String)> {
    let source = format!("let text = ```{label}\n{body}\n```\necho text\n");
    Project::new(&[("main.kscript", &source)]).codes("main.kscript")
}

#[cfg(feature = "lsp")]
#[test]
fn a_csv_or_yaml_block_that_cannot_be_read_is_reported() {
    for body in [
        "a,b\n\"x,2",
        "a\nx\"y",
        "a,b\n12\",3\"",
        "a\n\"x\"y",
        "a\n\u{1}",
    ] {
        expect(&of_block("csv", body), &[(1, "KS_BAD_CSV")]);
    }
    for body in [
        "a:\n\tb: 1",
        "a:\n  \t- x",
        "list:\n\t- x",
        "a: 1\nb: 2\na: 3",
        "m:\n  a: 1\n  a: 2",
        "- a: 1\n  a: 2",
        "a: b: c",
        "a: [1, 2\nb: 3",
        "- {a: 1",
    ] {
        expect(&of_block("yaml", body), &[(1, "KS_BAD_YAML")]);
    }
}

/// A checker reads the value of a block, not the indentation around it.
#[cfg(feature = "lsp")]
#[test]
fn a_block_indented_with_tabs_is_read_without_its_indentation() {
    let source = "fn text(): string {\n\treturn ```yaml\n\ta:\n\t  b: 1\n\t```\n}\necho text()\n";
    let found = Project::new(&[("main.kscript", source)]).codes("main.kscript");
    expect(&found, &[]);
}

// The keys of one map are looked up, not searched through: this stays quick.
#[cfg(feature = "lsp")]
#[test]
fn a_repeated_key_among_very_many_is_reported() {
    let mut body: String = (0..200_000).map(|i| format!("k{i}: 1\n")).collect();
    body.push_str("k0: 2");
    expect(&of_block("yaml", &body), &[(1, "KS_BAD_YAML")]);
}

#[cfg(feature = "lsp")]
#[test]
fn a_block_that_may_be_right_is_not_reported() {
    for body in [
        "a,b\n1,2",
        "a\n\"x \"\"y\"\"\"",
        "a;b\n\"1;\n2\";3",
        "a;b\n1;\"2\"",
        "a\tb\n\"1\"\t2",
        "",
    ] {
        expect(&of_block("csv", body), &[]);
    }
    for body in [
        "a:\n  b: 1",
        "a: 1\t# note",
        "a: \"x\n\ty: 1\"",
        "a: |\n  x\n  \ty: 1",
        "a: [1,\n\t2]",
        "a:\n\n\t\nb: 1",
        "plain\n\ttext",
        "- a: 1\n- a: 2",
        "x:\n  a: 1\ny:\n  a: 2",
        "a: 1\n---\na: 2",
        "a: 1 # b: c",
        "time: 12:30",
        "url: https://example.com/a",
        "a: b}",
        "a:\n- b: 1\n  c: 2\n- b: 3",
    ] {
        expect(&of_block("yaml", body), &[]);
    }
}
