//! Lists and maps are values. A changing method may reuse the object only when
//! nothing else can see it, so every way to hold a second handle is tried here,
//! on the VM and in both kinds of built application.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn project(label: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ks-in-place-{}-{label}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("main.kscript"), source).unwrap();
    dir
}

fn kscript(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// How the program ends on each backend: the VM, then each build.
fn everywhere(label: &str, source: &str) -> Vec<Output> {
    let dir = project(label, source);
    let mut found = vec![kscript(&dir, &["run", "main.kscript"])];
    for kind in ["--native", "--fast"] {
        if kind == "--fast" && !cfg!(feature = "fast-build") {
            continue;
        }
        found.push(built(&dir, label, kind));
    }
    fs::remove_dir_all(&dir).unwrap();
    found
}

fn built(dir: &Path, label: &str, kind: &str) -> Output {
    let binary = format!("app{kind}{}", std::env::consts::EXE_SUFFIX);
    let build = kscript(dir, &["build", "main.kscript", "--out", &binary, kind]);
    assert!(build.status.success(), "{label} {kind}: {build:?}");
    Command::new(dir.join(&binary)).output().unwrap()
}

fn prints(label: &str, source: &str, expected: &[&str]) {
    for (at, run) in everywhere(label, source).iter().enumerate() {
        assert!(run.status.success(), "{label} {at}: {run:?}");
        let mut text = String::from_utf8(run.stdout.clone()).unwrap();
        if at == 0 {
            let reply: serde_json::Value = serde_json::from_str(&text).unwrap();
            text = reply["result"]["output"].as_str().unwrap().to_owned();
        }
        assert_eq!(text.lines().collect::<Vec<_>>(), expected, "{label} {at}");
    }
}

// Keep the original top-level VM programs. For batched native tests, build
// one executable and start a fresh process per case so each failure is observed.
fn fail_cases(label: &str, declarations: &str, cases: &[String], code: &str) {
    let check = |at: usize, kind: &str, run: Output| {
        assert!(!run.status.success(), "{label} {at} {kind}: {run:?}");
        let text = [&run.stdout[..], &run.stderr[..]].concat();
        let text = String::from_utf8(text).unwrap();
        assert!(text.contains(code), "{label} {at} {kind}: {text}");
    };
    if !crate::support::batch_explicit_native() {
        for (at, case) in cases.iter().enumerate() {
            for (kind, run) in ["vm", "native", "fast"]
                .into_iter()
                .zip(everywhere(label, &format!("{declarations}{case}")))
            {
                check(at, kind, run);
            }
        }
        return;
    }

    let mut source = format!("{declarations}fn main(which: int) {{\n");
    for (at, case) in cases.iter().enumerate() {
        let dir = project(label, &format!("{declarations}{case}"));
        check(at, "vm", kscript(&dir, &["run", "main.kscript"]));
        if cfg!(feature = "fast-build") {
            check(at, "fast", built(&dir, label, "--fast"));
        }
        fs::remove_dir_all(&dir).unwrap();
        source.push_str(&format!("if which == {at} {{\n{case}\n}}\n"));
    }
    source.push_str("}\n");
    let dir = project(label, &source);
    let binary = format!("app{}", std::env::consts::EXE_SUFFIX);
    let build = kscript(
        &dir,
        &["build", "main.kscript", "--out", &binary, "--native"],
    );
    assert!(build.status.success(), "{label}: {build:?}");
    for at in 0..cases.len() {
        let run = Command::new(dir.join(&binary))
            .arg(at.to_string())
            .output()
            .unwrap();
        check(at, "native", run);
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_second_name_keeps_what_it_was_given() {
    prints(
        "names",
        r#"var xs = [1, 2, 3]
let before = xs
xs = xs->push(4)
let pushed = xs
xs = xs->prepend(0)
xs = xs->insert(1, 9)
xs = xs->removeAt(0)
xs = xs->replaceAt(0, 7)
xs = xs->take(2)
echo before
echo pushed
echo xs
var m = {a: 1, b: 2}
let first = m
m = m->set('c', 3)
let second = m
m = m->remove('a')
m = m->merge({b: 5, d: 6})
echo first
echo second
echo m
"#,
        &[
            "[1, 2, 3]",
            "[1, 2, 3, 4]",
            "[7, 1]",
            "{a: 1, b: 2}",
            "{a: 1, b: 2, c: 3}",
            "{b: 5, c: 3, d: 6}",
        ],
    );
}

#[test]
fn nested_functions_and_captured_values_are_not_changed() {
    prints(
        "captured",
        r#"fn grow(xs: list<int>): list<int> {
    var out = xs
    out = out->push(99)
    return out
}
var xs = [1]
let show = [fn() => xs]
let grown = grow(xs)
xs = xs->push(2)
echo xs
echo grown
echo show[0]()
var rows = []
var row = [0]
for i in 1..4 {
    rows = rows->push(row)
    row = row->push(i)
}
echo rows
var self = [1]
self = self->push(self)
self = self->push(self)
echo self
var box = {xs: [1], ys: [2]}
let held = box.xs
let whole = box
box.xs = box.xs->push(3)
box.xs = box.xs->push(4)
box.ys = box.ys->push(5)
echo held
echo whole
echo box
"#,
        &[
            "[1, 2]",
            "[1, 99]",
            "[1]",
            "[[0], [0, 1], [0, 1, 2]]",
            "[1, [1], [1, [1]]]",
            "[1]",
            "{xs: [1], ys: [2]}",
            "{xs: [1, 3, 4], ys: [2, 5]}",
        ],
    );
}

#[test]
fn typed_lists_check_what_is_added_or_changed() {
    let row = "struct Row { n: int }\n";
    let rows = "var xs: list<Row> = [{n: 1}]\n";
    prints(
        "typed",
        &format!(
            "{row}{rows}let first = xs\nxs = xs->push({{n: 2}})\nxs = xs->push({{n: 3}})\n\
             xs = xs->replaceAt(0, {{n: 9}})\nxs = xs->removeAt(1)\necho first\necho xs\n\
             var ns: list<int> = [1]\nns = ns->push(2)\nns = ns->insert(0, 0)\necho ns\n"
        ),
        &["[{n: 1}]", "[{n: 9}, {n: 3}]", "[0, 1, 2]"],
    );
    // The checked items move or change under a list that was already checked.
    let mut cases = Vec::new();
    for change in [
        "xs = xs->push(bad)",
        "xs = xs->prepend(bad)",
        "xs = xs->insert(0, bad)",
        "xs = xs->replaceAt(0, bad)",
        "var free: any = xs\nfree = free->replaceAt(0, bad)\nxs = free",
        "var free: any = xs\nfree[0] = bad\nxs = free",
    ] {
        let source = format!(
            "{rows}xs = xs->push({{n: 2}})\nlet bad: any = {{n: 'text'}}\n\
             try {{\n{change}\n}} catch Type => echo 'caught'\necho xs\n"
        );
        let plain = source
            .replace("list<Row>", "list<int>")
            .replace("{n: 1}", "1")
            .replace("{n: 2}", "2")
            .replace("{n: 'text'}", "'text'");
        cases.extend([(source, "[{n: 1}, {n: 2}]"), (plain, "[1, 2]")]);
    }
    // A handler takes the refused item, and the list is as it was.
    for (source, kept) in cases {
        prints("bad-items", &format!("{row}{source}"), &["caught", kept]);
    }
}

#[test]
fn a_size_that_is_kept_still_stops_at_the_limit() {
    // Seven thousand times the same text is more than 2 GB to render.
    let big = "let big = 'x'->repeat(300000)\n";
    let mut cases = Vec::new();
    for change in [
        "var xs = []\nfor i in 1..7200 { xs = xs->push(big) }",
        "var xs = []\nfor i in 1..7200 { xs = xs->prepend(big) }",
        "var xs = 0..7200\nfor i in 0..7200 { xs = xs->replaceAt(i, big) }",
        "var m = {}\nfor i in 1..7200 { m = m->set(\"k{i}\", big) }",
        "var m = {xs: []}\nfor i in 1..7200 { try { m.xs = m.xs->push(big) } catch any => echo 1 }",
        "var m = {a: []}\nvar xs = [big, big]\nfor i in 1..7200 { m.a = xs\nxs = xs->push(1)\nm = m->set(\"k{i}\", xs) }",
        "var xs = []\nfor i in 1..80 { xs = [xs]->push(1) }",
        "var xs = []\nfor i in 1..80 { xs = xs->push(xs) }",
        // A hidden entry adds a level to whatever replaces it.
        "var a: any = [1->hide()]\nfor i in 0..40 {\na[0] = a\na = a->push(1)\n}",
        "var m: any = {k: 1->hide()}\nfor i in 0..40 {\nm.k = m\nm = m->set('n', 1)\n}",
    ] {
        cases.push(format!("{big}{change}\necho 'end'\n"));
    }
    fail_cases("limits", "", &cases, "KS_VALUE_LIMIT");
    // Taking items out makes room again.
    prints(
        "room",
        &format!(
            "{big}var xs = []\nvar m = {{}}\nfor i in 1..30 {{\nxs = xs->push(big)\n\
             xs->pop()\nxs = xs->push(big)->removeAt(0)\nxs = xs->push(big)->take(0)\n\
             m = m->set('k', big)\nm = m->merge({{k: 1, j: big}})\nm = m->remove('j')\n}}\n\
             echo xs.length\necho m\n"
        ),
        &["0", "{k: 1}"],
    );
}

#[test]
fn a_hidden_entry_stays_hidden() {
    prints(
        "hidden",
        "var m = {pin: 1->hide(), n: 1}\nm = m->set('pin', 4711)\nm = m->merge({pin: 4712})\n\
         m = m->set('n', 2)\necho m.pin->isHidden()\necho m.n\n\
         var xs = [1->hide()]\nxs = xs->push(4713->hide())\necho xs->first()->isHidden()\n\
         echo xs->last()->isHidden()\n",
        &["true", "2", "true", "true"],
    );
}

#[test]
fn parallel_entries_change_only_their_own_copy() {
    prints(
        "parallel",
        "fn grow(xs: list<int>, n: int): list<int> {\nvar out = xs\n\
         for i in 1..4 { out = out->push(i * n) }\nreturn out\n}\n\
         var xs = [0]\nxs = xs->push(1)\nlet given = xs\nlet r = parallel { a: grow(given, 1), b: grow(given, 10) }\n\
         xs = xs->push(2)\necho r.a\necho r.b\necho xs\n",
        &["[0, 1, 1, 2, 3]", "[0, 1, 10, 20, 30]", "[0, 1, 2]"],
    );
}

/// The same random changes on a list nothing else holds and on one that is
/// always held twice, so one is changed in place and the other copied.
#[test]
fn in_place_and_copied_changes_agree() {
    let list = [
        "push(v)",
        "push(v, n)",
        "prepend(v)",
        "insert(at, v)",
        "insert(at, n)",
        "removeAt(at)",
        "pop()",
        "take(n % 20)",
    ];
    let map = [
        "set(\"k{n % 9}\", v)",
        "set(\"k{n % 7}\", n)",
        "merge({z: v, k1: n})",
        "remove(\"k{n % 9}\")",
    ];
    let mut source = String::from(
        "var a = []\nvar b = []\nvar m = {}\nvar o = {}\nvar seed = 7\nvar wrong = 0\n\
         for i in 0..3000 {\nseed = (seed * 1103515245 + 12345) % 2147483648\n\
         let n = seed->divFloor(256)\nlet at = n->divFloor(64) % 5 - 1\n\
         let v: any = [n % 1000, \"{n}\", [n, 'a'], {k: n}, a->take(2), m][n->divFloor(512) % 6]\n\
         let list = b\nlet map = o\nlet pick = n->divFloor(4096)\n",
    );
    for (at, change) in list.iter().enumerate() {
        let of = list.len();
        // Every other change is a call on its own line, which means the same.
        let step = |name: &str| match (*change, at % 2) {
            ("pop()", _) => format!("if {name}.length > 0 {{ {name}->pop() }}"),
            (_, 0) => format!("{name} = {name}->{change}"),
            _ => format!("{name}->{change}"),
        };
        source += &format!(
            "if pick % {of} == {at} {{\n{}\n{}\n}}\n",
            step("a"),
            step("b")
        );
    }
    for (at, change) in map.iter().enumerate() {
        let of = map.len();
        source += &format!(
            "if pick->divFloor(8) % {of} == {at} {{\nm = m->{change}\no = o->{change}\n}}\n"
        );
    }
    // Nested values grow with every round, so start again now and then.
    source += "if a != b or m != o or \"{a}{m}\" != \"{b}{o}\" => wrong += 1\n\
               if i % 12 == 11 {\na = []\nb = []\nm = {}\no = {}\n}\n}\necho wrong\n";
    prints("random", &source, &["0"]);
}

/// `xs->push(1)` on its own line and `xs->pop()` change their `var` without
/// naming it twice.
#[test]
fn calls_that_update_their_variable_keep_other_holders() {
    prints(
        "bare",
        r#"fn total(xs: list<int>): int { return xs.length * 100 + xs[0] }
var xs = [1, 2, 3, 4]
let first = xs
xs->push(5)
let second = xs
let last = xs->pop()
xs->pop()
xs->prepend(0)
echo first
echo second
echo last
echo xs
xs->push(xs->pop())
echo xs
xs->push(xs.length)
echo xs
xs->push(total(xs))
echo xs
echo xs->pop() - xs->pop()
var rows: list<list<int>> = [[1], [2]]
let held = rows
let row = rows[0]
rows[0]->push(7)
rows[0]->push(8)
rows[1]->push(rows[0]->pop())
echo held
echo row
echo rows
var m = {a: 1}
let kept = m
m->set('b', 2)
m->merge({c: xs})
m->remove('a')
xs->push(9)
echo kept
echo m
let grow = fn(): int {
    xs->push(10)
    return xs.length
}
let snap = xs
echo grow() + grow()
echo snap
echo xs
var seen = []
for x in xs {
    xs->push(x)
    seen->push(xs.length)
}
echo seen
var self = [1]
self->push(self)
self->push(self)
echo self
"#,
        &[
            "[1, 2, 3, 4]",
            "[1, 2, 3, 4, 5]",
            "5",
            "[0, 1, 2, 3]",
            "[0, 1, 2, 3, 3]",
            "[0, 1, 2, 3, 3, 5]",
            "[0, 1, 2, 3, 3, 5, 600]",
            "595",
            "[[1], [2]]",
            "[1]",
            "[[1, 7], [2, 8]]",
            "{a: 1}",
            "{b: 2, c: [0, 1, 2, 3, 3]}",
            "15",
            "[0, 1, 2, 3, 3, 9]",
            "[0, 1, 2, 3, 3, 9, 10, 10]",
            "[9, 10, 11, 12, 13, 14, 15, 16]",
            "[1, [1], [1, [1]]]",
        ],
    );
}
