use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-refinements-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let script = Script(dir);
        script.write("main.test.kscript", source);
        script
    }

    fn write(&self, name: &str, source: &str) {
        fs::write(self.0.join(name), source).unwrap();
    }

    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(action)
            .arg(self.0.join("main.test.kscript"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let mut message: Value = serde_json::from_slice(&output.stdout).unwrap();
        if status == 0 {
            message["result"].take()
        } else {
            message["diagnostics"][0].take()
        }
    }

    fn refinements(&self) -> usize {
        let code = self.invoke("bytecode", &[], 0);
        code["bodies"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|body| body["instructions"].as_array().unwrap())
            // A check of a declared result is a `Boundary`, which a caller can
            // catch: the same check by another instruction.
            .filter(|op| {
                let op = op["op"].as_str().unwrap();
                op.starts_with("Refine(") || op.starts_with("Boundary(")
            })
            .count()
    }

    fn invalid_literal(&self, file: &str, literal: &str) {
        let diag = self.invoke("check", &[], 1);
        let source = fs::read_to_string(self.0.join(file)).unwrap();
        let start = source.rfind(literal).unwrap();
        assert_eq!(diag["code"], "KS_REFINEMENT", "{diag}");
        assert!(diag["file"].as_str().unwrap().ends_with(file), "{diag}");
        assert_eq!(diag["start"], start, "{diag}");
        assert_eq!(diag["end"], start + literal.len(), "{diag}");
    }

    fn parity(&self, expected: Result<&str, &str>) {
        self.invoke("check", &[], 0);
        let status = if expected.is_ok() { 0 } else { 3 };
        let vm = self.invoke("run", &[], status);
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        let native = Command::new(binary).output().unwrap();
        assert_eq!(native.status.code(), Some(status), "{native:?}");
        match expected {
            Ok(text) => {
                assert_eq!(vm["output"], text);
                assert_eq!(native.stdout, format!("{text}\n").as_bytes());
                assert!(native.stderr.is_empty());
            }
            Err(code) => {
                assert_eq!(vm["code"], code, "{vm}");
                let stderr = String::from_utf8(native.stderr).unwrap();
                assert_eq!(stderr.split_whitespace().next(), Some(code), "{stderr}");
                assert!(native.stdout.is_empty());
            }
        }
    }
}

const USERNAME: &str = r#"type Username with [handle] {
    min: 3
    max: 20
    not: [@admin, @root]
}
"#;

#[test]
fn example_checks_one_dynamic_input_and_reuses_it() {
    let script = Script::new(include_str!("../examples/refinements.kscript"));
    assert_eq!(script.refinements(), 1);
    script.parity(Ok("joan at R&D (company 42)"));
}

#[test]
fn normalized_literals_respect_boundaries_and_keep_base_members() {
    let script = Script::new(&format!(
        r#"{USERNAME}
type Pair with [string] {{ min: 2, max: 2 }}
let short: Username = " @ABC "
let long: Username = @abcdefghijklmnopqrst
let pair: Pair = "🦀é"
echo short.name
echo long.name
echo pair.length
"#
    ));
    assert_eq!(script.refinements(), 0);
    script.parity(Ok("abc\nabcdefghijklmnopqrst\n2"));
}

#[test]
fn invalid_literals_point_to_the_value_in_utf8_bytes() {
    for literal in ["@ADMIN", r#"" @RoOt ""#, "@ab", "@abcdefghijklmnopqrstu"] {
        let script = Script::new(&format!("{USERNAME}// 🧭\nlet user: Username = {literal}"));
        script.invalid_literal("main.test.kscript", literal);
    }
    Script::new("type Login with [handle] { not: [@ADMIN] }\nlet name: Login = @admin")
        .invalid_literal("main.test.kscript", "@admin");
    for literal in [r#""🦀""#, r#""a🦀b""#] {
        let script = Script::new(&format!(
            "type Pair with [string] {{ min: 2, max: 2 }}\nlet pair: Pair = {literal}"
        ));
        script.invalid_literal("main.test.kscript", literal);
    }
    Script::new("type CompanyId with [int] { min: 1 }\nlet id: CompanyId = 0")
        .invalid_literal("main.test.kscript", "0");
    Script::new("type Seat with [int] { not: [8, 2, 7] }\nlet seat: Seat = 8")
        .invalid_literal("main.test.kscript", "8");
}

