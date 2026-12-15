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
        let path = std::env::temp_dir().join(format!(
            "kscope-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let script = Self(path);
        fs::write(script.0.join("main.kscript"), source).unwrap();
        script
    }
    fn binary(&self) -> PathBuf {
        self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX))
    }
    fn call(&self, action: &str) -> Value {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript"));
        cmd.arg(action).arg(self.0.join("main.kscript"));
        if action == "build" {
            cmd.arg("--out").arg(self.binary());
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["result"].take()
    }
    fn parity(&self, expected: &str) {
        assert_eq!(self.call("run")["output"], expected);
        self.call("build");
        let out = Command::new(self.binary()).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, format!("{expected}\n").as_bytes());
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn operations(body: &Value) -> Vec<&str> {
    body["instructions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["op"].as_str().unwrap())
        .collect()
}

#[test]
fn disjoint_blocks_reuse_slots_without_rescanning_nested_locals() {
    let script = Script::new(
        r#"
var saved = [0]
if true {
    let a = [1]
    if true {
        let b = [2]
        let c = [3]
        saved = c
    }
    echo a
} else {
    let d = [4]
    saved = d
}
echo saved
"#,
    );
    let code = script.call("bytecode");
    let body = &code["bodies"][0];
    let clears: Vec<_> = operations(body)
        .into_iter()
        .filter(|op| op.starts_with("Clear"))
        .collect();
    assert_eq!(clears, ["Clear(2, 4)", "Clear(1, 2)", "Clear(1, 2)"]);
    assert_eq!(body["locals"], 4);
    script.parity("[1]\n[3]");
}

#[test]
fn foreach_exits_keep_outer_aliases_and_drop_iteration_roots() {
    let script = Script::new(
        r#"
let caller = [100]
fn choose(data: list): list {
    var saved = []
    for row in data {
        let copy = row
        if row[0] == 1 {
            let temp = [copy]
            continue
        }
        if row[0] == 3 {
            let temp = {payload: copy}
            break
        }
        saved = copy
    }
    return saved
}
echo choose([[1], [2], [3], [4]])
echo choose([[5]])
echo choose([])
echo caller
"#,
    );
    let code = script.call("bytecode");
    let ops = operations(&code["bodies"][1]);
    // Slots 0..2 hold the parameter and saved alias, 2..4 the counter/bound,
    // 4..6 the hidden list and row, 6..8 the copy and nested temporary.
    let cleanup = ops.iter().position(|&op| op == "Clear(4, 6)").unwrap();
    let advance = ops.iter().position(|op| op.starts_with("Advance")).unwrap();
    assert!(ops.contains(&format!("RangeEnd(2, 3, {cleanup})").as_str()));
    assert_eq!(ops[advance], format!("Advance(2, 3, {cleanup})"));
    assert_eq!(ops[advance - 1], "Clear(6, 7)");
    for target in [advance, cleanup] {
        assert!(
            ops.windows(2)
                .any(|pair| pair[0] == "Clear(6, 8)" && pair[1] == format!("Jump({target})"))
        );
    }
    script.parity("[2]\n[5]\n[]\n[100]");
}

#[test]
fn inner_loop_exits_preserve_enclosing_scopes() {
    let script = Script::new(
        r#"
fn first(data: list): list {
    for item in data {
        let local = [item]
        return local
    }
    return []
}
var n = 0
while n < 3 {
    let kept = [n]
    n += 1
    if n == 2 { continue }
    for i in 0..4 {
        let local = [i]
        if i == 0 { continue }
        if i == 2 { break }
        echo local
    }
    echo kept
    if n == 3 { break }
}
echo first([8, 9])
"#,
    );
    script.parity("[1]\n[0]\n[1]\n[2]\n[8]");
}

#[test]
fn simple_ranges_keep_direct_counter_instructions() {
    let code = Script::new(include_str!("../examples/loop.kscript")).call("bytecode");
    assert_eq!(
        operations(&code["bodies"][0]),
        [
            "Int(0)",
            "Store(0)",
            "Int(1)",
            "Store(1)",
            "Int(3)",
            "Store(2)",
            "Load(0)",
            "Load(1)",
            "AddInt",
            "Store(0)",
            "Advance(1, 2, 12)",
            "Jump(6)",
            "Load(0)",
            "Echo",
            "Halt"
        ]
    );
}
