//! Regular expressions (docs/native-types.md): the same answers from the VM,
//! a bundled and a compiled program, and every bad one refused at its place.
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

fn cli(args: &[&str], status: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(args)
        .env_remove("KSCRIPT_ENV")
        .output()
        .unwrap();
    let script = || args.get(1).map(fs::read_to_string);
    let shown = || format!("{args:?} {out:?} {:?}", script());
    assert_eq!(out.status.code(), Some(status), "{}", shown());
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
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ks-regex-{}-{next}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.test.kscript"), source).unwrap();
        Self(dir)
    }

    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let path = self.0.join("main.test.kscript");
        cli(&[&[action, path.to_str().unwrap()], args].concat(), status)
    }

    /// Each way to make a program of the script.
    fn programs(&self) -> Vec<PathBuf> {
        let modes: &[&str] = if cfg!(feature = "fast-build") {
            &["--fast", "--native"]
        } else {
            &["--native"]
        };
        let build = |mode: &&str| {
            let program = self
                .0
                .join(format!("app{mode}{}", std::env::consts::EXE_SUFFIX));
            let out = program.to_str().unwrap().to_owned();
            let mut args = vec!["--out", &out, mode];
            if cfg!(fast_musl) && *mode == "--fast" {
                args.extend(["--target", "x86_64-unknown-linux-musl"]);
            }
            self.invoke("build", &args, 0);
            program
        };
        modes.iter().map(build).collect()
    }
}

/// Every line of the source holds on the VM and in both kinds of program.
fn holds(source: &str) {
    let script = Script::new(&format!("{source}\necho 'ok'\n"));
    assert_eq!(script.invoke("run", &[], 0)["output"], "ok", "{source}");
    for program in script.programs() {
        let run = Command::new(&program).output().unwrap();
        assert!(run.status.success(), "{program:?} {run:?}");
        assert_eq!(String::from_utf8_lossy(&run.stdout).trim_end(), "ok");
    }
}

/// The source stops with this code everywhere.
fn stops(source: &str, code: &str) {
    let script = Script::new(source);
    assert_eq!(script.invoke("run", &[], 3)["code"], code, "{source}");
    for program in script.programs() {
        let run = Command::new(&program).output().unwrap();
        assert_eq!(run.status.code(), Some(3), "{program:?} {run:?}");
        assert!(String::from_utf8_lossy(&run.stderr).contains(code));
    }
}

/// `check` refuses the source at the text between ‹ and ›.
fn refused(marked: &str, code: &str) {
    let start = marked.find('‹').unwrap();
    let source = marked.replacen('‹', "", 1);
    let end = source.find('›').unwrap();
    let source = source.replacen('›', "", 1);
    let error = Script::new(&source).invoke("check", &[], 3);
    assert_eq!(error["code"], code, "{source} {error}");
    let at = (error["start"].as_u64(), error["end"].as_u64());
    assert_eq!(
        at,
        (Some(start as u64), Some(end as u64)),
        "{source} {error}"
    );
}