#[test]
fn repeated_calls_and_return_values_need_no_revalidation() {
    let script = Script::new(
        r#"
type CompanyId with [int] { min: 1 }
fn relay(value: CompanyId): CompanyId => value
let id: CompanyId = 7
let copy: CompanyId = id
echo relay(relay(copy))
"#,
    );
    assert_eq!(script.refinements(), 0);
    script.parity(Ok("7"));
}

// Written text for a type over money or a duration has to become the value: kept
// as text, `+` glued it on and said nothing.
#[test]
fn written_text_becomes_the_value_of_a_type_over_money_or_a_duration() {
    let script = Script::new(
        r#"type Wait with [duration] { max: 1h }
type Price with [money] { max: GBP10.00 }
struct Job { wait: Wait = "2m" }
fn give(): Price => "GBP2.00"
fn later(wait: Wait) => wait + 1m
var price: Price = GBP1.00
price = "GBP3.00"
let job = Job(wait: "4m")
echo "{later("5m")} {job.wait + 1m} {Job().wait + 1m} {give() + GBP1.00} {price + GBP1.00}"
let text = "7m"
let read: Wait = text
let either: Wait = text == "7m" ? "8m" : "9m"
let data: Job = '{"wait": "9m"}'->parseJson()
var all: list<Wait> = ["10m"]
all->push("11m")
echo "{read + 1m} {either + 1m} {data.wait + 1m} {all[0] + all[1]}""#,
    );
    script.parity(Ok("6m 5m 3m GBP3.00 GBP4.00\n8m 9m 10m 21m"));
    let refused = Script::new(
        r#"type Wait with [duration] { max: 1h }
fn later(wait: Wait) => wait
echo later("2h")"#,
    );
    refused.invalid_literal("main.test.kscript", "\"2h\"");
}

#[test]
fn a_value_that_breaks_a_declared_result_is_caught_as_type() {
    let script = Script::new(
        r#"type Name with [string] { min: 3 }
fn whole(data: any): int => data
fn name(text: string): Name => text
struct Counter { n: int = 0
    fn take(data: any): int => data }
try { echo whole("x") } catch Type { echo "plain" }
try { echo name("a") } catch Type { echo "refined" }
try { echo Counter()->take("x") } catch Type { echo "method" }"#,
    );
    script.parity(Ok("plain\nrefined\nmethod"));
    // Uncaught, the program ends with the code it always had.
    Script::new("fn whole(data: any): int => data\necho whole(\"x\")").parity(Err("KS_TYPE"));
}

#[test]
fn dynamic_inputs_and_transformations_are_checked_again() {
    let blocked = format!("{USERNAME}let raw = \" @AdMiN \"\nlet user: Username = raw");
    for source in [
        blocked.as_str(),
        r#"
type Letter with [string] { min: 1, max: 1 }
let initial: Letter = "ß"
let capital: Letter = initial->upper()
"#,
        r#"
type CompanyId with [int] { min: 1 }
var id: CompanyId = 1
id -= 1
"#,
        r#"
type CompanyId with [int] { min: 1 }
fn negate(id: CompanyId): CompanyId => -id
echo negate(1)
"#,
    ] {
        let script = Script::new(source);
        assert_eq!(script.refinements(), 1, "{source}");
        script.parity(Err("KS_REFINEMENT"));
    }
}

const CALLER: &str = r#"import "./billing.kscript" as billing
type CompanyId with [int] { min: 1, max: 10 }
"#;
const LIBRARY: &str = r#"type CompanyId with [int] { min: 100 }
export fn bill(id: CompanyId): CompanyId => id
"#;

