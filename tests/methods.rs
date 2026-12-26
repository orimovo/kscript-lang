use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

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
            "ks-methods-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let script = Self(dir);
        fs::write(script.0.join("main.test.kscript"), source).unwrap();
        script
    }

    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let path = self.0.join("main.test.kscript");
        cli(&[&[action, path.to_str().unwrap()], args].concat(), status)
    }

    fn native(&self) -> Output {
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        Command::new(binary).output().unwrap()
    }
}

fn parity(source: &str, expected: &str) {
    let script = Script::new(source);
    assert_eq!(script.invoke("run", &[], 0)["output"], expected);
    let native = script.native();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(native.stdout, format!("{expected}\n").as_bytes());
    assert!(native.stderr.is_empty());
}

#[test]
fn example_runs_on_both_backends() {
    parity(
        include_str!("../examples/helpers.kscript"),
        "Jo at example.com\nTea / coffee / and\nmilk",
    );
}

// Adapted from samples/scripts/tests/language at KScript 6e7ff412.
// Keep source spellings in the reference suites and use camelCase here.
#[test]
fn text_and_collection_helpers() {
    parity(
        r##"
assert('abc'->split('') == ['abc'])
assert('abc'->replace('', 'x') == 'abc')
assert(" tea\t  milk  "->split() == ['tea', 'milk'])
assert('joan@example.com'->before('@') == 'joan')
assert('joan@example.com'->after('@') == 'example.com')
assert('archive.tar.gz'->before('.', true) == 'archive.tar')
assert('archive.tar.gz'->after('.', true) == 'gz')
assert('no match'->after('#') == 'no match')
assert('abc'->before('') == 'abc')
assert('a/b/c'->indexOf('/', false, true) == 3)
assert('abc'->indexOf('x') == -1)
assert('Hello World'->contains('world',true) and 'README.md'->endsWith('.MD',true))
assert('Hello'->startsWith('he',true) and 'abcABC'->indexOf('C',true) == 2)
assert('Tea, tea, TEA'->replace('tea','coffee',true) == 'coffee, coffee, coffee')
assert('  too   many    spaces '->squish() == 'too many spaces')
assert('Hello, world! A well-known phrase.'->words() == ['Hello', 'world', 'A', 'well-known', 'phrase'])
assert("don’t -- 're-enter' café"->words() == ['don’t', 're-enter', 'café'])
assert('The quick brown fox'->wrap(10)->lines() == ['The quick', 'brown fox'])
assert('4242424242424242'->mask('*', 4) == '************4242')
assert('secret'->mask() == '******')
assert('abc'->mask('🧭', -1) == '🧭🧭🧭')
assert('-3.5'->isNumeric() and not '3 apples'->isNumeric())
assert(' 1e3 '->isNumeric() and not 'NaN'->isNumeric())
assert('x=-3, y=12 and 1-3: 4.5'->numbers() == [-3, 12, 1, 3, 4.5])
assert("a\r\nb\n \t\n\nc\n"->blocks() == ["a\nb", 'c'])
assert(''->blocks() == [])
assert("#.\n.#\n"->grid() == [['#', '.'], ['.', '#']])
assert("a\n"->lines() == ['a', ''])
assert('a🧭'->chars() == ['a','🧭'] and 'a🧭'->reverse() == '🧭a')
assert('a🧭'->slice(-1) == '🧭' and 'a🧭b'->slice(1, 2) == '🧭')
assert('abc'->first() == 'a' and ''->last() == '')
assert(' '->isBlank() and not ' '->isEmpty())
assert('xy'->repeat(2).length == 4 and 'xy'->repeat(0)->isEmpty())
assert('aaaa'->countOf('aa') == 2 and 'abc'->countOf('') == 0)
assert('-3.5'->toInt() == -3 and '1.25'->toNumber() == 1.25)
assert('42'->toInt() + 1 == 43 and '1e2'->toNumber() == 100)
assert('bad'->toNumber(null) == null and 'NaN'->toInt(8) == 8)
assert(' YES '->toBool() and not 'Off'->toBool() and not ''->toBool())
echo 'text'
"##,
        "text",
    );
}

