//! The clock and random values: who may read them, what they give, and how a
//! test fixes them.
#![cfg(feature = "host")]
use crate::support::program::{Program, documented, rejects};
use serde_json::{Value, json};

/// A program with the package `acme/tools`, given these rights.
fn with_package(app: &str, package: &str, host: &[&str]) -> Program {
    let mut link = json!({"path": "tools"});
    if !host.is_empty() {
        link["host"] = json!(host);
    }
    let project = json!({"schemaVersion": 1, "dependencies": {"acme/tools": link}});
    let manifest = json!({"schemaVersion": 1, "name": "acme/tools", "kind": "library",
        "version": "1.0.0", "exports": {".": "index.kscript"}});
    let program = Program::new(&format!("import \"acme/tools\" as tools\n{app}"))
        .file("kscript.json", &project.to_string())
        .file("tools/kscript.json", &manifest.to_string())
        .file("tools/index.kscript", package);
    program.run(&["lock", "main.kscript"]);
    program
}

fn refused(program: &Program) -> Value {
    program.run(&["lock", "main.kscript"])["diagnostics"][0].clone()
}

#[test]
fn the_application_reads_the_clock_without_a_right() {
    Program::new(
        r#"let now = datetime.now()
let before: datetime = "2026-01-01T00:00:00Z"
echo now > before, now - now
echo date.today() == datetime.now().date or date.today() - now.date == 1d
echo before->isPast(), before->isFuture(), before->isToday(), now->isToday()
echo date.today()->isToday(), (date.today() - 1d)->isPast(), (date.today() + 1d)->isFuture()
let far: date = "9999-12-31"
echo far->isFuture()
struct Entry { text: string, made: datetime = datetime.now() }
echo Entry(text: "a").made >= now
fn day(at: date = date.today()): date => at
echo day("2027-01-01")
let date = 3
echo date"#
            .split('\n')
            .flat_map(|line| match line.strip_prefix("echo ") {
                Some(parts) => parts.split(", ").map(|p| format!("echo {p}")).collect(),
                None => vec![line.to_owned()],
            })
            .collect::<Vec<_>>()
            .join("\n")
            .as_str(),
    )
    .prints(
        "true\n0s\ntrue\ntrue\nfalse\nfalse\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\n2027-01-01\n3",
    );
}

#[test]
fn an_id_is_new_each_time() {
    Program::new(
        r#"let ids = (1..=50)->map(fn(n) => uuid.v7())
echo ids->sortBy(fn(id) => id) == ids and ids->unique().length == 50
echo ids[0].version
echo uuid.new().version
echo uuid.new() == uuid.new()"#,
    )
    .prints("true\n7\n4\nfalse");
}

#[test]
fn a_program_without_a_date_is_built_too() {
    let package = "export fn roll(): int => hostRandom(5, 5)";
    let app = "echo uuid.v7().version\necho uuid.new().version\necho tools.roll()";
    let program = with_package(app, package, &["random"]);
    let binary = program.0.join("native.exe");
    program.invoke("build", &["--out", binary.to_str().unwrap(), "--native"], 0);
    let output = std::process::Command::new(binary).output().unwrap();
    assert_eq!(output.stdout, b"7\n4\n5\n", "{output:?}");
}

#[test]
fn a_package_needs_the_right() {
    for (body, right) in [
        ("fn f(): any => datetime.now()", "clock"),
        ("fn f(): any => date.today()", "clock"),
        ("fn f(): any => uuid.v7()", "clock"),
        ("fn f(at: date): bool => at->isPast()", "clock"),
        ("fn f(): any => uuid.new()", "random"),
        (
            "fn f(): any => g()\nfn g(at: datetime = datetime.now()): any => at",
            "clock",
        ),
    ] {
        let package = format!("export {body}");
        let call = if body.contains("(at: date)") {
            "echo tools.f(\"2020-01-01\")"
        } else {
            "echo tools.f()"
        };
        let refusal = refused(&with_package(call, &package, &[]));
        assert_eq!(refusal["code"], "KS_GRANT", "{body}\n{refusal}");
        assert_eq!(refusal["needs"], json!([right]), "{refusal}");
        assert_eq!(refusal["allow"]["host"], json!([right]), "{refusal}");
        let other = if right == "clock" { "random" } else { "clock" };
        assert_eq!(
            refused(&with_package(call, &package, &[other]))["code"],
            "KS_GRANT"
        );
        with_package(call, &package, &[right]).invoke("check", &[], 0);
    }
}