#[test]
fn imported_calls_use_the_defining_modules_rules() {
    let script = Script::new(&format!(
        "{CALLER}echo billing.bill(100)\necho billing.bill()"
    ));
    script.write(
        "billing.kscript",
        &LIBRARY.replace("id: CompanyId", "id: CompanyId = 101"),
    );
    script.parity(Ok("100\n101"));
    script.write(
        "main.test.kscript",
        &format!("{CALLER}echo billing.bill(9)"),
    );
    script.invalid_literal("main.test.kscript", "9");
    script.write(
        "main.test.kscript",
        r#"import "./billing.kscript" as billing
let privateName: CompanyId = 100"#,
    );
    assert_eq!(script.invoke("check", &[], 1)["code"], "KS_TYPE");
}

#[test]
fn same_spelling_in_different_modules_is_not_proof_of_validation() {
    for body in [
        "let local: CompanyId = 9\necho billing.bill(local)",
        "let local: CompanyId = billing.bill(100)",
    ] {
        let script = Script::new(&format!("{CALLER}{body}"));
        script.write("billing.kscript", LIBRARY);
        script.parity(Err("KS_REFINEMENT"));
    }
}

#[test]
fn refined_group_checks_only_present_values() {
    let script = Script::new(&format!(
        r#"{USERNAME}
fn pick(add|remove: Username) => add ?? remove
fn missing() => false
echo pick(add: missing(), remove: @Joan)
echo pick(add: @Kim, remove: null)
"#
    ));
    script.parity(Ok("@joan\n@kim"));
}

#[test]
fn invalid_imported_default_points_into_library() {
    let script = Script::new(&format!("{CALLER}echo billing.bill()"));
    script.write(
        "billing.kscript",
        &LIBRARY.replace("id: CompanyId", "id: CompanyId = 9"),
    );
    script.invalid_literal("billing.kscript", "9");
}

#[test]
fn completion_uses_base_properties_and_replaces_the_whole_identifier() {
    let prefix = format!("{USERNAME}// 🧭\nlet person: Username = @Joan\n");
    for (suffix, word, expected) in [
        ("echo person.naZZ", "naZZ", vec!["name"]),
        ("echo person->upZZ", "upZZ", vec!["upper()"]),
        ("echo person->upZZ()", "upZZ", vec!["upper"]),
        ("echo person->trZZ", "trZZ", vec![]),
        ("// person.naZZ", "naZZ", vec![]),
        ("echo \"person.naZZ\"", "naZZ", vec![]),
    ] {
        let source = format!("{prefix}{suffix}");
        let start = source.rfind(word).unwrap();
        let result = Script::new(&source).invoke("complete", &[&(start + 2).to_string()], 0);
        assert_eq!(
            result,
            json!({"start":start,"end":start+word.len(),"items":expected}),
            "{suffix}"
        );
    }
}

#[test]
fn folded_and_dynamic_handle_to_string_conversions_agree() {
    let script = Script::new(
        r#"
type Tag with [string] { min: 4 }
let folded: Tag = @ABC
let handle = @ABC
let dynamic: Tag = handle
echo "{folded.length} {dynamic.length} {folded} {dynamic}"
"#,
    );
    assert_eq!(script.refinements(), 1);
    script.parity(Ok("4 4 @abc @abc"));
}

#[test]
fn reject_invalid_declarations_even_when_unused() {
    for (source, code) in [
        ("type Id with [int] { min: 5, max: 2 }", "KS_REFINEMENT"),
        ("type Tag with [string] { min: -1 }", "KS_REFINEMENT"),
        ("type Name with [handle] { not: [read()] }", "KS_REFINEMENT"),
        ("type Id with [int] { not: [false] }", "KS_TYPE"),
        ("type Price with [money] { min: 1 }", "KS_TYPE"),
        (
            "type Id with [int] {}\ntype Id with [int] {}",
            "KS_DUPLICATE",
        ),
    ] {
        let error = Script::new(source).invoke("check", &[], 1);
        assert_eq!(error["code"], code, "{source}");
    }
}