#[test]
fn list_transformations_and_map_updates_leave_sources_unchanged() {
    parity(
        r##"
let ids = [4, 7, 9, 12, 15]
let pages = ids->chunk(2)
assert(pages == [[4, 7], [9, 12], [15]] and pages->flatten() == ids)
assert([]->chunk(2) == [] and [1,2]->chunk(0) == [[1],[2]])
assert([1, [2, [3]], 4]->flatten() == [1,2,[3],4])
assert(['high','medium','low']->zip([5,3]) == [['high',5],['medium',3]])
assert([1,2]->zip([]) == [])
assert([]->average() == null and [3,9]->average() == 6)
assert([1,2,3,4,2]->difference([2,4]) == [1,3])
assert(['tea','coffee','milk']->intersect(['milk','tea']) == ['tea','milk'])
assert([1,2,3]->union([3,4]) == [1,2,3,4])
assert([3,7,7,9,9,9,12]->common(2) == [9,7])
assert([3,7,7,9,9]->common() == [7,9,3])
assert([1,2]->common(5) == [1,2] and [1]->common(0) == [])
assert([1,2,3,4]->window(2) == [[1,2],[2,3],[3,4]])
assert([1,2,3,4,5]->window(2,2) == [[1,2],[3,4]])
assert(['a','b','x']->replaceAt(-1,'c') == ['a','b','c'])
assert([0,1,0,0]->split(0) == [[],[1],[],[]] and []->split(0) == [[]])
assert([2,3,4]->product() == 24 and []->product() == 1)
assert([1,2,3,4]->rotate(-1) == [4,1,2,3] and []->rotate(1) == [])
assert([1,'1',1,'1']->unique() === [1,'1'])
assert([2,2,4]->countOf(2) == 2 and [2,2,4]->remove(2) == [4])
assert(ids->indexOf(9) == 2 and ids->indexOf(3) == -1)
assert(ids->reverse()->take(2) == [15,12] and ids->skip(3) == [12,15])
assert(ids->slice(1,-1) == [7,9,12] and ids->slice(8) == [])
assert(ids->removeAt(-1) == ids->take(ids.length - 1) and ids->removeAt(5) == ids)
assert([]->push(2)->prepend(1)->insert(2,3)->join() == '1, 2, 3')
assert(ids == [4,7,9,12,15])
let settings = { retries: null, alerts: false }
assert(settings->get('retries',3) == null and settings->get('alerts',true) == false)
assert(settings->get('limit',10) == 10 and settings->get('limit') == null)
assert(settings->has('retries') and not settings->has('limit'))
let labels = { team: 'support' }
let key = 'after-hours'
let shift = labels->set(key,true)
assert(shift[key] and not labels->has(key))
assert(shift->remove(key) == labels and shift->has(key))
let defaults = { region: 'north', alerts: { email: true, sms: true } }
let merged = defaults->merge({ alerts: { sms: false }, timeout: 5 })
assert(merged == { region: 'north', alerts: { sms: false }, timeout: 5 })
assert(defaults.alerts.email and merged.length == 3)
assert(labels->entries() == [{key:'team',value:'support'}])
let rows = [{ id: 1, owner: 'Joan' }, { id: 2 }]
assert(rows->pluck('owner') == ['Joan',null])
assert(rows->pluck(['id','owner'])[1] == {id:2,owner:null})
echo 'collections'
"##,
        "collections",
    );
}

#[test]
fn exact_integer_division_and_strict_utf8() {
    parity(
        r#"
assert(7->divFloor(3) == 2)
assert((-7)->divFloor(3) == -3)
assert((-6)->divFloor(3) == -2)
assert(7->divFloor(-3) == -3)
assert((-7)->divFloor(-3) == 2)
let min = -9223372036854775807 - 1
assert(min->divFloor(1) == min)
assert(9223372036854775807->divFloor(min) == -1)
let bytes: list<int> = 'Aé猫🎵'->utf8Bytes()
assert(bytes == [65,195,169,231,140,171,240,159,142,181])
assert(bytes->utf8Text() == 'Aé猫🎵')
assert(([0]->utf8Text() ?? '')->utf8Bytes() == [0])
assert(''->utf8Bytes()->utf8Text() == '')
assert('é'->repeat(5000)->utf8Bytes().length == 10000)
assert([256]->utf8Text() == null and [-1]->utf8Text() == null)
assert(['0']->utf8Text() == null and [1.0]->utf8Text() == null)
assert([192,128]->utf8Text() == null and [237,160,128]->utf8Text() == null)
assert([240,159,142]->utf8Text() == null)
echo 'strict'
"#,
        "strict",
    );
}

