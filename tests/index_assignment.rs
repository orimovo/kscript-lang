//! `xs[i] = v` changes only its own binding, on the VM and in standalone builds.
use std::{fs, path::PathBuf, process::Command};

fn script(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ks-index-{}-{name}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("main.test.kscript");
    fs::write(&path, source).unwrap();
    path
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(args)
        .output()
        .unwrap()
}

/// The source passes its assertions on both backends.
fn parity(name: &str, source: &str) {
    let path = script(name, &format!("{source}\necho 'ok'\n"));
    let dir = path.parent().unwrap().to_path_buf();
    let path = path.to_str().unwrap();
    let vm = run(&["run", path]);
    assert!(vm.status.success(), "{vm:?}");
    let binary = dir.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let build = run(&["build", path, "--out", binary.to_str().unwrap()]);
    assert!(build.status.success(), "{build:?}");
    let native = Command::new(&binary).output().unwrap();
    assert!(native.status.success(), "{native:?}");
    assert_eq!(String::from_utf8_lossy(&native.stdout).trim_end(), "ok");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn assignment_writes_lists_maps_and_nested_paths() {
    parity(
        "write",
        r#"
var xs = [1, 2, 3]
xs[0] = 9
xs[3] = 4
xs[1] += 10
assert(xs == [9, 12, 3, 4])
var m = { a: 1 }
m['b'] = 2
m.a += 5
m['b'] *= 4
assert(m == { a: 6, b: 8 })
var grid = [[0, 0], [0, 0]]
for r in 0..2 {
  for c in 0..2 {
    grid[r][c] = r * 2 + c
  }
}
assert(grid == [[0, 1], [2, 3]])
var tree = { nodes: [{ links: [] }] }
tree.nodes[0].links[0] = 'a'
assert(tree == { nodes: [{ links: ['a'] }] })
var i = 0
fn next(n: int): int => n + 1
var keyed = [1, 1, 1]
keyed[next(i)] += next(1)
assert(keyed == [1, 3, 1])
"#,
    );
}

#[test]
fn copies_and_captures_keep_their_own_values() {
    parity(
        "copy",
        r#"
var a = [[1], [2]]
let b = a
a[0][0] = 7
a[1] = [8]
assert(b == [[1], [2]] and a == [[7], [8]])
var row = [0, 0]
var rows = [row, row]
rows[0][0] = 1
assert(row == [0, 0] and rows == [[1, 0], [0, 0]])
var own = [1]
own[0] = own
assert(own == [[1]])
own[1] = own
assert(own == [[1], [[1]]])
var held = { n: 1 }
let box = [held]
held.n = 2
assert(box[0].n == 1 and held.n == 2)
fn first(items: list): list {
  var mine = items
  mine[0] = 'changed'
  return mine
}
let given = ['kept']
assert(first(given) == ['changed'] and given == ['kept'])
"#,
    );
}

#[test]
fn invalid_targets_are_refused_before_running() {
    for (name, source, code) in [
        ("fixed", "let xs = [1]\nxs[0] = 2\n", "KS_IMMUTABLE"),
        (
            "param",
            "fn f(xs: list) {\n  xs[0] = 2\n}\nf([1])\n",
            "KS_IMMUTABLE",
        ),
        ("text", "var s = 'ab'\ns[0] = 'c'\n", "KS_TYPE"),
        ("item", "var xs: list<int> = [1]\nxs[0] = 'c'\n", "KS_TYPE"),
        ("call", "var xs = [1]\nxs->reverse()[0] = 2\n", "KS_SYNTAX"),
        (
            "union",
            "var x: int | list<string> = ['s']\nx[0] = 5\n",
            "KS_TYPE",
        ),
        (
            "lists",
            "var x: list<int> | list<string> = [1]\nx[0] = 'a'\n",
            "KS_TYPE",
        ),
        (
            "maps",
            "var x: map | list<int> = [1]\nx[0] = {a: 1}\n",
            "KS_TYPE",
        ),
    ] {
        let path = script(name, source);
        let out = run(&["check", path.to_str().unwrap()]);
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains(&format!("\"{code}\"")), "{name}: {text}");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

#[test]
fn a_refused_write_changes_nothing_and_limits_hold() {
    for (name, body, code) in [
        ("range", "xs[5] = 1", "KS_INDEX"),
        ("negative", "xs[-1] = 1", "KS_INDEX"),
        ("key", "var m = { a: 1 }\nm['b']['c'] = 1", "KS_KEY"),
        (
            "bytes",
            "var big = ['']\nfor i in 0..40 {\n  big[i] = 'x'->repeat(30000)\n}",
            "KS_VALUE_LIMIT",
        ),
        (
            "depth",
            "var deep = [0]\nfor i in 0..100 {\n  deep[0] = deep\n}",
            "KS_VALUE_LIMIT",
        ),
        (
            "items",
            "var many = []\nfor i in 0..10001 {\n  many[i] = 1\n}",
            "KS_VALUE_LIMIT",
        ),
    ] {
        let path = script(name, &format!("var xs = [1]\n{body}\n"));
        let out = run(&["run", path.to_str().unwrap()]);
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains(&format!("\"{code}\"")), "{name}: {text}");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

#[test]
fn replacing_a_large_value_is_charged() {
    let dir = std::env::temp_dir().join(format!("ks-assign-{}-charge", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let script = dir.join("main.kscript");
    for source in [
        // The inner write forgets the size of a large list, so replacing the
        // list measures all of it in every pass.
        "var h = [[0, 'x'->repeat(500000)]]\nfor i in 0..200000 {\n    h[0][0] = i\n    h[0] = h[0]\n}\necho 'finished'\n",
        // A list that once held a deep item is measured again, in case it is
        // still too deep for where it goes.
        "var deep: any = 1\nfor i in 0..63 {\n    deep = [deep]\n}\nvar q: any = ['x'->repeat(500000)]\nvar m: any = {k: 0}\nfor i in 0..200000 {\n    q = q->push(deep)\n    q = q->removeAt(-1)\n    m.k = q\n    m.k = 0\n}\necho 'finished'\n",
    ] {
        fs::write(&script, source).unwrap();
        let run = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg("run")
            .arg(&script)
            .output()
            .unwrap();
        assert!(!run.status.success(), "{run:?}");
        assert!(
            String::from_utf8_lossy(&run.stdout).contains("KS_STEP"),
            "{run:?}"
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_inlined_local_fn_writes_the_outer_var() {
    parity(
        "inlined",
        r#"
var xs = [1, 2]
let bump = fn(): int {
  xs[0] = 10
  return 5
}
xs[0] += bump()
assert(xs == [6, 2])
let alias = bump
let ignored = alias()
assert(xs == [10, 2])
var seen = {}
let same = xs->map(fn(v: int) {
  seen['last'] = v
  return v
})
assert(seen.last == 2 and same == xs)
fn local(): list {
  var mine = [0]
  fn mark(): int {
    mine[1] = 1
    return 0
  }
  let done = mark()
  return mine
}
assert(local() == [0, 1])
"#,
    );
}

#[test]
fn a_function_value_cannot_write_a_captured_var() {
    let source =
        "var xs = [1]\nlet put = fn(): int {\n  xs[0] = 2\n  return 0\n}\nlet held = [put]\n";
    let path = script("escaped", source);
    let out = run(&["check", path.to_str().unwrap()]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("\"KS_IMMUTABLE\""), "{text}");
    fs::remove_dir_all(path.parent().unwrap()).unwrap();
}