#[test]
fn a_pattern_is_a_value_with_flags() {
    holds(
        r##"
let word = /^[a-z]+$/i
assert(word.pattern == '^[a-z]+$' and word.flags == 'i')
assert("{word}" == '/^[a-z]+$/i')
assert(word->toString() == '/^[a-z]+$/i')
assert(word->type() == 'regex')
assert(word == /^[a-z]+$/i and word != /^[a-z]+$/)
assert(/a/smi.flags == 'ims')
assert("Hello"->matches(word))
let saved: regex = "/[a-z]+/i"
assert(saved == /[a-z]+/i)
assert({p: saved}->toJson() == '{"p":"/[a-z]+/i"}')
struct Rule { name: string, pattern: regex }
let rule: Rule = '{"name":"tea","pattern":"/t[e]a/"}'->parseJson()
assert("some tea"->matches(rule.pattern))
let all: list<regex> = [/a/, /b/i]
assert(all->filter(fn(p) => "B"->matches(p)).length == 1)
const DIGITS = /\d+/
fn digits(text: string): string? => text->find(DIGITS)?.text
assert(digits("room 12") == "12" and digits("room") == null)
export const DATE = /(?<year>\d+)-/
fn year(text: string, p: regex = /x/): string? => text->matches(p) ? "x" : text->find(DATE)?.groups?.year
assert(year("2026-11") == "2026" and year("x") == "x")
var next = /a/
next = /b(?<n>.)/
for m in "bx"->findAll(next) { assert(m.groups["n"] == "x") }
let either = "x" == "x" ? /(?<a>.)/ : /(?<b>.)/
for m in "q"->findAll(either) { assert(m.groups["a"] == "q") }
assert(/a\/b/ == "a/b"->escapeRegex()->toRegex())
assert(/[/]/.pattern == "/"->toRegex().pattern or "/"->matches(/[/]/))
"##,
    );
}

#[test]
fn text_becomes_a_pattern() {
    holds(
        r##"
let search = "c++"
let found = "{search->escapeRegex()}\\d*"->toRegex("i")
assert("C++20"->matches(found))
fn read(input: string): string {
    let p = input->toRegex() catch Type => return "no"
    return p.pattern
}
assert(read("([") == "no" and read("a+") == "a+")
fn saved(input: string): string {
    let p: regex = input catch Type => return "no"
    return p.flags
}
assert(saved("/a/x") == "x" and saved("/a/g") == "no" and saved("a") == "no")
let long = "(?<year>\\d+)  # the year\n -\n (?<month>\\d+)"->toRegex("x")
for m in "2026-11"->findAll(long) { assert(m.groups["month"] == "11") }
for c in "\\.+*?()|[]\{\}^$/#- &~\t\n\r\u{A0}\u{0B}"->chars() {
    assert("a{c}b"->matches("^a{c->escapeRegex()}b$"->toRegex()))
    assert("a{c}b"->matches("^a{c->escapeRegex()}b$"->toRegex("x")))
}
"##,
    );
    stops("fn f(s: string) => s->toRegex()\necho f('a**(')", "KS_TYPE");
    // With its slashes escaped it would be too long to read back.
    stops("echo \"/\"->repeat(600)->toRegex().flags", "KS_TYPE");
    holds("let p = \"/\"->repeat(500)->toRegex()\nlet q: regex = p->toString()\nassert(p == q)");
    stops("fn f(s: string): regex => s\necho f('[a-z]+')", "KS_REGEX");
}