#[test]
fn invalid_bounds_and_conversions_report_the_call() {
    for (expr, code) in [
        ("['a']->replaceAt(3, 'b')", "KS_ARGUMENT"),
        ("[1]->replaceAt(-2, 3)", "KS_ARGUMENT"),
        ("[1]->window(1, 0)", "KS_ARGUMENT"),
        ("[1]->window(-1)", "KS_ARGUMENT"),
        ("1->divFloor(0)", "KS_DIV_ZERO"),
        ("1->divFloor('1')", "KS_ARGUMENT"),
        ("(-9223372036854775807 - 1)->divFloor(-1)", "KS_OVERFLOW"),
        (
            "'é'->repeat(5000)->replace('é','€')->utf8Bytes()",
            "KS_VALUE_LIMIT",
        ),
        ("[1]->common(-1)", "KS_ARGUMENT"),
        ("'word'->wrap(0)", "KS_ARGUMENT"),
        ("'x'->toInt()", "KS_TYPE"),
        ("'x'->toNumber()", "KS_TYPE"),
        ("'maybe'->toBool()", "KS_TYPE"),
        ("'9223372036854775808'->toInt()", "KS_OVERFLOW"),
        ("[9223372036854775807, 2]->product()", "KS_OVERFLOW"),
        ("'xy'->repeat(50000001)", "KS_VALUE_LIMIT"),
        ("'x'->repeat(10001)->chars()", "KS_VALUE_LIMIT"),
        ("(0..10000)->push(1)", "KS_VALUE_LIMIT"),
        ("(0..10000)->window(5000)", "KS_VALUE_LIMIT"),
        ("[(0..10000), [1]]->flatten()", "KS_VALUE_LIMIT"),
    ] {
        let prefix = "// 🧭\necho ";
        let source = format!("{prefix}{expr}");
        let script = Script::new(&source);
        let error = script.invoke("run", &[], 3);
        assert_eq!(error["code"], code, "{source}");
        assert_eq!(error["start"], prefix.len(), "{source}");
        assert_eq!(error["end"], source.len(), "{source}");
        if matches!(
            expr,
            "['a']->replaceAt(3, 'b')" | "'maybe'->toBool()" | "'xy'->repeat(50000001)"
        ) {
            let bytecode = script.invoke("bytecode", &[], 0);
            let pc = bytecode["bodies"][0]["instructions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|op| op["op"].as_str().unwrap().starts_with("Method("))
                .unwrap();
            let native = script.native();
            assert_eq!(native.status.code(), Some(3));
            assert!(native.stdout.is_empty());
            assert_eq!(
                String::from_utf8(native.stderr).unwrap(),
                format!("{code} (function 0, instruction {})\n", pc["pc"])
            );
        }
    }
}

#[test]
fn signatures_and_caret_edits_follow_the_receiver_and_arity() {
    let catalog = cli(&["describe"], 0);
    let methods = catalog["methods"].as_array().unwrap();
    for (kind, name, arity, result) in [
        ("int", "divFloor", 1, "int"),
        ("string", "utf8Bytes", 0, "int[]"),
        ("list", "utf8Text", 0, "string?"),
        ("string", "isNumeric", 0, "bool"),
        ("string", "toInt", 0, "int"),
        ("string", "toDate", 0, "date"),
        ("string", "toDateTime", 0, "datetime"),
        ("list", "replaceAt", 2, "list"),
        ("money[]", "total", 0, "money?"),
        ("list", "window", 1, "list"),
        ("list", "window", 2, "list"),
        ("map", "get", 1, "any"),
        ("map", "get", 2, "any"),
        ("map", "merge", 1, "map"),
    ] {
        assert!(methods.contains(&json!([kind, name, arity, result])));
    }
    for (kind, partial, suffix, expected) in [
        ("int", "divF", "", json!(["divFloor()"])),
        ("string", "utf", "", json!(["utf8Bytes()"])),
        ("list<int>", "utf", "", json!(["utf8Text()"])),
        ("string", "isN", "", json!(["isNumeric()"])),
        ("list", "replaceA", "", json!(["replaceAt()"])),
        ("list<int>", "win", "()", json!(["window"])),
        ("list<money>", "tot", "", json!(["total()"])),
        ("list<int>", "tot", "", json!([])),
        ("map", "ge", "", json!(["get()"])),
        ("map", "win", "", json!([])),
    ] {
        let prefix = format!("// 🧭\nfn f(x: {kind}) => x->");
        let script = Script::new(&format!("{prefix}{partial}XX{suffix}"));
        let pos = prefix.len() + partial.len();
        assert_eq!(
            script.invoke("complete", &[&pos.to_string()], 0),
            json!({"start":prefix.len(),"end":pos+2,"items":expected})
        );
    }
    for expr in [
        "1->divFloor()",
        "1->utf8Text()",
        "[]->utf8Bytes()",
        "[1]->total()",
        "[1]->window()",
        "[1]->replace_at(0,1)",
        "{}->chunk(1)",
        "'x'->before('a',false,true)",
    ] {
        let error = Script::new(&format!("echo {expr}")).invoke("check", &[], 3);
        assert_eq!(error["code"], "KS_METHOD");
    }
}

#[test]
fn words_keep_their_meaning_on_both_backends() {
    parity(
        r#"
enum Process { site, script }
fn mode(as: Process = site): Process => as
let chosen: Process = script
assert(mode() == Process.site)
assert(mode(as: script) == chosen)
assert(chosen == script)
assert(match chosen { script => true, _ => false })
assert("archive.tar.gz"->before(".", last) == "archive.tar")
assert("archive.tar.gz"->after(".", last) == "gz")
assert("a/b/c"->indexOf("/", last) == 3)
assert("xAxA"->indexOf("a", last, ignoreCase) == 3)
assert("aAA"->indexOf("a", last: true, ignoreCase: true) == 2)
assert("Hello"->startsWith("h", ignoreCase))
assert("Hello"->endsWith("O", ignoreCase))
assert("Hello"->contains("E", ignoreCase))
assert("Hello"->replace("L", "x", ignoreCase) == "Hexxo")
assert([1,2,1]->indexOf(1, last) == 2)
assert("a.b.c"->before(".", not last) == "a")
let last = false
assert("a.b.c"->before(".", last) == "a")
let site = scriptName()
fn scriptName(): Process => script
assert(mode(site) == chosen)
var total = 0
for n in 0..10 {
    if n == 6 => break
    if n % 2 == 0 => continue
    total += n
}
echo total
"#,
        "9",
    );
}

// The handler below costs exactly one loop iteration of steps. A sample the
// exception interrupted must not resume on the retry.
#[test]
fn a_retried_loop_reruns_every_iteration_after_a_caught_exception() {
    let pads: String = (0..15)
        .map(|i| format!("            let p{i} = 0\n"))
        .collect();
    parity(
        &format!(
            r#"let rows = ["1", "x"]
var total = 0
var attempts = 0
var caught = 0
while attempts < 2 {{
    attempts += 1
    try {{
        for i in 0..100 {{
            let v = rows[i % 2]->toInt()
{pads}            total += v
        }}
    }} catch Type as e {{
        caught += 1
        var h0 = 0
    }}
}}
echo "total={{total}} caught={{caught}}"
"#
        ),
        "total=2 caught=2",
    );
}

#[test]
fn exception_control_flow() {
    parity(
        r#"
fn age(text: string): int {
    try {
        return text->toInt()
    } catch Type as original {
        throw Validation(message: "Invalid age", value: text, cause: original)
    } finally {
        echo "done"
    }
}
try {
    try { echo age("forty") } catch err when err.type == "Validation" {
        echo err.message
        throw
    }
} catch Validation as err {
    echo err.value
    echo err.cause.type
}
echo age("21") catch => "oops"
echo age("no") catch Validation => err.message
fn unsafeValue(): int => null ?? throw Network "oops"
echo unsafeValue() catch => err.type
throw if false {
    type: "Network"
    message: unsafeValue()
}
fn load() => throw Offline "unavailable"
catch Network | Offline as e { return e.type }
echo load()
for i in 0..4 {
    try {
        if i == 2 => break
        if i == 1 => continue
        echo "body"
    } finally { echo i }
}
"#,
        "done\nInvalid age\nforty\nType\ndone\n21\ndone\nInvalid age\nNetwork\nOffline\nbody\n0\n1\n2",
    );
}

#[test]
fn class_catches_follow_method_catches() {
    parity(
        r#"
fn fetch(mode: string) {
    if mode == "offline" => throw Network "offline"
    if mode == "missing" => throw NotFound "missing"
    return "online"
}
interface Reader {
    fallback: string
    fn read(mode: string) => fetch(mode)
    catch NotFound { return "first" }
    fn retry() => fetch("offline")
    catch Network { throw }
} catch Network | NotFound as err {
    if this.fallback == "" => throw
    return this.fallback + ": " + err.message
}
let reader = Reader(fallback: "cached")
echo reader->read("ok")
echo reader->read("missing")
echo reader->read("offline")
echo reader->retry()
echo Reader("")->retry() catch => err.type
"#,
        "online\nfirst\ncached: offline\ncached: offline\nNetwork",
    );
}

#[test]
fn lambda_errors_and_match_arms_are_lazy() {
    parity(
        r#"
let prefix = "bad "
let press = fn(button) => match button {
    "ok" => 12
    _ => throw Validation "{prefix}{button}"
}
try {
    echo press("ok")
    echo press("key") catch Validation => throw
} catch Validation as cause {
    echo cause.message
}
echo 1 ?? throw Missing "not evaluated"
"#,
        "12\nbad key\n1",
    );
}

#[test]
fn wrong_flags_and_rethrows_fail_at_the_source() {
    for (source, code) in [
        ("echo 'x'->indexOf('x',last,not last)", "KS_DUPLICATE"),
        ("echo 'x'->before('x',missing: true)", "KS_LABEL"),
        (
            "let last = true\necho 'x'->indexOf('x',last)",
            "KS_ARGUMENT",
        ),
        ("throw", "KS_THROW"),
    ] {
        let result = Script::new(source).invoke("check", &[], 3);
        assert_eq!(result["code"], code);
        assert!(result["end"].as_u64().unwrap() > result["start"].as_u64().unwrap());
    }
}

#[test]
fn single_line_try_and_cleanup() {
    parity(
        r#"
fn note(value: string) => echo value
fn fail() => throw Network "gone"
try => fail() catch Network => note(err.message) finally => note("done")
"#,
        "gone\ndone",
    );
}

// Language rules fixed after the contradictions audit. Each case keeps one rule.
fn code(source: &str, action: &str) -> Value {
    Script::new(source).invoke(action, &[], 3)["code"].clone()
}

#[test]
fn collections_compare_elements_like_scalars() {
    parity(
        r#"
assert(1 == 1.0)
assert([1] == [1.0])
assert({a: 1} == {a: 1.0})
assert([[1, 2], {b: [3]}] == [[1.0, 2], {b: [3.0]}])
assert([1, 2]->contains(1.0))
assert([1] != [1.5] and [1] != [1, 2] and {a: 1} != {b: 1})
assert(not ([1] === [1.0]))
echo 'equal'
"#,
        "equal",
    );
}

#[test]
fn floats_print_their_type_and_rounding_returns_int() {
    parity(
        r#"
echo 6 / 2
echo 7.5->floor()
echo 7.5->floor()->type()
echo 7.2->ceil()->type()
echo (-7.5)->round()
echo 2.5
echo [1.0, 2, -0.5]
echo "{3.0}"
echo (4.0)->toString()
echo 1e20
"#,
        "3.0\n7\nint\nint\n-8\n2.5\n[1.0, 2, -0.5]\n3.0\n4.0\n100000000000000000000.0",
    );
    assert_eq!(code("echo 1e300->floor()", "run"), "KS_OVERFLOW");
}

#[test]
fn money_prints_its_literal_form() {
    parity(
        r#"
echo GBP19.99
echo -GBP19.99
echo GBP19.99 * 3
echo JPY500
echo KWD1.001
let typed: money = "GBP19.99"
assert(typed == GBP19.99)
let back: money = (-GBP0.05)->toString()
assert(back == -GBP0.05)
echo "{back}"
"#,
        "GBP19.99\n-GBP19.99\nGBP59.97\nJPY500\nKWD1.001\n-GBP0.05",
    );
}

#[test]
fn length_is_the_only_size_spelling() {
    parity(
        "echo [1, 2].length\necho {a: 1}.length\necho 'ab'.length\necho [1, 2, 3]->count(fn(x) => x > 1)",
        "2\n1\n2\n2",
    );
    // A stored key named length never hides the size of a map. A declared
    // record or class field named length is still read as that field.
    parity(
        "let m = {length: 'x', a: 1}\necho m.length\necho m['length']\necho m->get('length')\ninterface Box { length: int }\nlet b: Box = {length: 5}\necho b.length\ninterface Rope { length: int }\nlet r = Rope(length: 7)\necho r.length",
        "2\nx\nx\n5\n7",
    );
    for source in [
        "echo [1, 2]->length()",
        "echo [1, 2]->count()",
        "echo 'ab'->length()",
        "echo 'ab'->count()",
        "echo {a: 1}->count()",
        "echo {a: 1}->length()",
    ] {
        assert_eq!(code(source, "check"), "KS_METHOD", "{source}");
    }
    let catalog = cli(&["describe"], 0);
    let methods = catalog["methods"].as_array().unwrap();
    for (kind, name) in [
        ("list", "length"),
        ("string", "length"),
        ("list", "count"),
        ("string", "count"),
        ("map", "count"),
    ] {
        assert!(
            !methods
                .iter()
                .any(|m| m[0] == kind && m[1] == name && m[2] == 0)
        );
    }
}

#[test]
fn membership_uses_in_contains_and_has() {
    parity(
        r#"
let address: email = "joan@example.com"
let person = @joan
let site: cidr = "10.0.0.0/8"
let host: ip = "10.1.2.3"
let release: semver = "1.2.3"
assert(address->includes("example") and person->includes("oa"))
assert(release->includes("2.3") and host->includes("1.2"))
assert(site->contains(host) and host in site and host->in(site))
assert({a: 1}->has("a") and {a: 1}->contains("a") and "a" in {a: 1})
assert([1, 2]->contains(2) and 2 in [1, 2] and "b" in "abc")
echo 'member'
"#,
        "member",
    );
    for source in [
        "let a: email = 'joan@example.com'\necho a->contains('x')",
        "echo @joan->contains('x')",
        "let v: semver = '1.2.3'\necho v->contains('2')",
        "echo [1]->has(1)",
    ] {
        assert_eq!(code(source, "check"), "KS_METHOD", "{source}");
    }
    let prefix = "// 🧭\nfn f(x: email) => x->inc";
    let script = Script::new(&format!("{prefix}XX"));
    let result = script.invoke("complete", &[&prefix.len().to_string()], 0);
    assert_eq!(result["items"], json!(["includes()"]));
}

#[test]
fn plus_joins_text_without_converting_numbers() {
    parity(
        "let n = 1\necho 'a' + 'b'\necho \"a{n}\"\necho 'x' + @joan",
        "ab\na1\nx@joan",
    );
    for source in ["echo 'a' + 1", "echo 1.5 + 'a'", "let n = 2\necho n + ''"] {
        assert_eq!(code(source, "check"), "KS_OPERATOR", "{source}");
    }
    let source = "fn pick(): any => 1\necho 'a' + pick()";
    assert_eq!(code(source, "run"), "KS_OPERATOR");
    let native = Script::new(source).native();
    assert_eq!(native.status.code(), Some(3));
    assert!(native.stderr.starts_with(b"KS_OPERATOR "));
}

#[test]
fn durations_need_a_unit() {
    parity(
        "let a: duration = 5s\nlet b: duration = '5m'\necho a + b",
        "5m5s",
    );
    for source in [
        "let d: duration = 5",
        "fn wait(d: duration) => d\necho wait(5)",
        "let d: list<duration> = [5]",
    ] {
        assert_eq!(code(source, "check"), "KS_TYPE", "{source}");
    }
    let source = "fn pick(): any => 5\nlet d: duration = pick()";
    assert_eq!(code(source, "run"), "KS_TYPE");
}

#[test]
fn floor_remainder_pairs_with_floor_division() {
    parity(
        r#"
assert((-7) % 3 == -1 and (-7)->divFloor(3) == -3)
assert((-7)->modFloor(3) == 2 and 7->modFloor(-3) == -2)
assert((-7)->modFloor(-3) == -1 and (-6)->modFloor(3) == 0)
let min = -9223372036854775807 - 1
assert(min->modFloor(-1) == 0 and min->modFloor(3) == 1)
for n in -7..8 {
    assert(n->divFloor(3) * 3 + n->modFloor(3) == n)
}
echo 'floor'
"#,
        "floor",
    );
    assert_eq!(code("echo 1->modFloor(0)", "run"), "KS_DIV_ZERO");
    let catalog = cli(&["describe"], 0);
    assert!(
        catalog["methods"]
            .as_array()
            .unwrap()
            .contains(&json!(["int", "modFloor", 1, "int"]))
    );
}

#[test]
fn semver_bump_takes_a_checked_word() {
    parity(
        r#"
let v: semver = "1.2.3"
echo v->bump(minor)
echo v->bump(part: patch)
echo v->bump("major")
let part = "patch"
echo v->bump(part)
let minor = "major"
echo v->bump(minor)
"#,
        "1.3.0\n1.2.4\n2.0.0\n1.2.4\n2.0.0",
    );
    let prefix = "let v: semver = '1.2.3'\necho ";
    for (call, word) in [
        ("v->bump('wibble')", "'wibble'"),
        ("v->bump(wibble)", "wibble"),
    ] {
        let source = format!("{prefix}{call}");
        let error = Script::new(&source).invoke("check", &[], 3);
        assert_eq!(error["code"], "KS_ARGUMENT", "{source}");
        let start = prefix.len() + "v->bump(".len();
        assert_eq!(error["start"], start);
        assert_eq!(error["end"], start + word.len());
    }
    assert_eq!(
        code("let v: semver = '1.2.3'\necho v->bump(1)", "check"),
        "KS_TYPE"
    );
    assert_eq!(
        code(
            "let v: semver = '1.2.3'\necho v->bump(level: minor)",
            "check"
        ),
        "KS_LABEL"
    );
    let dynamic = "let v: semver = '1.2.3'\nlet p = 'x'\necho v->bump(p)";
    assert_eq!(code(dynamic, "run"), "KS_ARGUMENT");
    let catalog = cli(&["describe"], 0);
    assert!(catalog["methodWords"].as_array().unwrap().contains(&json!([
        "semver",
        "bump",
        0,
        "part",
        ["major", "minor", "patch"]
    ])));
    let prefix = "// 🧭\nfn f(v: semver) => v->bump(m";
    let script = Script::new(&format!("{prefix})"));
    let result = script.invoke("complete", &[&prefix.len().to_string()], 0);
    assert_eq!(result["items"], json!(["major", "minor"]));
}

#[test]
fn a_money_list_literal_is_typed() {
    parity(
        "echo [GBP1, GBP2.50]->total()\necho [GBP1, GBP2]->sum()\nlet xs = [GBP1]\necho xs->total()",
        "GBP3.50\nGBP3.00\nGBP1.00",
    );
    for source in ["echo [GBP1, 1]->total()", "echo []->total()"] {
        assert_eq!(code(source, "check"), "KS_METHOD", "{source}");
    }
}

#[test]
fn a_missing_map_key_has_one_code() {
    for source in [
        "let m = {a: 1}\necho m.b",
        "let m = {a: 1}\necho m['b']",
        "fn pick(): any => {a: 1}\necho pick().b",
    ] {
        assert_eq!(code(source, "run"), "KS_KEY", "{source}");
        let native = Script::new(source).native();
        assert_eq!(native.status.code(), Some(3));
        assert!(native.stderr.starts_with(b"KS_KEY "), "{native:?}");
    }
    assert_eq!(code("echo [1][5]", "run"), "KS_INDEX");
    parity(
        "let m = {a: 1}\necho m->get('b')\necho m.a\necho m['a']",
        "null\n1\n1",
    );
}

#[test]
fn a_negative_count_is_an_argument_error() {
    for source in [
        "echo [1, 2]->take(-1)",
        "echo [1, 2]->skip(-1)",
        "echo 'ab'->repeat(-1)",
    ] {
        assert_eq!(code(source, "run"), "KS_ARGUMENT", "{source}");
    }
    parity(
        "echo [1, 2]->take(0)\necho [1, 2]->skip(0)\necho 'ab'->repeat(0)->isEmpty()\necho [1]->take(5)",
        "[]\n[1, 2]\ntrue\n[1]",
    );
}

#[test]
fn text_and_number_are_not_type_names() {
    for source in [
        "let x: text = 'a'",
        "let y: number = 1",
        "fn f(x: text) => x",
        "fn f(): number => 1.5",
        "let z: list<text> = []",
    ] {
        assert_eq!(code(source, "check"), "KS_TYPE", "{source}");
    }
    parity(
        "let x: string = 'a'\nlet y: float = 1\necho x\necho y",
        "a\n1.0",
    );
}