#[test]
fn tools_report_the_same_normalized_rules() {
    let script = Script::new("type Login with [handle] { min: 3, not: [@ROOT, @admin, @root] }");
    let description = script.invoke("describe", &[], 0);
    let code = script.invoke("bytecode", &[], 0);
    assert_eq!(description["types"], code["types"]);
    let login = &description["types"][0];
    assert_eq!(login["name"], "Login");
    assert_eq!(login["base"], "handle");
    assert_eq!(login["min"], 3);
    assert_eq!(login["not"], json!(["@admin", "@root"]));
    let script = Script::new("type Seat with [int] { oneOf: [10, -1, 10] }");
    let types = &script.invoke("describe", &[], 0)["types"];
    assert_eq!(types, &script.invoke("bytecode", &[], 0)["types"]);
    assert_eq!(types[0]["oneOf"], json!([-1, 10]));
    assert!(types[0].get("not").is_none());
}

#[test]
fn direct_field_reads_borrow_locals_and_preserve_optional_access() {
    let script = Script::new(
        r#"
fn length(text: string): int => text.length
let user = @Joan
let absent: handle? = null
echo user.name
echo absent?.name
echo length("é🦀")
echo [user][0].name
"#,
    );
    let code = script.invoke("bytecode", &[], 0);
    let operations = code["bodies"][0]["instructions"].as_array().unwrap();
    assert!(
        operations
            .iter()
            .any(|op| op["op"].as_str().unwrap().starts_with("LocalField("))
    );
    script.parity(Ok("joan\nnull\n2\njoan"));
    Script::new("let items = [1]\necho items[1]").parity(Err("KS_INDEX"));
}

#[test]
fn exported_constants_are_checked_once_and_inlined_across_modules() {
    let script = Script::new(
        r#"import "./codes.kscript" as http
const saved = http.ok
let ok = 500
let code: http.Status = saved
assert(code == 200 and http.error() == 403)
assert(http.authorized() == false and http.label->upper() == "OK")
assert(http.allowed == false and http.offset == -1)
echo http.ok"#,
    );
    script.write(
        "codes.kscript",
        r#"export type Status with [int] { min: 100, max: 599 }
export const ok: Status = 200
export const forbidden: Status = 403
export const label = "ok"
export const offset = -1
export const allowed = false
export fn error(status: Status = forbidden): Status => status
fn gate(allowed: bool = true): bool => allowed
export fn authorized(): bool => gate(allowed)"#,
    );
    assert_eq!(script.refinements(), 0);
    script.parity(Ok("200"));
}

#[test]
fn typed_native_exports_keep_the_checked_representation_in_defaults_and_fields() {
    let script = Script::new(
        r#"import "./settings.kscript" as settings
assert(settings.queue.words[0] == "reading")
assert(settings.owner.name == "joan")
assert(settings.port == 8080)
echo settings.first()"#,
    );
    script.write(
        "settings.kscript",
        r#"export const queue: slug = "reading-plan"
export const owner: handle = "@Joan"
export const port: port = 8080
export fn first(name: slug = queue): string => name.words[1]"#,
    );
    script.parity(Ok("plan"));
    let invalid = r#"export const queue: slug = "reading plan""#;
    script.write("settings.kscript", invalid);
    let diagnostic = script.invoke("check", &[], 1);
    assert_eq!(diagnostic["code"], "KS_SLUG");
    assert_eq!(diagnostic["start"], invalid.find('"').unwrap());
    assert_eq!(diagnostic["end"], invalid.len());
}

