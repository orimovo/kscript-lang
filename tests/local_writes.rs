//! A local function that calls itself changes the outer `var`s it assigns
//! (parity row 01-021), also when the call ends in a failure.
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
        let dir = std::env::temp_dir().join(format!("ks-writes-{}-{next}", std::process::id()));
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
    fn everywhere(&self) -> String {
        let (status, data) = self.kscript(&["run", "main.kscript"]);
        assert_eq!(status, Some(0), "{data}");
        let printed = data["result"]["output"].as_str().unwrap().to_owned();
        for (name, how) in [("fast", &[][..]), ("native", &["--native"])] {
            let mut build = vec!["build", "main.kscript", "--out", name];
            build.extend(how);
            let (status, data) = self.kscript(&build);
            assert_eq!(status, Some(0), "{data}");
            let output = Command::new(self.0.join(name)).output().unwrap();
            let built = String::from_utf8(output.stdout).unwrap();
            assert_eq!(built.trim_end(), printed, "{how:?}");
        }
        printed
    }
}

const WRITES: &str = r#"fn main() {
    var total = 0
    var seen: list<int> = []
    var marks: map = {}
    fn walk(n: int): int {
        total += n
        seen->push(n)
        marks["at{n}"] = true
        return n == 0 ? 0 : walk(n - 1) + 1
    }
    echo walk(3)
    echo "{total} {seen} {marks.length}"

    // A call that is an argument of another is done first, and its change stays.
    var calls = 0
    fn step(n: int): int {
        calls += 1
        return n <= 0 ? 0 : step(step(n - 1))
    }
    echo step(step(2))
    echo calls

    var only = 0
    fn set(n: int): int {
        if n > 0 { return set(n - 1) }
        only = 7
        return 0
    }
    let done = set(2)
    echo only

    var seen_by_callbacks = 0
    fn each(n: int): int {
        seen_by_callbacks += 1
        let below = n > 0 ? [n - 1]->map(fn(x) => each(x)) : []
        return below.length
    }
    let under = [2]->map(fn(x) => each(x))
    echo "{seen_by_callbacks} {under}"

    var rounds = 0
    fn count(n: int): int {
        rounds += 1
        return n == 0 ? 0 : count(n - 1)
    }
    var i = 0
    while i < 500 {
        let left = count(1)
        i += 1
    }
    echo rounds
}
"#;

#[test]
fn every_call_gives_back_what_it_changed() {
    let printed = Folder::new(WRITES).everywhere();
    assert_eq!(printed, "3\n6 [3, 2, 1, 0] 4\n0\n6\n7\n3 [1]\n1000");
}

const RAISED: &str = r#"fn main() {
    var deep = 0
    fn fail(n: int): int {
        deep += 1
        if n == 0 { throw "stop" }
        return fail(n - 1)
    }
    try {
        echo fail(2)
    } catch e {
        echo "{e.message} {deep}"
    }

    var order = ""
    fn mark(n: int): int {
        try {
            if n == 0 { throw "x" }
            return mark(n - 1)
        } finally {
            order = order + "{n}"
        }
    }
    try {
        echo mark(2)
    } catch e {
        echo order
    }

    var inside = 0
    fn keeps(n: int): int {
        inside += 1
        if n == 0 { throw "y" }
        try {
            return keeps(n - 1)
        } catch e {
            inside += 100
            return inside
        }
    }
    echo keeps(2)
    echo inside
}
"#;

#[test]
fn a_call_that_raises_keeps_its_changes() {
    let printed = Folder::new(RAISED).everywhere();
    assert_eq!(printed, "stop 3\n012\n103\n103");
}

#[test]
fn such_a_function_is_called_by_its_name_and_changes_only_a_var() {
    let inside = |binding: &str, rest: &str| {
        format!(
            "fn main() {{\n    {binding} n = 0\n    fn down(x: int): bool {{\n        \
             n += 1\n        return x == 0 ? true : down(x - 1)\n    }}\n    {rest}\n}}\n"
        )
    };
    for source in [
        inside("var", "echo [1]->filter(down)"),
        inside("var", "let held: list<function> = [down]"),
        inside("let", "echo down(1)"),
    ] {
        let folder = Folder::new(&source);
        let (status, data) = folder.kscript(&["check", "main.kscript"]);
        assert_eq!(status, Some(1), "{source}: {data}");
        assert_eq!(data["diagnostics"][0]["code"], "KS_IMMUTABLE", "{data}");
    }
}

/// A call that the recursion limit refuses leaves nothing behind for the next
/// call of a function value.
const LIMIT: &str = r#"fn main() {
    let held: list<function> = [fn(a: int): int => a + 1]
    var n = 0
    fn down(x: int): int {
        n += 1
        return down(x + 1)
    }
    try {
        echo down(0)
    } catch Limit {
        echo "limit"
    }
    echo held[0](1)
    echo held[0](2)
}
"#;

#[test]
fn a_call_refused_at_the_recursion_limit_leaves_no_note() {
    assert_eq!(Folder::new(LIMIT).everywhere(), "limit\n2\n3");
}

#[test]
fn a_var_of_its_own_with_an_outer_name_writes_nothing_outside() {
    let folder = Folder::new(
        r#"fn main() {
    var n = 7
    fn down(x: int): bool {
        var n = x
        n += 1
        return x <= 0 ? n == 1 : down(x - 1)
    }
    let held: list<function> = [down]
    echo held[0](2)
    echo [1, 0]->filter(down)
    echo n
}
"#,
    );
    assert_eq!(folder.everywhere(), "true\n[1, 0]\n7");
}

/// A write that a function makes only through one that it declares reaches the
/// outer `var` too.
const NESTED: &str = r#"fn main() {
    var total = 0
    fn outer(x: int): int {
        fn inner(y: int): int {
            total += y
            return y == 0 ? 0 : inner(y - 1)
        }
        return x == 0 ? inner(3) : outer(x - 1)
    }
    let done = outer(0)
    echo total
    total = 0
    let again = outer(2)
    echo total
}
"#;

#[test]
fn a_write_through_a_nested_function_reaches_the_outer_var() {
    assert_eq!(Folder::new(NESTED).everywhere(), "6\n6");
    let passed = NESTED.replace("let done = outer(0)", "let done = [0]->filter(outer)");
    let folder = Folder::new(&passed);
    let (status, data) = folder.kscript(&["check", "main.kscript"]);
    assert_eq!(status, Some(1), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_IMMUTABLE", "{data}");
}