#[test]
fn a_text_matches() {
    holds(
        r##"
assert("room 12"->matches(/\d/) and not "room"->matches(/\d/))
assert("abc"->matches(/^abc$/) and not "abc\n"->matches(/^abc$/))
assert("a\nb"->matches(/^b$/m) and not "a\nb"->matches(/^b$/))
assert(not "a\nb"->matches(/a.b/) and "a\nb"->matches(/a.b/s))
assert("ab"->matches(/ a b # both /x))
assert("É"->matches(/é/i) and "ß"->matches(/ß/i))
assert("\u{212A}"->matches(/k/i) == false)
assert("a cat."->matches(/\bcat\b/) and not "concat"->matches(/\bcat/))
assert("été"->matches(/^\p{L}+$/) and not "été"->matches(/^\w+$/))
let hits = ["a1", "b", "c3"]->filter(fn(t) => t->matches(/\d/))
assert(hits == ["a1", "c3"])
"##,
    );
}

#[test]
fn a_match_has_its_place_and_groups() {
    holds(
        r##"
let due = "Due 2026-11, paid 2026-12"->find(/(?<year>\d{4})-(?<month>\d\d)/)
assert(due != null)
if due != null {
    assert(due.text == "2026-11" and due.start == 4 and due.end == 11)
    let next: int = due.groups.month->toInt() + 1
    assert(next == 12)
    assert(due.captures == ["2026-11", "2026", "11"])
}
let ticket = "OPS-41"->find(/^(?<project>[A-Z]+)-(?<number>\d+)(?:-(?<zone>[a-z]+))?$/)
assert(ticket != null)
if ticket != null { assert((ticket.groups.zone ?? "no zone") == "no zone") }
let text = "é 3 cats, 12 dogs"
let found = text->findAll(/\d+/)
assert(found->map(.start) == [2, 10])
for m in found { assert(text->slice(m.start, m.end) == m.text) }
assert("none"->findAll(/\d/) == [] and "none"->find(/\d/) == null)
assert("ab"->findAll(/x*/)->map(.start) == [0, 1, 2])
// No empty match straight after another match.
assert("aab"->findAll(/a*/)->map(.text) == ["aa", ""])
fn month(text: string, p: regex): any {
    let m = text->find(p)
    if m == null { return "none" }
    return m.groups["m"]
}
assert(month("11/2026", /(?<m>\d+)/) == "11")
// The leftmost match, and the first alternative that fits.
assert("abcd"->find(/ab|abcd/)?.text == "ab")
assert("aaa"->find(/a+?/)?.text == "a")
// A group in a round that matches nothing, as Go answers.
assert("b"->find(/(a*)*/)?.captures == ["", ""])
"##,
    );
}

#[test]
fn a_pattern_replaces() {
    holds(
        r##"
assert("too   many"->replace(/\s+/, " ") == "too many")
assert("2026-11"->replace(/(?<y>\d+)-(?<m>\d+)/, fn(d) => "{d.groups.m}/{d.groups.y}") == "11/2026")
assert("é 3 cats, 4 é"->replace(/\d+/, fn(n) => "{n.text->toInt() * 2}") == "é 6 cats, 8 é")
assert("none"->replace(/\d/, fn(n) => "x") == "none")
assert("ab"->replace(/x*/, "-") == "-a-b-")
assert("5"->replace(/\d/, "$9") == "$9")
assert("tea"->replace(/(tea)/, "$1.50") == "$1.50")
// More matches than a list holds, over the end of a round.
let words = "é b "->repeat(6000)
let marked = words->replace(/\S+/, fn(m) => "{m.start}{m.text}")
assert(marked->countOf("é") == 6000 and marked->endsWith("23996é 23998b "))
let gaps = "ab"->repeat(4096)->replace(/b*/, fn(m) => "-")
assert(gaps == "-a"->repeat(4096) + "-")
fn double(m: map): string => m.text + m.text
assert("a1b2"->replace(/\d/, double) == "a11b22")
let twice = fn(m) => "<{m.text}>"
assert("a1b2"->replace(/\d/, twice) == "a<1>b<2>")
var seen = 0
let out = "a b c"->replace(/\w/, fn(m) {
    seen = seen + 1
    if m.text == "b" { return "" }
    return m.text->upper()
})
assert(out == "A  C" and seen == 3)
var last = "a1"->find(/(?<x>\d)/)
last = "b2"->find(/(?<y>\d)/)
assert(last?.text == "2")
fn any(v: any): any => v
assert(any("a1")->replace(any(/\d/), fn(m) => "<{m.text}>") == "a<1>")
let nested = "ab cd"->replace(/\w+/, fn(w) => w.text->replace(/^./, fn(c) => c.text->upper()))
assert(nested == "Ab Cd")
"##,
    );
}

#[test]
fn a_pattern_splits() {
    holds(
        r##"
assert("tea, coffee;milk ;juice"->split(/\s*[,;]\s*/) == ["tea", "coffee", "milk", "juice"])
assert("a, b,c"->split(/,\s*/) == ["a", "b", "c"])
assert(",a,"->split(/,/) == ["", "a", ""])
assert("abc"->split(/x*/) == ["a", "b", "c"])
assert("a1b"->split(/(\d)/) == ["a", "b"])
assert(""->split(/,/) == [""])
let parts: list<string> = "a-b"->split(/-/)
assert(parts[0]->upper() == "A")
"##,
    );
}

#[test]
fn a_rule_takes_a_pattern_with_flags() {
    holds(
        r##"
type Postcode with [string] { trim, upper, pattern: /[A-Z]{1,2}\d[A-Z\d]? ?\d[A-Z]{2}/ }
type Word with [string] { pattern: /[a-z]+/i }
fn code(text: string): Postcode => text
fn word(text: string): bool {
    let w: Word = text catch Type => return false
    return true
}
assert(code(" sw1a 1aa") == "SW1A 1AA")
assert(word("Tea") and not word("Tea 1") and not word("Tea\n"))
"##,
    );
    refused("type A with [string] { pattern: /a‹(›/ }", "KS_REGEX");
}

#[test]
fn a_slash_divides_or_starts_a_pattern_or_a_route() {
    holds(
        r##"
let total = 100
let n = 5
let list = [40, 4]
assert(total / n / 2 == 10)
assert(total/n/2 == 10 and (total) / n == 20 and list[0] / list[1] == 10)
assert("{total / n}" == "20.0")
let wrapped = total
    / n / 2
assert(wrapped == 10)
assert("{"a/b"->split(/\//)->join("-")}" == "a-b")
assert("{"say \"hi\""->replace(/"/, "")}" == "say hi")
assert("{"a}b"->matches(/}/)}" == "true")
let quote = /["'`]/
assert("it's"->matches(quote))
fn check(name: string, p: regex): bool => name->matches(p)
assert(check("a cat", /cat/) and check("a CAT", /cat/i) and check("a.b", /\./))
assert(check("a, b", /\,\s*/))
let map = {name: /a\/b/, "other": /[/]/}
assert(map.length == 2)
// A comment is still one /* and
/* a block is too */
fn pick(text: string): bool { return /x/ == /x/ and text->matches(/a/) }
assert(pick("a") and not not /x/->toString()->startsWith("/"))
"##,
    );
    // Names that are words elsewhere still divide.
    holds(
        r##"
let or = 8
fn half(in: int): float => in / 2 / 1
assert(or / 2 / 2 == 2 and half(in: 4) == 2)
assert("x"->matches(/y/) or /x/ == /x/)
assert({in: 6}.in / 2 / 3 == 1)
fn pick(a: regex, b: string): string => b->replace(a, "")
assert(pick(/\,/, "a,b"->replace(/,/, ",")) == "ab")
"##,
    );
    for (source, code) in [
        (
            "fn f(a: string, p: regex) => a\necho f(\"a\", ‹/b›, c/)",
            "KS_SYNTAX",
        ),
        ("echo ‹<›/p>", "KS_SYNTAX"),
        ("echo \"a‹{›/b\"", "KS_SYNTAX"),
        ("let a = ‹/›abc\necho a", "KS_SYNTAX"),
        (
            "fn f(t: string, p: regex) => t\necho f(\"a\", ‹/›,\\s*/)",
            "KS_SYNTAX",
        ),
        ("let a = /x‹[›a-z/\necho a", "KS_REGEX"),
    ] {
        refused(source, code);
    }
}

#[test]
fn a_bad_pattern_is_refused_at_its_place() {
    for source in [
        r"let p = /(\w)‹\1›/",
        "let p = /foo‹(?=›bar)/",
        "let p = /foo‹(?!›bar)/",
        "let p = /‹(?<=›bar)/",
        "let p = /a‹{2,1}›/",
        "let p = /a/‹g›",
        "let p = /a/i‹i›",
        "let p = /a‹)›/",
        "let p = /‹+›a/",
        "let p = /(?<a>.)(?<‹a›>.)/",
        "echo \"é\"->matches(/é‹(›/)",
        "const P = /a‹(›/",
    ] {
        let start = source.find('‹').unwrap();
        let source = source.replace(['‹', '›'], "");
        let error = Script::new(&source).invoke("check", &[], 3);
        assert_eq!(error["code"], "KS_REGEX", "{source} {error}");
        assert_eq!(error["start"], start, "{source} {error}");
        assert_eq!(error["span"]["line"], 1);
    }
}

#[test]
fn a_call_that_mixes_text_and_pattern_is_refused() {
    for (source, code) in [
        ("echo \"x\"->matches(‹\"[a-z]+\"›)", "KS_TYPE"),
        ("let p = \"a\"\necho \"x\"->find(‹p›)", "KS_TYPE"),
        ("echo \"x\"->findAll(‹3›)", "KS_TYPE"),
        ("echo \"x\"->contains(‹/x/›)", "KS_TYPE"),
        ("echo \"x\"->startsWith(‹/x/›)", "KS_TYPE"),
        ("echo \"x\"->indexOf(‹/x/›)", "KS_TYPE"),
        ("echo \"x\"->before(‹/x/›)", "KS_TYPE"),
        ("echo \"x\"->countOf(‹/x/›)", "KS_TYPE"),
        (
            "let m = \"x\"->find(/(?<year>.)-(?<month>.)/)\nif m != null { echo m.groups.‹mnth› }",
            "KS_FIELD",
        ),
        (
            "echo \"1-2\"->replace(/(\\d)-(\\d)/, ‹'$2/$1'›)",
            "KS_REGEX",
        ),
        ("echo \"1\"->replace(/(?<n>\\d)/, ‹'${n}'›)", "KS_REGEX"),
        (
            "echo \"x\"->replace(/x/, \"y\", ‹ignoreCase: true›)",
            "KS_ARGUMENT",
        ),
    ] {
        refused(source, code);
    }
    for (word, better) in [
        ("test", "->matches"),
        ("match", "->find"),
        ("matchAll", "->findAll"),
    ] {
        let source = format!("echo \"x\"->{word}(/x/)");
        let error = Script::new(&source).invoke("check", &[], 3);
        assert_eq!(error["suggestion"], better, "{word}");
    }
    // No other word is taken for one of these.
    let error = Script::new("echo /x/->upper()").invoke("check", &[], 3);
    assert_eq!(
        (&error["code"], &error["method"]),
        (&"KS_METHOD".into(), &"upper".into())
    );
    for (source, code) in [
        ("echo \"x\"->replace(/x/, fn(m) => 3)", "KS_TYPE"),
        ("echo \"x\"->replace(\"x\", fn(m) => \"y\")", "KS_TYPE"),
        ("let r: regex = \"[a-z]+\"", "KS_REGEX"),
        ("let r: regex = \"/a(/\"", "KS_REGEX"),
        ("echo match \"x\" { /x/ => 1, _ => 2 }", "KS_TYPE"),
        ("echo /a/ < /b/", "KS_COMPARE"),
        ("echo /x/->test(\"x\")", "KS_METHOD"),
        ("let t: string? = null\necho t->matches(/x/)", "KS_NULLABLE"),
    ] {
        let error = Script::new(source).invoke("check", &[], 3);
        assert_eq!(error["code"], code, "{source} {error}");
    }
}

#[test]
fn a_hidden_text_is_not_matched() {
    for call in [
        "matches(/x/)",
        "find(/x/)",
        "findAll(/x/)",
        "split(/x/)",
        "replace(/x/, \"y\")",
        "replace(/x/, fn(m) => \"y\")",
        "toRegex()",
        "escapeRegex()",
    ] {
        let source = format!("fn f(token: hidden string) {{ echo token->{call} }}\nf(\"x\")");
        let error = Script::new(&source).invoke("check", &[], 3);
        assert_eq!(error["code"], "KS_HIDDEN", "{source} {error}");
        // Behind `any`, the run refuses it, before a function sees a match.
        let source = format!(
            "fn any(v: any): any => v\nfn f(token: hidden string) {{ echo any(token)->{call} }}\nf(\"x\")"
        );
        let error = Script::new(&source).invoke("run", &[], 3);
        assert_eq!(error["code"], "KS_HIDDEN", "{source} {error}");
    }
    for (code, line) in [
        ("KS_HIDDEN", "echo \"x\"->matches(p)"),
        ("KS_HIDDEN", "echo p.pattern"),
        ("KS_HIDDEN", "echo \"x\"->replace(any(p), fn(m) => \"y\")"),
    ] {
        let source =
            format!("fn any(v: any): any => v\nfn f(p: hidden regex) {{ {line} }}\nf(/x/)");
        let error = Script::new(&source).invoke("run", &[], 3);
        assert_eq!(error["code"], code, "{source} {error}");
    }
    let source = "fn any(v: any): any => v\n\
        fn f(t: hidden string) { echo \"x\"->replace(/x/, fn(m): any => any(t)) }\nf(\"x\")";
    let error = Script::new(source).invoke("run", &[], 3);
    assert_eq!(error["code"], "KS_HIDDEN", "{error}");
    stops(
        "fn any(v: any): any => v\nfn f(token: hidden string) { echo any(token)->replace(/x/, fn(m) => \"y\") }\nf(\"x\")",
        "KS_HIDDEN",
    );
    holds(
        "fn f(t: hidden string): string? => t->reveal()->find(/x/)?.text\nassert(f(\"x\") == \"x\")",
    );
}

#[test]
fn work_is_bounded_and_grows_with_the_text() {
    // Each of these takes hours in an engine that goes back.
    holds(
        r##"
let long = "a"->repeat(60000)
assert(not "{long}b"->matches(/^(a+)+$/))
assert(not long->matches(/(a*)*b/))
assert(not long->matches(/(a|aa)+$b/))
assert(long->find(/a*?$/)?.end == 60000)
"##,
    );
    stops(
        "let p = \"a\"->repeat(600000)\necho p->matches(/(?:.*a){200}b/)",
        "KS_RESOURCE_LIMIT",
    );
    stops(
        "echo \"a\"->repeat(20000)->findAll(/a/).length",
        "KS_VALUE_LIMIT",
    );
}

#[cfg(feature = "host")]
#[test]
fn a_pattern_that_does_not_match_costs_steps() {
    let script = Script::new(
        r##"
type Odd with [string] { pattern: /(?:[a-z]*[0-9]*){100}!/ }
fn odd(text: string): bool {
    let o: Odd = text catch Type => return false
    return true
}
let text = "a"->repeat(500)
for i in 0..40 { let o = odd(text) }
"##,
    );
    let budget = ["--deadline", "300", "--steps", "50000"];
    assert_eq!(script.invoke("run", &budget, 3)["code"], "KS_STEP_LIMIT");
}

#[test]
fn a_tag_of_a_view_takes_a_pattern() {
    let script = Script::new("import './pages.kscript' as pages\necho pages.Row(\"a>b\")\n");
    let library = "export sealed type Html with [string] {}\n\
        export fn escapeValue(value: any): string => \"{value}\"\n\
        export fn escapeUrl(value: any, attribute: string, next: string): string => \"{value}\"\n\
        export fn escapePath(value: any): string => \"{value}\"\n\
        export fn unsafeRaw(text: string): Html => text\n";
    fs::write(script.0.join("view.kscript"), library).unwrap();
    let pages = "import './view.kscript' as view\n\
        export view Row(t: string) {\n\
        <k:if t->matches(/>|\\}/)><b>{t->replace(/[>\"}]/, \"-\")}</b></k:if><k:let n = 4 / 2/>{n / 2}\n}\n";
    fs::write(script.0.join("pages.kscript"), pages).unwrap();
    assert_eq!(script.invoke("run", &[], 0)["output"], "<b>a-b</b>1.0");
}

#[test]
fn tools_know_the_type() {
    let catalog = cli(&["describe"], 0).to_string();
    for word in ["regex", "matches", "findAll", "escapeRegex"] {
        assert!(catalog.contains(&format!("\"{word}\"")), "{word}");
    }
    let complete = |marked: &str| {
        let at = marked.find('▏').unwrap();
        let script = Script::new(&marked.replacen('▏', "", 1));
        script.invoke("complete", &[&at.to_string()], 0)["items"].clone()
    };
    assert_eq!(
        complete("fn f() { let p = /a/i; echo p.▏"),
        json!(["pattern", "flags"])
    );
    assert_eq!(complete("fn f(t: string) => t->mat▏"), json!(["matches()"]));
    let groups = "(/(?<year>.)-(?<month>.)/";
    for before in [
        format!("let m = \"x\"->find{groups})\nif m != null {{ echo m."),
        format!("let m = \"x\"->find{groups})\necho m?."),
        format!("for m in \"x\"->findAll{groups}) {{ echo m."),
        format!("echo \"x\"->replace{groups}, fn(m) => m."),
    ] {
        let fields = json!(["text", "start", "end", "groups", "captures"]);
        assert_eq!(complete(&format!("{before}▏")), fields, "{before}");
        let names = complete(&format!("{before}groups.▏"));
        assert_eq!(names, json!(["year", "month"]), "{before}");
    }
    // Another value of the same name is no match.
    for other in [
        "let m = \"x\"->find(/x/)?.text",
        "let m = 3\nlet x = \"x\"->find(/x/)",
    ] {
        assert_eq!(
            complete(&format!("{other}\necho m.▏")),
            json!([]),
            "{other}"
        );
    }
}

#[cfg(feature = "fmt")]
#[test]
fn the_formatter_keeps_a_pattern() {
    let script = Script::new("let  p=/a b/i\necho  4/2/1\n");
    assert_eq!(
        script.invoke("fmt", &["--env", "dev"], 0)["formatted"],
        "let p = /a b/i\necho 4 / 2 / 1\n"
    );
}

/// Parity row 02-111.
#[test]
fn a_pattern_type_gives_what_its_pattern_captured() {
    let s = crate::support::program::Program::new(
        r#"type Size with [string] { pattern: /(?<count>\d+)(?<unit>kb|mb)/ }
type Path with [string] { lower, pattern: "(?<head>a|ab)c" }
struct File { size: Size }
let size: Size = "12mb"
let file = File(size: "3kb")
let path: Path = "ABC"
echo "{size.groups.count} {size.groups.unit} {file.size.groups.unit} {path.groups.head}"
"#,
    );
    s.prints("12 mb kb ab");
    let s = crate::support::program::Program::new(
        "type Size with [string] { pattern: /(?<count>\\d+)/ }\nlet size: Size = \"1\"\necho size.groups.unit\n",
    );
    assert_eq!(s.invoke("check", &[], 3)["code"], "KS_FIELD");
    let s = crate::support::program::Program::new("let size = \"1\"\necho size.groups\n");
    assert_eq!(s.invoke("check", &[], 3)["code"], "KS_FIELD");
}

/// Parity row 03-109.
#[test]
fn a_library_method_on_an_untyped_value_is_told_by_check() {
    let s = crate::support::program::Program::new(
        "import \"./lib.kscript\" as lib\nlet data = '{}'->parseJson()\necho data.items->second()\n",
    )
    .file("lib.kscript", "export fn second(self: list): any => self[1]\n");
    let error = s.invoke("check", &[], 3);
    assert_eq!(error["code"], "KS_METHOD", "{error}");
    assert_eq!(
        error["message"],
        "second is a method of list. Give the value that type, or call lib.second(value)"
    );
}