#[test]
fn invalid_or_ambiguous_constant_exports_are_rejected_even_when_unused() {
    let script = Script::new("import './codes.kscript' as http\necho 1");
    script.write(
        "codes.kscript",
        "export type Status with [int] { min: 100 }\nexport const ok: Status = 99",
    );
    script.invalid_literal("codes.kscript", "99");
    for (source, code) in [
        ("export const x = hostRead(\"file\")", "KS_CONST"),
        ("export const x = [1 + 2]", "KS_CONST"),
        (r#"export const x = "value {read()}" "#, "KS_CONST"),
        ("export const x: bool = 1", "KS_TYPE"),
        (
            "export const x = false\nexport const x = true",
            "KS_DUPLICATE",
        ),
        (
            "export const x = 2\nexport fn x(): int => 1",
            "KS_DUPLICATE",
        ),
        (
            "export enum Status { ok }\nexport const Status = 3",
            "KS_DUPLICATE",
        ),
        ("let private = 3", "KS_MODULE_BODY"),
    ] {
        script.write("codes.kscript", source);
        let diag = script.invoke("check", &[], 1);
        assert_eq!(diag["code"], code, "{source}: {diag}");
    }
}

#[test]
fn constants_complete_as_values_only_and_preserve_the_caret_range() {
    for (suffix, items) in [
        ("echo codes.foZZ", json!(["forbidden"])),
        ("let x: codes.foZZ = 1", json!([])),
        ("export const x: codes.foZZ = 1", json!([])),
        ("// codes.foZZ", json!([])),
        ("echo 'codes.foZZ'", json!([])),
    ] {
        let source = format!("import './codes.kscript' as codes\n// 🐇\n{suffix}");
        let script = Script::new(&source);
        script.write("codes.kscript", "export const forbidden = 403");
        let start = source.find("foZZ").unwrap();
        let result = script.invoke("complete", &[&(start + 2).to_string()], 0);
        assert_eq!(
            result,
            json!({"start":start,"end":start+4,"items":items}),
            "{suffix}"
        );
    }
}

#[test]
fn constants_cannot_read_private_enums_and_unused_text_is_not_linked() {
    let script = Script::new("import './lib.kscript' as lib\necho lib.title");
    script.write("codes.kscript", "enum Internal { only }");
    script.write(
        "lib.kscript",
        "import './codes.kscript' as codes\nexport const title = codes.Internal.only",
    );
    assert_eq!(script.invoke("check", &[], 1)["code"], "KS_PRIVATE");
    let text = "a".repeat(64000);
    script.write(
        "lib.kscript",
        &format!("export const title = '{text}'\nexport const unused = 'skip me'"),
    );
    script.write(
        "main.test.kscript",
        &format!(
            "import './lib.kscript' as lib\n{}",
            "echo lib.title\n".repeat(256)
        ),
    );
    let bytecode = script.invoke("bytecode", &[], 0);
    assert_eq!(bytecode["strings"], json!([text]));
}

#[test]
fn one_of_checks_literals_and_dynamic_values_on_both_backends() {
    Script::new("type Seat with [int] { oneOf: [1, 3] }\nlet seat: Seat = 2")
        .invalid_literal("main.test.kscript", "2");
    Script::new("type User with [handle] { oneOf: [@ADMIN] }\nlet user: User = @admin\necho user")
        .parity(Ok("@admin"));
    let mode = r#"type Mode with [string] { oneOf: ["read", "write"] }
fn choose(value: string): Mode => value
"#;
    Script::new(&format!("{mode}echo choose(\"read\")")).parity(Ok("read"));
    Script::new(&format!("{mode}echo choose(\"other\")")).parity(Err("KS_REFINEMENT"));
    for invalid in [
        "oneOf: []",
        "oneOf: [1], oneOf: [2]",
        "not: [1], oneOf: [2]",
        "oneOf: [foo()]",
    ] {
        Script::new(&format!("type Seat with [int] {{ {invalid} }}")).invoke("check", &[], 1);
    }
}

const HANDLE_NAME: &str = r#"type Name with [string] {
    trim
    lower
    min: 3
    max: 8
    oneOf: ["kyle", "ana", "bob"]
}
fn clean(value: string): Name => value
"#;

#[test]
fn mapping_flags_run_before_checks_on_both_backends() {
    // The mapped value is what the checks see and what the caller gets.
    Script::new(&format!("{HANDLE_NAME}echo clean(\"  KyLe \")")).parity(Ok("kyle"));
    Script::new(&format!("{HANDLE_NAME}echo clean(\" zed \")")).parity(Err("KS_REFINEMENT"));
    Script::new(&format!("{HANDLE_NAME}echo clean(\"   \")")).parity(Err("KS_REFINEMENT"));
    Script::new("type Code with [string] { upper, min: 2 }\nlet code: Code = \"ab\"\necho code")
        .parity(Ok("AB"));
    // Length counts the trimmed value, not the raw input.
    let sized = "type Pin with [string] { trim, min: 4 }\nfn pin(value: string): Pin => value\n";
    Script::new(&format!("{sized}echo pin(\" 123 \")")).parity(Err("KS_REFINEMENT"));
    Script::new(&format!("{sized}echo pin(\" 1234 \")")).parity(Ok("1234"));
}

