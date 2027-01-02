//! A method that changes `this` (parity row 17-003).
use std::{fs, path::PathBuf, process::Command};

use serde_json::Value;

const STACK: &str = r#"struct Stack {
    items: list<int>
    pops: int = 0
    fn push(x: int) { this = Stack(items: this.items->push(x), pops: this.pops) }
    fn take(): int {
        let count = this.items.length
        let top = this.items[count - 1]
        this = Stack(items: this.items->take(count - 1), pops: this.pops + 1)
        return top
    }
    fn two(): int => this->take() + this->take()
    fn drain() {
        while this.items.length > 0 {
            this->take()
        }
    }
    fn leave(x: int): int {
        try {
            this = this->set("pops", x)
            return x
        } finally {
            this = this->set("pops", this.pops + 1)
        }
    }
    fn fail() {
        this = this->set("pops", 99)
        throw "no"
    }
    fn caught(): int {
        this = this->set("pops", 7)
        throw "no"
    } catch => this.pops
}
"#;

fn script(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ks-takes-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("main.kscript");
    fs::write(&script, source).unwrap();
    script
}

/// What the VM, the built program and the native build print.
fn printed(name: &str, source: &str, shown: &str) {
    let script = script(name, source);
    let kscript = env!("CARGO_BIN_EXE_kscript");
    let vm = Command::new(kscript).arg(&script).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&vm.stdout), shown, "{vm:?}");
    for flags in [&[][..], &["--native"]] {
        let name = format!("app{}{}", flags.len(), std::env::consts::EXE_SUFFIX);
        let binary = script.with_file_name(name);
        let build = Command::new(kscript)
            .arg("build")
            .arg(&script)
            .arg("--out")
            .arg(&binary)
            .args(flags)
            .output()
            .unwrap();
        assert!(build.status.success(), "{build:?}");
        let ran = Command::new(&binary).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&ran.stdout), shown, "{ran:?}");
    }
    fs::remove_dir_all(script.parent().unwrap()).unwrap();
}

#[test]
fn the_changed_value_goes_back_into_the_var() {
    let source = STACK.to_owned()
        + r#"var s = Stack(items: [1, 2, 3])
let before = s
s->push(4)
echo s->take()
echo s
let sum = s->two()
echo "{sum} {s.items} {s.pops}"
echo "{s->leave(5)} {s.pops}"
s->fail() catch => null
echo s.pops
echo "{s->caught()} {s.pops}"
s->push(7)
s->drain()
echo "{s.items} {s.pops}"
for i in [8, 9] { s->push(i) }
let top = match s.items.length { 2 => s->take(), _ => 0 }
echo "{top} {s.items} {before.items}"
"#;
    let shown = "4\n{items: [1, 2, 3], pops: 1}\n5 [1] 3\n5 6\n6\n7 7\n[] 9\n9 [8] [1, 2, 3]\n";
    printed("back", &source, shown);
}

#[test]
fn a_composed_method_a_generic_struct_and_an_import_change_their_var() {
    let dir = std::env::temp_dir().join(format!("ks-takes-{}-box", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("boxes.kscript"),
        r#"export struct Box<T> {
    items: list<T>
    fn put(x: T) { this = Box(items: this.items->push(x)) }
}
export interface Counter {
    n: int = 0
    fn bump(): int {
        this = this->set("n", this.n + 1)
        return this.n
    }
}
"#,
    )
    .unwrap();
    let script = dir.join("main.kscript");
    fs::write(
        &script,
        r#"import "./boxes.kscript" { Box, Counter }
struct Named with [Counter] { name: string }
var b: Box<int> = Box(items: [1])
b->put(2)
var one = Named(name: "a")
one->bump()
echo "{b.items} {one->bump()} {one.n}"
"#,
    )
    .unwrap();
    let ran = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg(&script)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        "[1, 2] 2 2\n",
        "{ran:?}"
    );
    fs::remove_dir_all(dir).unwrap();
}

const COUNT: &str = r#"struct C {
    n: int = 0
    fn up(): int {
        this = C(n: this.n + 1)
        return this.n
    }
    fn plus(by: int): C {
        this = C(n: this.n + by)
        return this
    }
}
"#;

fn check(name: &str, source: &str) -> Value {
    let script = script(name, source);
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg("check")
        .arg(&script)
        .output()
        .unwrap();
    fs::remove_dir_all(script.parent().unwrap()).unwrap();
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn every_other_call_is_refused() {
    let cases = [
        "let c = C()\nc->up()",
        "echo C()->up()",
        "fn f(c: C) => c->up()\necho f(C())",
        "var c: C? = C()\necho c?->up()",
        "struct H { c: C }\nvar h = H(c: C())\necho h.c->up()",
        "var cs: list<C> = [C()]\necho cs[0]->up()",
        "var c = C()\necho c + 1",
        "var cs: list<C> = [C()]\nfor c in cs { c->up() }",
    ];
    for (i, body) in cases.iter().enumerate() {
        let found = check(&format!("no{i}"), &format!("{COUNT}{body}\n"));
        let first = &found["diagnostics"][0];
        assert_eq!(first["code"], "KS_IMMUTABLE", "{body}: {found}");
    }
    // A method that writes a field changes `this`, so it needs a `var` too.
    let written = "struct D { n: int = 0\n fn f() { this.n = 1 } }\nlet d = D()\nd->f()\n";
    let found = check("field", written);
    assert_eq!(found["diagnostics"][0]["code"], "KS_IMMUTABLE", "{found}");
}

#[test]
fn a_value_of_no_written_type_is_refused_when_it_runs() {
    let source = format!("{COUNT}var c: any = C()\necho c->up()\n");
    let script = script("untyped", &source);
    let ran = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg(&script)
        .output()
        .unwrap();
    assert_eq!(ran.status.code(), Some(3), "{ran:?}");
    assert!(
        String::from_utf8_lossy(&ran.stdout).contains("KS_UNTYPED_CALL")
            || String::from_utf8_lossy(&ran.stderr).contains("KS_UNTYPED_CALL"),
        "{ran:?}"
    );
    fs::remove_dir_all(script.parent().unwrap()).unwrap();
}

#[test]
fn a_call_forgets_what_a_test_knew_of_a_field() {
    let source = r#"struct W {
    next: W? = null
    fn cut(): int {
        this = W()
        return 1
    }
}
fn read(w: W): W => w
var w = W(next: W())
while w.next != null {
    echo read(w.next)
    let n = w->cut()
}
"#;
    let found = check("narrow", source);
    assert_ne!(found["diagnostics"], serde_json::json!([]), "{found}");
}
