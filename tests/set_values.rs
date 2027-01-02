//! A set as a form field, a parameter of `main` and a set of structs.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ks-set-values-{}-{next}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.kscript"), source).unwrap();
        Self(dir)
    }

    fn kscript(&self, args: &[&str]) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        let data = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), data)
    }

    /// The output by `run` and by both kinds of built program, which agree.
    fn everywhere(&self, args: &[&str]) -> String {
        let mut run = vec!["run", "main.kscript"];
        run.extend(args);
        let (status, data) = self.kscript(&run);
        assert_eq!(status, Some(0), "{data}");
        let printed = data["result"]["output"].as_str().unwrap().to_owned();
        for (name, how) in [("fast", &[][..]), ("native", &["--native"])] {
            if !self.0.join(name).exists() {
                let mut build = vec!["build", "main.kscript", "--out", name];
                build.extend(how);
                let (status, data) = self.kscript(&build);
                assert_eq!(status, Some(0), "{data}");
            }
            let output = Command::new(self.0.join(name)).args(args).output().unwrap();
            let built = String::from_utf8(output.stdout).unwrap();
            assert_eq!(built.trim_end(), printed, "{how:?}");
        }
        printed
    }
}

const STRUCTS: &str = r#"struct Size { wide: int, high: int }
struct Item { name: string, price: money, sizes: list<Size> }
let small = Size(wide: 1, high: 2)
let big = Size(wide: 2, high: 1)
let sizes: set<Size> = [big, small, big]
let others: set<Size> = [small, big]
echo sizes
echo sizes == others
echo big in sizes
echo sizes->add(Size(wide: 0, high: 0))
echo sizes->difference([small])
let cheap = Item(name: "a", price: GBP1.00, sizes: [small])
let dear = Item(name: "a", price: GBP2.00, sizes: [small])
let items: set<Item> = [dear, cheap, dear]
echo items.length
struct Picked { tags: set<string>, ids: set<int> }
echo Picked.fromForm({tags: ["b", "a", "b"], ids: "3"})
echo Picked.fromForm({})
"#;

#[test]
fn a_set_of_structs_and_a_set_from_a_form_have_no_repeats() {
    let folder = Folder::new(STRUCTS);
    // Structs are ordered by their fields in the order of the names.
    let expected = "[{wide: 2, high: 1}, {wide: 1, high: 2}]\ntrue\ntrue\n\
                    [{wide: 0, high: 0}, {wide: 2, high: 1}, {wide: 1, high: 2}]\n\
                    [{wide: 2, high: 1}]\n2\n{tags: [a, b], ids: [3]}\n{ids: [], tags: []}";
    assert_eq!(folder.everywhere(&[]), expected);
}

#[test]
fn a_parameter_of_main_can_be_a_set() {
    let folder = Folder::new(
        "fn main(tags: set<string>, ids: set<int> = [3, 1, 3]) {\n    echo \"{tags} {ids}\"\n}\n",
    );
    assert_eq!(folder.everywhere(&["b", "a", "b"]), "[a, b] [1, 3]");
    let named = ["--tags", "b", "--ids", "5", "--ids", "2", "--ids", "5"];
    assert_eq!(folder.everywhere(&named), "[b] [2, 5]");
    let (status, data) = folder.kscript(&["run", "main.kscript", "b", "--ids", "x"]);
    assert_eq!(status, Some(2), "{data}");
    assert_eq!(data["diagnostics"][0]["argument"], "ids", "{data}");
}

#[test]
fn a_struct_without_an_order_is_no_item_of_a_set() {
    for source in [
        "struct F { run: fn(): int }\nlet all: set<F> = []\n",
        "struct F { key: hidden string }\nlet all: set<F> = []\n",
        "struct F { extra: map }\nlet all: set<F> = []\n",
    ] {
        let folder = Folder::new(source);
        let (status, data) = folder.kscript(&["check", "main.kscript"]);
        assert_eq!(status, Some(1), "{source}: {data}");
        assert_eq!(data["diagnostics"][0]["code"], "KS_TYPE", "{data}");
    }
}

