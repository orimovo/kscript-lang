//! A file of the program gives the database only SQL that stands in it. The
//! four database packages, and a package the application pins, may build it.
#![cfg(feature = "host")]
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

struct App(PathBuf);

const SQL: &str = r#"export fn run(text: written string): string => text
export fn steps(up: written list<string>): int => up.length
export fn seen(self: written string): string => self
export fn own(table: string): string => run("SELECT * FROM " + table)
"#;

/// A library that builds the SQL it runs.
const BUILDS: &str = r#"fn run(text: written string): string => text
export fn built(table: string): string => run("SELECT * FROM " + table)
"#;

const SERVICE: &str = r#"export fn call(fields: list<string>): int => fields.length
"#;

impl App {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-written-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let app = Self(root);
        app.depends(&["kscript/sql"]);
        app.library("kscript/sql", SQL);
        app
    }

    fn put(&self, path: &str, source: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn depends(&self, names: &[&str]) {
        let listed: Vec<_> = names
            .iter()
            .map(|name| format!(r#""{name}":{{"path":"libs/{name}"}}"#))
            .collect();
        self.put(
            "kscript.json",
            &format!(
                r#"{{"schemaVersion":1,"dependencies":{{{}}}}}"#,
                listed.join(",")
            ),
        );
    }

    fn library(&self, name: &str, source: &str) {
        self.library_in("libs", name, "", source);
    }

    /// A library in `folder`, with these lines as its own dependencies.
    fn library_in(&self, folder: &str, name: &str, dependencies: &str, source: &str) {
        self.put(
            &format!("{folder}/{name}/kscript.json"),
            &format!(
                r#"{{"schemaVersion":1,"name":"{name}","kind":"library","version":"1.0.0","exports":{{".":"src/index.kscript"}},"dependencies":{{{dependencies}}},"capabilities":[]}}"#
            ),
        );
        self.put(&format!("{folder}/{name}/src/index.kscript"), source);
    }

    /// Lists `acme/query` with a pin of the entry and manifest it has now.
    fn pins_query(&self) {
        let hash = |file: &str| {
            let bytes = fs::read(self.0.join("libs/acme/query").join(file)).unwrap();
            format!("{:x}", Sha256::digest(bytes))
        };
        self.put(
            "kscript.json",
            &format!(
                r#"{{"schemaVersion":1,"dependencies":{{"acme/query":{{"path":"libs/acme/query","pin":{{"version":"1.0.0","sourceSha256":"{}","manifestSha256":"{}"}}}}}}}}"#,
                hash("src/index.kscript"),
                hash("kscript.json")
            ),
        );
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap()
    }

    /// The codes `kscript check` reports for this program.
    fn refused(&self, source: &str) -> Vec<String> {
        self.put("app.kscript", source);
        let out = self.cli(&["check", "app.kscript"]);
        let data: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        let listed = data["diagnostics"].as_array().cloned().unwrap_or_default();
        listed
            .iter()
            .filter_map(|item| item["code"].as_str().map(str::to_owned))
            .collect()
    }

    fn passes(&self, source: &str) {
        self.put("app.kscript", source);
        let out = self.cli(&["check", "app.kscript"]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const IMPORT: &str = "import \"kscript/sql\" as sql\n";

#[test]
fn sql_that_stands_in_the_program_is_taken() {
    let app = App::new("taken");
    app.passes(&format!(
        r#"{IMPORT}const TABLE: string = "books"
fn column(word: string): string => match word {{ "title" => "title", any => "id" }}
fn owned(): string => " WHERE owner = $1"
var word = "title"
var up = true
let chosen = "SELECT * FROM " + TABLE + owned()
echo sql.run("SELECT 1")
echo sql.run(chosen + " ORDER BY " + column(word))
echo sql.run("SELECT * FROM {{TABLE}}")
echo sql.run(up ? "SELECT 1" : "SELECT 2")
echo sql.steps(["CREATE TABLE a (b INT)", chosen])
echo sql.own(word)
"#
    ));
}

#[test]
fn a_name_with_forms_is_never_written() {
    // One form that gives a literal must not speak for the others.
    let app = App::new("forms");
    let literal = "fn w(self: int): string => \"SELECT 1\"";
    let joined = "fn w(self: string): string => \"SELECT \" + self";
    for (first, second) in [(literal, joined), (joined, literal)] {
        for use_it in [
            "echo sql.run(w(d(\"x\")))",
            "let t = w(d(\"x\"))\necho sql.run(t)",
            "echo sql.run(w(1))",
        ] {
            let source =
                format!("{IMPORT}{first}\n{second}\nfn d(x: any): string => x\n{use_it}\n");
            assert_eq!(app.refused(&source), ["KS_SQL"], "{source}");
        }
    }
}

#[test]
fn text_from_anywhere_else_is_refused() {
    let app = App::new("refused");
    let built = r#""x"->repeat(2)"#;
    for program in [
        "var q = \"SELECT 1\"\necho sql.run(q)".to_owned(),
        format!("let q = {built}\necho sql.run(q)"),
        format!("echo sql.run(\"SELECT \" + {built})"),
        "var n = \"b\"\necho sql.run(\"SELECT {n}\")".to_owned(),
        "fn go(text: string): string => sql.run(text)\necho go(\"b\")".to_owned(),
        // A mark of the application's own gives it nothing.
        "fn go(text: written string): string => sql.run(text)\necho go(\"b\")".to_owned(),
        "let row = {q: \"SELECT 1\"}\necho sql.run(row.q)".to_owned(),
        "var raw = \"[]\"\nlet row = raw->parseJson()\necho sql.run(row.q)".to_owned(),
        "let go = fn(text: string): string => sql.run(text)\necho go(\"b\")".to_owned(),
        "let go = sql.run\necho go(\"b\")".to_owned(),
        "echo [\"b\"]->map(sql.run)".to_owned(),
        "var up = [\"b\"]\necho sql.steps(up)".to_owned(),
        "var one = \"b\"\necho sql.steps([one])".to_owned(),
        "fn pick(word: string): string {\n    if word == \"a\" { return \"a\" }\n    return word\n}\necho sql.run(pick(\"a\"))".to_owned(),
        "var v = \"b\"\necho v->seen()".to_owned(),
    ] {
        let codes = app.refused(&format!("{IMPORT}{program}\n"));
        assert!(codes.iter().any(|code| code == "KS_SQL"), "{program}: {codes:?}");
    }
}

#[test]
fn only_the_database_packages_build_sql() {
    let app = App::new("names");
    for name in ["kscript/mail", "acme/query"] {
        app.depends(&[name]);
        app.library(name, BUILDS);
        let codes = app.refused(&format!(
            "import \"{name}\" as lib\necho lib.built(\"a\")\n"
        ));
        assert_eq!(codes, ["KS_SQL"], "{name}");
    }
    for name in [
        "kscript/database",
        "kscript/migration",
        "kscript/orm",
        "kscript/sql",
    ] {
        app.depends(&[name]);
        app.library(name, BUILDS);
        app.passes(&format!(
            "import \"{name}\" as lib\necho lib.built(\"a\")\n"
        ));
    }
}

#[test]
fn a_pinned_package_builds_sql() {
    let app = App::new("pinned");
    app.library("acme/query", BUILDS);
    app.pins_query();
    app.passes("import \"acme/query\" as lib\necho lib.built(\"a\")\n");
}

const QUERY: &str = "import \"acme/query\" as lib\necho lib.built(\"a\")\n";
const PASSED_ON: &str = "export fn built(table: string): string => sql.built(table)\n";

#[test]
fn a_pin_frees_only_what_it_covers() {
    let app = App::new("covered");
    app.library(
        "acme/query",
        &format!("import \"./more.kscript\" as sql\n{PASSED_ON}"),
    );
    app.put("libs/acme/query/src/more.kscript", BUILDS);
    app.pins_query();
    assert_eq!(app.refused(QUERY), ["KS_SQL"]);
}

#[test]
fn the_name_of_an_application_frees_nothing() {
    let app = App::new("own-name");
    app.put(
        "kscript.json",
        r#"{"schemaVersion":1,"name":"kscript/orm","dependencies":{}}"#,
    );
    let codes = app.refused(&format!("{BUILDS}echo built(\"a\")\n"));
    assert_eq!(codes, ["KS_SQL"]);
}

#[test]
fn a_database_package_is_listed_by_the_application_or_by_another_one() {
    let app = App::new("brought");
    let line = r#""kscript/sql":{"path":"own/kscript/sql"}"#;
    let source = format!("import \"kscript/sql\" as sql\n{PASSED_ON}");
    for (name, codes) in [("acme/query", vec!["KS_SQL"]), ("kscript/orm", vec![])] {
        app.depends(&[name]);
        app.library_in("libs", name, line, &source);
        app.library_in(&format!("libs/{name}/own"), "kscript/sql", "", BUILDS);
        let found = app.refused(&QUERY.replace("acme/query", name));
        assert_eq!(found, codes, "{name}");
    }
    // A shared one is the application's own.
    app.depends(&["acme/query", "kscript/sql"]);
    app.library_in(
        "libs",
        "acme/query",
        r#""kscript/sql":{"shared":true}"#,
        &source,
    );
    app.library("kscript/sql", BUILDS);
    app.passes(QUERY);
}

#[test]
fn the_host_service_is_no_way_round() {
    let app = App::new("service");
    app.depends(&["kscript/service"]);
    app.library("kscript/service", SERVICE);
    let head = "import \"kscript/service\" as service\n";
    app.passes(&format!(
        "{head}echo service.call([\"redis.get\", \"k\"])\n"
    ));
    let codes = app.refused(&format!(
        "{head}echo service.call([\"sql.query\", \"SELECT 1\"])\n"
    ));
    assert_eq!(codes, ["KS_SQL"]);
    // A verb that is only known at run time is refused there, in the VM and
    // in a built program.
    app.put(
        "app.kscript",
        &format!("{head}var verb = \"sql.query\"\necho service.call([verb, \"SELECT 1\"])\n"),
    );
    let ran = app.cli(&["run", "app.kscript"]);
    assert!(!ran.status.success());
    assert!(String::from_utf8_lossy(&ran.stdout).contains("KS_SQL"));
    let built = app.cli(&["build", "app.kscript", "--out", "program"]);
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stdout)
    );
    let own = Command::new(app.0.join("program")).output().unwrap();
    assert!(!own.status.success());
    assert!(String::from_utf8_lossy(&own.stderr).contains("KS_SQL"));
}

// The provider reads words that stand before an operation, and routes by
// name. A frame must show which operation it asks for.
#[test]
fn a_frame_begins_with_an_operation_outside_the_database() {
    let app = App::new("frames");
    app.depends(&["kscript/service"]);
    app.library("kscript/service", SERVICE);
    let head = "import \"kscript/service\" as service\n";
    for frame in [
        r#""read", "sql.query", "SELECT 1", "0""#,
        r#""read", "sql.on", "n", "sql.query", "SELECT 1", "0""#,
        r#""read", "redis.get", "k""#,
        r#""within", "1", "5000", "read", "sql.query", "SELECT 1", "0""#,
        r#""stream", "1", "5000", "sql.query", "SELECT 1", "0""#,
        r#""held", "sql.begin", "1""#,
        r#""done""#,
        r#""""#,
        r#""sql""#,
        r#""sql.on", "n", "sql.query", "SELECT 1", "0""#,
        r#""queue.on", "n", "sql.query""#,
        r#""redis.on", "n", "queue.size""#,
        r#""redis.on", "n", "redis.on", "n", "sql.query""#,
        r#""redis.on", "n", "read", "sql.query""#,
    ] {
        let program = format!("{head}echo service.call([{frame}])\n");
        assert_eq!(app.refused(&program), ["KS_SQL"], "{frame}");
    }
    // What is only known at run time is refused there.
    for program in [
        "var mark = \"read\"\necho service.call([mark, \"sql.query\"])",
        "echo service.call([\"re\" + \"ad\", \"sql.query\"])",
        "let mark = \"read\"\necho service.call([\"{mark}\", \"sql.query\"])",
        "var fields = [\"redis.get\"]\nfields = [\"read\", \"sql.query\"]\necho service.call(fields)",
        "var verb = \"sql.query\"\necho service.call([\"redis.on\", \"n\", verb])",
        "echo service.call([\"redis.on\", \"n\"])",
        "fn send(fields: list<string>): int => service.call(fields)\necho send([\"read\", \"sql.query\"])",
    ] {
        let program = format!("{head}{program}\n");
        app.passes(&program);
        let ran = app.cli(&["run", "app.kscript"]);
        assert!(!ran.status.success(), "{program}");
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(said.contains("KS_SQL"), "{program}: {said}");
    }
    for frame in [
        r#""redis.get", "k""#,
        r#""redis.on", "n", "redis.get", "k""#,
        r#""queue.on", "n", "queue.size""#,
        r#""redis." + "get", "k""#,
        r#""redis.on", "n", "redis." + "get""#,
    ] {
        app.put(
            "app.kscript",
            &format!("{head}echo service.call([{frame}])\n"),
        );
        let ran = app.cli(&["run", "app.kscript"]);
        assert!(
            ran.status.success(),
            "{frame}: {}",
            String::from_utf8_lossy(&ran.stdout)
        );
    }
}

#[test]
fn written_stands_before_text_only() {
    let app = App::new("types");
    let codes = app.refused("fn go(n: written int): int => n\necho go(1)\n");
    assert_eq!(codes, ["KS_TYPE"]);
}