#[test]
fn a_default_is_read_with_the_rights_of_who_leaves_it_out() {
    let package =
        "export fn f(at: datetime = datetime.now()): bool => at > \"2026-01-01T00:00:00Z\"";
    with_package(
        "echo tools.f()\necho tools.f(\"2020-01-01T00:00:00Z\")",
        package,
        &[],
    )
    .prints("true\nfalse");
}

#[test]
fn the_system_gives_the_numbers() {
    let package = r#"export fn roll(from: int, to: int): int => hostRandom(from, to)
export fn some(count: int): bytes => hostEntropy(count)"#;
    let app = r#"let rolls = (1..=300)->map(fn(n) => tools.roll(1, 6))
echo rolls->unique()->sortBy(fn(n) => n)
echo tools.roll(5, 5)
echo tools.some(1024).length
echo tools.some(32)->toBase64() == tools.some(32)->toBase64()"#;
    with_package(app, package, &["random"]).prints("[1, 2, 3, 4, 5, 6]\n5\n1024\nfalse");
    for call in ["roll(6, 1)", "some(0).length", "some(1025).length"] {
        with_package(&format!("echo tools.{call}"), package, &["random"]).stops("KS_ARGUMENT");
    }
}

#[test]
fn only_a_test_sets_the_clock() {
    rejects(
        "datetime.fix(\"2027-01-01T00:00:00Z\")",
        "KS_TEST_ONLY",
        "datetime.fix",
    );
    rejects("datetime.advance(1h)", "KS_TEST_ONLY", "datetime.advance");
    rejects("echo datetime.later()", "KS_CALL", "datetime.later");
    let package = "export fn fix(seed: string) { hostFixRandom(seed) }";
    let refusal = refused(&with_package("tools.fix(\"a\")", package, &["random"]));
    assert_eq!(refusal["code"], "KS_TEST_ONLY", "{refusal}");
    with_package("echo 1", package, &["random"]).prints("1");
}

#[cfg(feature = "testing")]
#[test]
fn a_test_fixes_the_clock_and_the_numbers() {
    let package = r#"export fn fix(seed: string) { hostFixRandom(seed) }
export fn roll(): list<int> => (1..=8)->map(fn(n) => hostRandom(1, 1000000))
export fn ms(): int => hostClock()"#;
    let test = r#"import "acme/tools" as tools
fn testClock() {
    datetime.fix("2027-02-01T09:00:00+02:00")
    assert("{datetime.now()}" == "2027-02-01T09:00:00+02:00")
    assert(date.today() == "2027-02-01" and tools.ms() == 1801465200000)
    datetime.advance(15h)
    assert(date.today() == "2027-02-02" and datetime.now().hour == 0)
    let day: date = "2027-02-01"
    assert(day->isPast())
    throw "a failed case lets go of the clock too"
}
fn testLetGo() {
    assert(datetime.now() < "2027-01-30T00:00:00Z")
}
fn testNumbers() {
    tools.fix("case 1")
    datetime.fix("2027-02-01T09:00:00Z")
    let first = [tools.roll(), uuid.new(), uuid.v7()]
    tools.fix("case 2")
    assert(tools.roll() != first[0])
    tools.fix("case 1")
    assert([tools.roll(), uuid.new(), uuid.v7()] == first)
}
"#;
    let program =
        with_package("echo 1", package, &["clock", "random"]).file("a.test.kscript", test);
    program.run(&["lock", "--tests"]);
    let result = program.run(&["test", "a.test.kscript"]);
    let passed: Vec<_> = result["result"]["cases"]
        .as_array()
        .unwrap_or_else(|| panic!("{result}"))
        .iter()
        .map(|case| case["passed"].as_bool().unwrap())
        .collect();
    assert_eq!(passed, [false, true, true], "{result}");
    assert_eq!(
        result["result"]["cases"][0]["diagnostic"]["code"],
        "KS_THROW"
    );
}

#[test]
fn the_documented_ids_run() {
    documented("native-types.md", "### New IDs");
}