#[test]
fn a_hidden_set_from_the_command_line_stays_covered() {
    let folder = Folder::new("fn main(a: hidden set<string>) {\n    echo a\n}\n");
    assert_eq!(folder.everywhere(&["x", "y", "x"]), "<hidden>");
}

#[test]
fn the_deadline_stops_the_sorting_of_a_set_of_structs() {
    // Only a build with the host has `--deadline`. One without it has nothing
    // that stops a sort, so there a smaller set of the same shape is sorted to
    // its end.
    let hosted = cfg!(feature = "host");
    let (length, items) = if hosted { (20000, 4000) } else { (200, 40) };
    let folder = Folder::new(&format!(
        r#"struct P {{ big: list<int>, z: int }}
var big: list<int> = []
var n = 0
while n < {length} {{
    big->push(n)
    n += 1
}}
var all: list<P> = []
n = 0
while n < {items} {{
    all->push(P(big: big, z: n * 7919 % 4001))
    n += 1
}}
let kept: set<P> = all
echo kept.length
"#
    ));
    let began = std::time::Instant::now();
    let (status, data) = folder.kscript(&["run", "main.kscript", "--deadline", "1"]);
    if !hosted {
        assert_eq!(status, Some(2), "{data}");
        assert_eq!(data["diagnostics"][0]["code"], "KS_USAGE", "{data}");
        let (status, data) = folder.kscript(&["run", "main.kscript"]);
        assert_eq!(status, Some(0), "{data}");
        assert_eq!(data["result"]["output"], items.to_string(), "{data}");
        return;
    }
    assert_eq!(status, Some(3), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_TIMEOUT", "{data}");
    let took = began.elapsed();
    assert!(took < std::time::Duration::from_secs(6), "{took:?}");
}

#[test]
fn a_set_and_a_list_are_compared_as_sets() {
    let folder = Folder::new(
        r#"fn same(list: list<string>, set: set<string>): bool => list == set
let s: set<string> = ["a", "b"]
echo s == ["b", "a"]
echo ["b", "a"] == s
echo s == ["a", "a", "b"]
echo s != ["a"]
echo same(["b", "a"], s)
echo ["a"] == ["a", "a"]
let data: list = "[1]"->parseJson()
echo s == data
// Equal to the set in either order, and not to each other as lists.
echo ["a", "b"] == ["b", "a"]
"#,
    );
    assert_eq!(
        folder.everywhere(&[]),
        "true\ntrue\ntrue\ntrue\ntrue\nfalse\nfalse\nfalse"
    );
    let refused =
        Folder::new("let s: set<string> = [\"a\"]\nlet n: list<int> = [1]\necho s == n\n");
    let (status, data) = refused.kscript(&["check", "main.kscript"]);
    assert_eq!(status, Some(1), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_TYPE", "{data}");
}

#[test]
fn a_range_step_of_the_run_counts_either_way_and_0_is_caught() {
    let folder = Folder::new(
        r#"fn steps(from: int, to: int, step: int): list<int> {
    var seen: list<int> = []
    for i in from..to by step { seen->push(i) }
    return seen
}
echo steps(0, 6, 2)
echo steps(5, 0, -2)
echo steps(0, 5, -1)
let by = 2
for i in 5..=1 by -by { echo i }
try { echo steps(0, 3, 0) } catch Argument { echo "caught" }
"#,
    );
    assert_eq!(
        folder.everywhere(&[]),
        "[0, 2, 4]\n[5, 3, 1]\n[]\n5\n3\n1\ncaught"
    );
    let refused = Folder::new("for i in 0..3 by 0 { echo i }\n");
    let (status, data) = refused.kscript(&["check", "main.kscript"]);
    assert_eq!(status, Some(1), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_ARGUMENT", "{data}");
}

#[test]
fn a_list_is_added_to_a_list_and_keeps_the_checks_of_its_place() {
    let folder = Folder::new(
        r#"type Small with [int] { max: 5 }
echo [1, 2] + [3]
var xs: list<int> = [1]
xs += [2]
echo xs
var small: list<Small> = [1]
let more: list<int> = [2]
small += more
echo small
"#,
    );
    assert_eq!(folder.everywhere(&[]), "[1, 2, 3]\n[1, 2]\n[1, 2]");
    // The result is checked again where it is not the very same list type.
    for store in ["small += bad", "small = small + bad"] {
        let broken = Folder::new(&format!(
            "type Small with [int] {{ max: 5 }}\nvar small: list<Small> = [1]\nlet bad: list<int> = [9]\n{store}\necho small\n"
        ));
        let (status, data) = broken.kscript(&["run", "main.kscript"]);
        assert_eq!(status, Some(3), "{data}");
        assert_eq!(data["diagnostics"][0]["code"], "KS_REFINEMENT", "{data}");
    }
    for (source, code) in [
        ("let a = [1] + 2\n", "KS_OPERATOR"),
        (
            "let a: list<int> = [1]\nlet b: list<string> = [\"a\"]\nlet c = a + b\n",
            "KS_TYPE",
        ),
        ("let s: set<int> = [1]\nlet c = s + [2]\n", "KS_OPERATOR"),
    ] {
        let (status, data) = Folder::new(source).kscript(&["check", "main.kscript"]);
        assert_eq!(status, Some(1), "{source}{data}");
        assert_eq!(data["diagnostics"][0]["code"], code, "{source}{data}");
    }
}

#[test]
fn two_currencies_of_the_run_are_caught_as_type() {
    let folder = Folder::new(
        r#"fn add(a: money, b: money): money => a + b
let a: money = "GBP1"
let b: money = "EUR1"
try { echo a + b } catch Type { echo "caught" }
try { echo add(a, b) } catch err { echo "{err.type} {err.code}" }
echo add(a, b) catch => "value form"
"#,
    );
    assert_eq!(
        folder.everywhere(&[]),
        "caught\nType KS_CURRENCY\nvalue form"
    );
    // Uncaught, and under a `catch` that names another mistake, it stops.
    let stops = Folder::new(
        "let a: money = \"GBP1\"\nlet b: money = \"EUR1\"\ntry { echo a - b } catch Math { echo 1 }\n",
    );
    let (status, data) = stops.kscript(&["run", "main.kscript"]);
    assert_eq!(status, Some(3), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_CURRENCY", "{data}");
    // A `finally` runs on the way out and the code stays.
    let tidies = Folder::new(
        "let a: money = \"GBP1\"\nlet b: money = \"EUR1\"\ntry { echo a + b } finally { echo \"tidied\" }\n",
    );
    let (status, data) = tidies.kscript(&["run", "main.kscript"]);
    assert_eq!(status, Some(3), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_CURRENCY", "{data}");
}

const REFUSED: &str = r#"type Pages with [int] { min: 1 }
struct Book { pages: Pages, title: string = "x" }
struct Secret { pin: hidden string with { min: 4 } }
fn take(p: Pages) => p
fn n(): int => 0
fn deep() {
  let p: Pages = n()
  return p
}
"#;

#[test]
fn a_rule_that_refuses_a_value_of_the_run_is_caught() {
    // A binding, a parameter, a constructor, `->set`, a store, a list and a
    // call that holds the check inside it.
    let tries = [
        "let p: Pages = n()\n  echo p",
        "echo take(n())",
        "echo Book(pages: n())",
        "var b = Book(pages: 1)\n  b->set(\"pages\", n())\n  echo b.pages",
        "var p: Pages = 2\n  p = n()\n  echo p",
        "let l: list<Pages> = [n()]\n  echo l",
        "var l: list<Pages> = []\n  l->push(n())\n  echo l",
        "echo Secret(pin: \"a{n()}\")",
        "deep()",
    ];
    let mut source = REFUSED.to_owned();
    for body in tries {
        source.push_str(&format!(
            "try {{\n  {body}\n}} catch Type {{ echo \"{{err.code}} {{err.rule}}\" }}\n"
        ));
    }
    let expected = vec!["KS_REFINEMENT min"; tries.len()].join("\n");
    assert_eq!(Folder::new(&source).everywhere(&[]), expected);
}

#[test]
fn a_refused_rule_that_nothing_takes_keeps_its_code() {
    for rest in [
        "deep()\ntry { echo 1 } catch { echo 2 }\n",
        "try { deep() } finally { echo \"tidied\" }\n",
        "try { deep() } catch Math { echo 1 }\n",
        "try { echo Secret(pin: \"a{n()}\") } catch Validation { echo 1 }\n",
    ] {
        let folder = Folder::new(&format!("{REFUSED}{rest}"));
        let (status, data) = folder.kscript(&["run", "main.kscript"]);
        assert_eq!(status, Some(3), "{rest}{data}");
        let said = &data["diagnostics"][0];
        assert_eq!(said["code"], "KS_REFINEMENT", "{rest}{data}");
        // No value of the run is in the failure.
        assert!(!data.to_string().contains("a0"), "{data}");
    }
}

/// A type, a text that does not fit it and the code that says so.
const MISFITS: [(&str, &str, &str); 9] = [
    ("email", "x", "KS_EMAIL"),
    ("uuid", "x", "KS_UUID"),
    ("date", "x", "KS_DATE"),
    ("money", "x", "KS_MONEY"),
    // A duration without a unit is read as a number first.
    ("duration", "x", "KS_DECIMAL"),
    ("handle", "x", "KS_HANDLE"),
    ("semver", "x", "KS_SEMVER"),
    ("Colour", "x", "KS_ENUM"),
    ("Code", "x", "KS_REFINEMENT"),
];
const NAMED: &str = "enum Colour { red, blue }\ntype Code with [string] { min: 2 }\n";

#[test]
fn a_value_that_does_not_fit_its_type_is_caught_and_a_written_one_refused() {
    let mut source = NAMED.to_owned();
    let mut expected = vec![];
    for (at, (ty, bad, code)) in MISFITS.iter().enumerate() {
        source.push_str(&format!(
            "fn f{at}(s: string) {{\n  let v: {ty} = s\n  echo v\n}}\ntry {{ f{at}(\"{bad}\") }} catch Type {{ echo err.code }}\n"
        ));
        expected.push(*code);
        // Uncaught, it keeps its code.
        let uncaught = Folder::new(&format!(
            "{NAMED}fn f(s: string) {{\n  let v: {ty} = s\n  echo v\n}}\ntry {{ echo 1 }} catch {{ echo 2 }}\nf(\"{bad}\")\n"
        ));
        let (status, data) = uncaught.kscript(&["run", "main.kscript"]);
        assert_eq!(status, Some(3), "{ty}{data}");
        assert_eq!(data["diagnostics"][0]["code"], *code, "{ty}{data}");
        let written = Folder::new(&format!("{NAMED}let v: {ty} = \"{bad}\"\necho v\n"));
        let (status, data) = written.kscript(&["check", "main.kscript"]);
        assert_eq!(status, Some(1), "{ty}{data}");
        assert_eq!(data["diagnostics"][0]["code"], *code, "{ty}{data}");
    }
    assert_eq!(Folder::new(&source).everywhere(&[]), expected.join("\n"));
}

#[test]
fn a_refused_constructor_argument_says_which_field() {
    let folder = Folder::new(
        r#"struct Guest { name: string with { min: 2 }, mail: email }
fn make(n: string, m: string) => Guest(name: n, mail: m)
fn bind(n: string, m: string) {
  let g: Guest = {name: n, mail: m}
  return g
}
for run in [fn() => make("a", "a@b.co"), fn() => bind("a", "a@b.co")] {
  try { run() } catch Type { echo "{err.code} {err.path} {err.errors[0].path}" }
}
try { make("ab", "no") } catch Type { echo "{err.code} {err.path}" }
"#,
    );
    assert_eq!(
        folder.everywhere(&[]),
        "KS_REFINEMENT name name\nKS_REFINEMENT name name\nKS_EMAIL mail"
    );
}

#[test]
fn a_caught_currency_failure_says_which_of_the_two_it_is() {
    let folder = Folder::new(
        r#"fn read(s: string): money => s
let a: money = "GBP1"
let b: money = "EUR1"
try { echo a + b } catch err { echo err.message }
try { echo a - b } catch err { echo err.message }
try { echo read("XYZ1") } catch err { echo err.message }
"#,
    );
    assert_eq!(
        folder.everywhere(&[]),
        "These amounts have different currencies\n\
         These amounts have different currencies\n\
         This is not a currency code"
    );
}

#[test]
fn a_method_that_fails_after_it_changed_this_leaves_the_value_as_it_was() {
    let folder = Folder::new(
        r#"type Small with [int] { max: 5 }
struct Box {
  n: int = 1,
  fn bump(by: int): Small {
    this = Box(n: this.n + by)
    return this.n
  }
  fn store(by: int) {
    this = Box(n: this.n + by)
    let s: Small = this.n
  }
}
var b = Box()
try { echo b->bump(9) } catch Type { echo b.n }
try { b->bump(9) } catch Type { echo b.n }
try { b->store(9) } catch Type { echo b.n }
"#,
    );
    assert_eq!(folder.everywhere(&[]), "1\n1\n1");
}

#[test]
fn a_caught_currency_failure_quotes_nothing_of_a_hidden_value() {
    let folder = Folder::new(
        r#"struct Card { total: hidden money }
fn read(s: hidden string): money => s->reveal()
fn card(s: hidden string) => Card(total: s->reveal())
let s: hidden string = "SEC7199"
try { echo read(s) } catch err { echo err }
try { echo card(s) } catch err { echo err }
"#,
    );
    let said = folder.everywhere(&[]);
    assert!(said.contains("This is not a currency code"), "{said}");
    assert!(!said.contains("SEC") && !said.contains("7199"), "{said}");
}

/// A program that changes typed values in place, and what it does after a
/// refused addition. Each is as it was.
const GROWING: &str = r#"type Small with [int] { max: 5 }
struct Row { n: Small }
fn any_of(x: any): any => x
var l: list<Small> = [1]
var s: set<int> = [1]
var m: map<Small> = {a: 1}
var r = Row(n: 1)
"#;

#[test]
fn a_refused_addition_is_caught_and_leaves_the_value_as_it_was() {
    let changes = [
        "l->push(any_of(9))",
        "l->prepend(any_of(9))",
        "l->insert(0, any_of(9))",
        "l->replaceAt(0, any_of(9))",
        "l[0] = any_of(9)",
        "l += [any_of(9)]",
        "l = l->push(any_of(9))",
        "s->add(any_of(\"x\"))",
        "m->set(\"b\", any_of(9))",
        "m[\"b\"] = any_of(9)",
        "m->merge({b: any_of(9)})",
        "r->set(\"n\", any_of(9))",
    ];
    let mut source = GROWING.to_owned();
    for change in changes {
        source.push_str(&format!(
            "try {{\n  {change}\n}} catch Type {{ echo \"{{err.code}} {{l}} {{s}} {{m->keys()}} {{r.n}}\" }}\n"
        ));
    }
    let expected: Vec<String> = changes
        .iter()
        .map(|change| {
            // A set here has no rule of its own to break, only a type.
            let code = match change.starts_with("s->") {
                true => "KS_TYPE",
                false => "KS_REFINEMENT",
            };
            format!("{code} [1] [1] [a] 1")
        })
        .collect();
    assert_eq!(Folder::new(&source).everywhere(&[]), expected.join("\n"));
}

/// A handler must not make an update copy what it changes, which would make a
/// loop of updates cost the square of its length. The check after an update in
/// place is the same instruction with a handler as without.
#[test]
fn a_handler_leaves_the_check_of_an_update_in_place_as_it_was() {
    let loops = "type Small with [int] { max: 5 }\nvar l: list<Small> = []\nvar s: set<int> = []\nfor i in 0..9 {\n  l->push(i % 5)\n  s->add(i % 5)\n}\n";
    let after_methods = |source: &str| {
        let folder = Folder::new(source);
        let (status, data) = folder.kscript(&["bytecode", "main.kscript"]);
        assert_eq!(status, Some(0), "{data}");
        let ops: Vec<String> = data["result"]["bodies"][0]["instructions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|at| at["op"].as_str().unwrap().to_owned())
            .collect();
        ops.windows(2)
            .filter(|pair| pair[0].starts_with("Method"))
            .map(|pair| pair[1].split('(').next().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let plain = after_methods(loops);
    assert_eq!(plain, ["Refine", "Refine"]);
    let handled = format!("{loops}try {{ echo 1 }} catch {{ echo 2 }}\n");
    assert_eq!(after_methods(&handled), plain);
}

const BOUNDED: &str = r#"type Few with [list<int>] { max: 3, min: 2 }
type Mails with [list<email>] { max: 1 }
struct Room { cap: int, used: int
    rule used <= cap else "over" }
fn d(x: any): any => x
var v: Few = [1, 2, 3]
var low: Few = [1, 2]
var mails: Mails = ["a@b.co"]
var r = Room(cap: 3, used: 1)
var m: map<Few> = {a: [1, 2, 3]}
var l: list<Few> = [[1, 2]]
var rooms: map<Room> = {a: Room(cap: 3, used: 1)}
var row: list<Room> = [Room(cap: 3, used: 1)]
var full: map<Few> = {a: [1, 2]}
"#;

/// A method that breaks a rule of the whole value may hold the only copy of
/// it, so the program stops, as it did without a handler. A handler that took
/// it would find the variable empty.
#[test]
fn a_write_that_breaks_a_rule_of_the_whole_value_stops_the_program() {
    for write in [
        "v->push(d(4))",
        "v = v->push(d(4))",
        "v->insert(0, d(4))",
        "mails->push(d(\"c@d.co\"))",
        "low->pop()",
        "low->removeAt(d(0))",
        "low = low->take(d(1))",
        "r->set(\"used\", d(4))",
        "r = r->merge(d({used: 4}))",
        "m.a->push(d(4))",
        "l[0]->pop()",
        "full.a->pop()",
        "rooms.a->set(\"used\", d(4))",
        "rooms.a->merge(d({used: 4}))",
        "row[0]->set(\"used\", d(4))",
        "row[0]->merge(d({used: 4}))",
    ] {
        let folder = Folder::new(&format!(
            "{BOUNDED}try {{\n  {write}\n}} catch {{ echo \"caught\" }} finally {{ echo \"after\" }}\necho v\n"
        ));
        let (status, data) = folder.kscript(&["run", "main.kscript"]);
        assert_eq!(status, Some(3), "{write}{data}");
        let code = &data["diagnostics"][0]["code"];
        assert_eq!(code, "KS_REFINEMENT", "{write}{data}");
        for (name, how) in [("fast", &[][..]), ("native", &["--native"])] {
            let mut build = vec!["build", "main.kscript", "--out", name];
            build.extend(how);
            let (status, data) = folder.kscript(&build);
            assert_eq!(status, Some(0), "{write}{data}");
            let output = Command::new(folder.0.join(name)).output().unwrap();
            assert_eq!(output.status.code(), Some(3), "{write}{how:?}{output:?}");
            let printed = String::from_utf8_lossy(&output.stdout);
            assert!(!printed.contains("caught"), "{write}{how:?}{printed}");
        }
    }
}