#[test]
fn invalid_mapping_flags_are_compile_errors_with_spans() {
    for (source, at) in [
        ("type A with [string] { lower, upper }", "upper"),
        ("type A with [string] { trim, trim }", "trim"),
        ("type A with [int] { trim }", "type A"),
        (
            "type A with [string] { lower, oneOf: [\"Admin\"] }",
            "\"Admin\"",
        ),
        ("type A with [string] { upper, not: [\"a\"] }", "\"a\""),
    ] {
        let script = Script::new(source);
        let diag = script.invoke("check", &[], 1);
        assert_ne!(diag["code"], Value::Null, "{source}");
        let start = source.rfind(at).unwrap();
        assert_eq!(diag["start"], start, "{source}: {diag}");
    }
    Script::new("type A with [handle] { lower }").invoke("check", &[], 1);
}

#[test]
fn rule_keys_complete_inside_type_declarations_by_base() {
    for (source, word, expected) in [
        (
            "type A with [string] {\n    ZZ",
            "ZZ",
            vec![
                "min: ", "max: ", "oneOf: ", "not: ", "tidy: ", "check: ", "trim", "lower", "upper",
            ],
        ),
        (
            "type A with [int] { ZZ",
            "ZZ",
            vec!["min: ", "max: ", "oneOf: ", "not: ", "tidy: ", "check: "],
        ),
        (
            "type A with [string] { trim, min: 3\n    lZZ",
            "lZZ",
            vec!["lower"],
        ),
        (
            "type A with [string] { oneOf: [\"a\"]\n    nZZ",
            "nZZ",
            vec![],
        ),
        ("type A with [string] { min: ZZ", "ZZ", vec![]),
    ] {
        let start = source.rfind(word).unwrap();
        let prefix = &word[..word.len() - 2];
        let result =
            Script::new(source).invoke("complete", &[&(start + prefix.len()).to_string()], 0);
        let mut items: Vec<_> = result["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        items.retain(|i| i.starts_with(prefix));
        let mut want: Vec<_> = expected.iter().map(|s| s.to_string()).collect();
        want.sort();
        items.sort();
        assert_eq!(items, want, "{source}");
    }
}

const PATTERN_USER: &str = r#"type Username with [string] {
    trim
    lower
    pattern: "[a-z0-9_]+"
    min: 5
    max: 20
}
fn user(value: string): Username => value
"#;

#[test]
fn pattern_is_a_full_match_after_mapping_on_both_backends() {
    Script::new(&format!("{PATTERN_USER}echo user(\"  Kyle_P1 \")")).parity(Ok("kyle_p1"));
    for bad in ["kyle-p", "kyle p1", "", "kyle_p1!"] {
        Script::new(&format!("{PATTERN_USER}echo user(\"{bad}\")")).parity(Err("KS_REFINEMENT"));
    }
    // Literals are checked at compile time against the same rule.
    Script::new(&format!("{PATTERN_USER}let name: Username = \"bad-name\""))
        .invalid_literal("main.test.kscript", "\"bad-name\"");
    let alt =
        "type Mode with [string] { pattern: \"(read|write)+x?\" }\nfn mode(v: string): Mode => v\n";
    Script::new(&format!("{alt}echo mode(\"readwritex\")")).parity(Ok("readwritex"));
    Script::new(&format!("{alt}echo mode(\"reads\")")).parity(Err("KS_REFINEMENT"));
}

