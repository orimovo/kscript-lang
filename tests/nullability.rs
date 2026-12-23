//! `T?` narrows to `T` after a null check and is rejected anywhere else.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Script(PathBuf);
impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-null-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("main.test.kscript");
        fs::write(&path, source).unwrap();
        Self(path)
    }
    fn call(&self, action: &str) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args([action, self.0.to_str().unwrap(), "--json"])
            .output()
            .unwrap();
        let text = if out.stdout.is_empty() {
            out.stderr
        } else {
            out.stdout
        };
        serde_json::from_slice(&text)
            .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&text)))
    }
}
impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0.parent().unwrap());
    }
}

const TYPES: &str = "interface Book { title: string, note?: string }
fn book(): Book? => { title: \"Dune\" }
fn maybe(n: int?): int? => n
";

fn runs(cases: &[(&str, &str)]) {
    for (program, expected) in cases {
        let script = Script::new(&format!("{TYPES}{program}"));
        let result = script.call("run");
        assert_eq!(result["result"]["output"], *expected, "{program}\n{result}");
    }
}

fn rejects(code: &str, cases: &[&str]) {
    for program in cases {
        let script = Script::new(&format!("{TYPES}{program}"));
        let result = script.call("check");
        assert_eq!(
            result["diagnostics"][0]["code"], code,
            "{program}\n{result}"
        );
    }
}

#[test]
fn a_null_check_narrows() {
    runs(&[
        ("let b = book()\nif b != null { echo b.title }", "Dune"),
        ("let b = book()\nif null != b { echo b.title }", "Dune"),
        (
            "let b = book()\nif b == null { echo \"none\" } else { echo b.title }",
            "Dune",
        ),
        (
            "fn title(): string {\nlet b = book()\nif b == null { return \"none\" }\nreturn b.title\n}\necho title()",
            "Dune",
        ),
        (
            "let b = book()\nif b == null { throw \"none\" }\necho b.title",
            "Dune",
        ),
        (
            "for i in 0..2 { let n = maybe(i)\nif n == null { continue }\necho n + 1 }",
            "1\n2",
        ),
        (
            "let n = maybe(1)\nif n != null and n > 0 { echo n + 1 }",
            "2",
        ),
        (
            "let n = maybe(1)\nif n == null or n < 0 { echo 0 } else { echo n + 1 }",
            "2",
        ),
        ("let n = maybe(1)\nif not (n == null) { echo n + 1 }", "2"),
        (
            "let n = maybe(1)\nlet m = maybe(2)\nif n == null or m == null { throw \"none\" }\necho n + m",
            "3",
        ),
        ("let n = maybe(1)\necho n != null ? n + 1 : 0", "2"),
        ("let n = maybe(1)\necho n == null ? 0 : n + 1", "2"),
        (
            "var n = maybe(1)\nwhile n != null { echo n + 1\nn = null }",
            "2",
        ),
        ("let n = maybe(1)\nassert(n != null)\necho n + 1", "2"),
        (
            "var n = maybe(null)\nif n == null { n = 5 }\necho n + 1",
            "6",
        ),
        ("var n = maybe(1)\nif n != null { n += 1\necho n + 1 }", "3"),
        (
            "let b = book()\nif b != null and b.note != null { echo b.note->upper() } else { echo b?.title }",
            "Dune",
        ),
        (
            "let b = book()\nif b?.title != null { echo b.title->upper() }",
            "DUNE",
        ),
        (
            "let n = maybe(1)\nif n != null { let f = fn(x: int) => x + n\necho f(1) }",
            "2",
        ),
        (
            "let n = maybe(1)\nif n != null { echo [1, 2]->map(fn(x: int) => x + n)->join(\",\") }",
            "2,3",
        ),
    ]);
}

#[test]
fn coalesce_keeps_the_left_type() {
    runs(&[
        ("let b = book() ?? throw \"none\"\necho b.title", "Dune"),
        ("let n = maybe(1) ?? throw \"none\"\necho n + 1", "2"),
        ("let n = maybe(null) ?? 4\necho n + 1", "5"),
        ("let n = maybe(null) ?? maybe(null) ?? 4\necho n + 1", "5"),
    ]);
    runs(&[("let b = book() ?? {title: \"x\"}\necho b.title", "Dune")]);
    rejects(
        "KS_FIELD",
        &[
            "let b = book() ?? throw \"none\"\necho b.titel",
            "let b = book() ?? {}\necho b",
            "let b = book() ?? {note: \"n\"}\necho b",
            "let b = book() ?? {title: \"x\"}\necho b.titel",
        ],
    );
    rejects(
        "KS_NULLABLE",
        &[
            "echo (maybe(1) ?? maybe(2)) + 1",
            "echo (maybe(1) ?? null) + 1",
        ],
    );
}

#[test]
fn an_unnarrowed_nullable_is_rejected() {
    rejects(
        "KS_NULLABLE",
        &[
            // Operators.
            "let a: int? = null\necho a + 1",
            "let a: int? = null\necho 1 < a",
            "let a: int? = null\necho -a",
            "let a: string? = null\necho \"x\" + a",
            "let a: int? = null\nfor i in 0..a { echo i }",
            "var a: int? = 1\na += 1",
            "var a = 1\na += maybe(1)",
            "let a: list? = null\necho 1 in a",
            // Methods, indexing, iteration and calls.
            "let a: string? = null\necho a->upper()",
            "let a: string? = null\necho \"x\"->contains(a)",
            "let a: list? = null\necho a[0]",
            "let a: map? = null\necho a[\"k\"]",
            "let a: list? = null\nfor x in a { echo x }",
            "let a: list? = null\necho a->map(fn(x) => x)",
            "let a: function? = null\necho a()",
            // Arguments, bindings, returns, conditions and fields.
            "fn f(n: int) => n\nlet a: int? = null\necho f(a)",
            "let a: int? = null\nlet b: int = a",
            "var b = 1\nb = maybe(1)",
            "fn f(): int => maybe(1)",
            "let a: bool? = null\nif a { echo 1 }",
            "let a: bool? = null\necho not a",
            "let a: bool? = null\necho a and true",
            "fn f(b: Book) => b.title\necho f(book())",
            "interface Shelf { size: int }\nlet s: Shelf = { size: maybe(1) }",
        ],
    );
}

#[test]
fn a_narrowing_ends_when_it_can_no_longer_hold() {
    rejects(
        "KS_NULLABLE",
        &[
            // Only the checked branch is narrowed.
            "let n = maybe(1)\nif n != null { echo n }\necho n + 1",
            "let n = maybe(1)\nif n != null { echo n } else { echo n + 1 }",
            "let n = maybe(1)\nif n == null { echo 0 }\necho n + 1",
            "let n = maybe(1)\nif n != null or true { echo n + 1 }",
            "let n = maybe(1)\nif not (n != null and true) { echo n + 1 }",
            // Reassignment.
            "var n = maybe(1)\nif n != null { n = null\necho n + 1 }",
            "var n = maybe(1)\nif n != null { n = maybe(2)\necho n + 1 }",
            "var n = maybe(1)\nif n == null { throw \"x\" }\nif true { n = null }\necho n + 1",
            "var n = maybe(1)\nif n == null { throw \"x\" }\nfor i in 0..2 { echo n + 1\nn = null }",
            "var n = maybe(1)\nif n == null { throw \"x\" }\nvar i = 0\nwhile i < 2 { echo n + 1\nn = null\ni += 1 }",
            "var n = maybe(1)\nif n == null { throw \"x\" }\ntry { n = null\nthrow \"y\" } catch e { echo n + 1 }",
            // A local function can reassign, directly or inside a loop.
            "fn go() {\nvar n = maybe(1)\nfn clear() { n = null\nreturn 0 }\nif n != null { clear()\necho n + 1 }\n}\ngo()",
            "fn go() {\nvar n = maybe(1)\nfn clear() { n = null\nreturn 0 }\nif n == null { return }\nfor i in 0..2 { echo n + 1\nclear() }\n}\ngo()",
            "fn go() {\nvar n = maybe(1)\nfn clear(): bool { n = null\nreturn true }\nif n != null and clear() { echo n + 1 }\n}\ngo()",
            "fn go() {\nvar n = maybe(1)\nif n == null { return }\n[1, 2]->map(fn(i: int) { echo n + i\nn = null\nreturn i })\n}\ngo()",
            // A check inside an inlined function proves nothing to its caller.
            "fn need(v: int) => v\nfn go() {\nlet x = maybe(null)\nfn g(): bool { if x == null { throw \"no\" }\nreturn true }\nlet r = false and g()\nneed(x)\n}\ngo()",
            "fn go() {\nlet x = maybe(null)\nlet _ = []->map(fn(v: int) { if x == null { throw \"no\" }\nreturn v })\necho x + 1\n}\ngo()",
            "fn go() {\nlet x = maybe(null)\nfn f(): int { if x == null { return 0 }\nreturn 1 }\nf()\necho x + 1\n}\ngo()",
            "fn go() {\nvar x = maybe(1)\nif x == null { return }\nfn f(): int { if true { x = null\nreturn 0 }\nreturn 1 }\nf()\necho x + 1\n}\ngo()",
            // Nor does an assert that may not run.
            "let n = maybe(null)\nlet r = false ? assert(n != null) : null\necho n + 1",
            // A new binding of the same name starts nullable.
            "let n = maybe(1)\nif n != null { let m = 1 }\nif true { let n = maybe(2)\necho n + 1 }",
            // A function value copies the declared type.
            "let n = maybe(1)\nif n != null { let f: function = fn() => n + 1\necho f() }",
        ],
    );
}

#[test]
fn a_required_alternative_is_present() {
    runs(&[(
        "fn pick(add|remove: string): string => add ?? remove\necho pick(remove: \"r\")",
        "r",
    )]);
    rejects(
        "KS_NULLABLE",
        &[
            "fn pick(add|remove: string): string => add",
            "fn pick(add|remove?: string): string => add ?? remove",
            "fn pick(add|remove: string, mode|kind: string): string => add ?? mode",
        ],
    );
}

#[test]
fn null_stays_usable_where_it_is_allowed() {
    runs(&[
        ("let a: int? = null\necho a == null", "true"),
        ("let a: int? = null\necho a != 1", "true"),
        ("let a: int? = null\nlet b: any = a\necho b ?? 2", "2"),
        ("fn f(n: int?) => n ?? 3\necho f(maybe(null))", "3"),
        ("let a: int? = null\necho \"{a}\"", "null"),
        ("echo [1]->push(maybe(null))->join(\",\")", "1,null"),
        (
            "echo {a: 1}->set(\"b\", maybe(null))->keys()->join(\",\")",
            "a,b",
        ),
        // A declared boundary checks the value at run time.
        ("let n: int = maybe(null) catch => 7\necho n + 1", "8"),
    ]);
}

#[test]
fn an_element_write_respects_nullability() {
    rejects(
        "KS_NULLABLE",
        &[
            "var xs = [1]\nxs[maybe(0)] = 2",
            "var xs = [1]\nxs[maybe(0)] += 2",
            "var m = { \"a\": 1 }\nlet k: string? = null\nm[k] = 2",
            "fn pick(): list<int>? => null\nvar xs = pick()\nxs[0] = 1",
        ],
    );
    runs(&[
        (
            "var xs = [1]\nlet i = maybe(0)\nif i != null { xs[i] = 2 }\necho xs[0]",
            "2",
        ),
        (
            "fn pick(): list<int>? => [1]\nvar xs = pick()\nif xs != null {\n for i in [4, 5] { xs[0] = i }\n echo xs[0]\n}",
            "5",
        ),
        (
            "fn pick(): list<int>? => [1]\nvar xs = pick()\nif xs != null {\n xs[0] = 3\n echo xs[0]\n}",
            "3",
        ),
    ]);
}

#[test]
fn a_hidden_value_follows_the_same_rule() {
    rejects(
        "KS_NULLABLE",
        &[
            "fn f(s: hidden string?) {\n let t: string = s->reveal()\n}",
            "fn take(s: hidden string) => 1\nfn f(s: hidden string?) => take(s)",
        ],
    );
    runs(&[(
        "echo null->hide() == null and not null->isHidden() and null->reveal() == null",
        "true",
    )]);
    runs(&[(
        "fn f(s: hidden string?): string {\n if s == null { return \"none\" }\n return s->reveal()\n}\necho f(\"shown\")",
        "shown",
    )]);
}