#[test]
fn bad_patterns_are_compile_errors_in_the_literal() {
    // Single quotes keep `{m,n}` and backslashes out of interpolation.
    for pattern in [
        "(a",
        "a)",
        "[a",
        "*a",
        "a{2,1}",
        "a{1001}",
        "\\q",
        "[z-a]",
        "(((((((((((((((((((((((((a)))))))))))))))))))))))))",
        "((a{50}){50}){50}",
        "^*a",
    ] {
        let source = format!("type A with [string] {{ pattern: '{pattern}' }}");
        let error = Script::new(&source).invoke("check", &[], 1);
        assert_eq!(error["code"], "KS_REGEX", "{source}");
        let at = source.find('\'').unwrap()..source.len() - 2;
        assert!(at.contains(&(error["start"].as_u64().unwrap() as usize)));
    }
    Script::new("type A with [int] { pattern: \"a\" }").invoke("check", &[], 1);
    Script::new("type A with [string] { pattern: \"a\", pattern: \"b\" }").invoke("check", &[], 1);
    Script::new("let p = \"a\"\ntype A with [string] { pattern: p }").invoke("check", &[], 1);
}

#[test]
fn escaped_punctuation_in_classes_is_literal_and_anchors_are_places() {
    let deny = "type Safe with [string] { pattern: '[^\\./]+' }\nfn safe(v: string): Safe => v\n";
    Script::new(&format!("{deny}echo safe(\"a\\\\b\")")).parity(Ok("a\\b"));
    Script::new(&format!("{deny}echo safe(\"a.b\")")).parity(Err("KS_REFINEMENT"));
    Script::new(&format!("{deny}echo safe(\"a/b\")")).parity(Err("KS_REFINEMENT"));
    // A leading ^ and a trailing $ are no-ops: the match is always whole.
    let anchored =
        "type Slug with [string] { pattern: '^[a-z0-9_]+$' }\nfn slug(v: string): Slug => v\n";
    Script::new(&format!("{anchored}echo slug(\"ab_1\")")).parity(Ok("ab_1"));
    Script::new(&format!("{anchored}echo slug(\"ab-1\")")).parity(Err("KS_REFINEMENT"));
    let money = "type Tag with [string] { pattern: 'a\\$' }\nfn tag(v: string): Tag => v\n";
    Script::new(&format!("{money}echo tag(\"a$\")")).parity(Ok("a$"));
    Script::new(&format!("{money}echo tag(\"a\")")).parity(Err("KS_REFINEMENT"));
    // Each place is a place, so these can never match a whole text.
    for never in ["a^b", "a$b"] {
        let never =
            format!("type A with [string] {{ pattern: /{never}/ }}\nfn f(v: string): A => v\n");
        Script::new(&format!("{never}echo f(\"ab\")")).parity(Err("KS_REFINEMENT"));
    }
}

#[test]
fn pattern_matching_stays_linear_on_hostile_input() {
    let hostile = "type H with [string] { pattern: \"(a|aa)*(a*)*b\" }\nfn h(v: string): H => v\n";
    let long = "a".repeat(60000);
    let started = std::time::Instant::now();
    Script::new(&format!("{hostile}echo h(\"{long}\")")).parity(Err("KS_REFINEMENT"));
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
    // Past the input cap even a trivial pattern rejects.
    let big = "a".repeat(70000);
    let any = "type B with [string] { pattern: \"a*\" }\nfn b(v: string): B => v\n";
    Script::new(&format!("{any}echo b(\"{big}\")")).parity(Err("KS_REFINEMENT"));
}

/// Parity row 02-089.
#[test]
fn a_bound_can_be_a_constant_of_the_file() {
    let script = Script::new(
        "const limit = 2\ntype Name with [string] { max: limit }\nlet name: Name = \"abc\"\necho name\n",
    );
    script.invalid_literal("main.test.kscript", "\"abc\"");
    for source in [
        "const limit = 2 * 3\ntype Name with [string] { max: limit }\n",
        "type Name with [string] { max: limit }\nconst limit = 2\n",
        "fn f() {\n    const limit = 2\n}\ntype Name with [string] { max: limit }\n",
    ] {
        let found = Script::new(source).invoke("check", &[], 1);
        assert_eq!(found["code"], "KS_SYNTAX", "{source}: {found}");
    }
}
