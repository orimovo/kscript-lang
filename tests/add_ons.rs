// Plan step 18: library add-ons with declared targets.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const LIB: &str = r#"
export modifier once<T> on fn(): T
export modifier numbered on fn(int): string
export modifier same<T> on fn(T): T
modifier secret<T> on fn(): T
modifier listed<T> on fn(): T
export { listed }
"#;

fn run(main: &str, lib: &str) -> (bool, String, Value) {
    run_command("check", main, lib)
}

fn folder(main: &str, lib: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "kscript-add-ons-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("main.kscript"), main).unwrap();
    fs::write(dir.join("lib.kscript"), lib).unwrap();
    dir
}

fn run_command(command: &str, main: &str, lib: &str) -> (bool, String, Value) {
    let dir = folder(main, lib);
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args([command, "main.kscript"])
        .current_dir(&dir)
        .output()
        .unwrap();
    fs::remove_dir_all(&dir).unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let data: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let first = data["diagnostics"].get(0).cloned().unwrap_or(Value::Null);
    (out.status.success(), text, first)
}

/// The code and the marked source of the one diagnostic for `main`.
fn refused(main: &str) -> (String, String) {
    let (ok, text, error) = run(main, LIB);
    assert!(!ok, "{main}");
    let at = |key: &str| error[key].as_u64().unwrap_or_else(|| panic!("{text}")) as usize;
    (
        error["code"].as_str().unwrap_or_default().into(),
        main.get(at("start")..at("end")).unwrap_or_default().into(),
    )
}

const IMPORT: &str = "import './lib.kscript' { once, numbered, same, listed }\n";

#[test]
fn a_wrong_target_fails_at_the_arrow() {
    for (function, marked) in [
        ("fn a(x: int): int->once() => x", "->once()"),
        ("fn a(x: string): string->numbered() => x", "->numbered()"),
        ("fn a(x: int): int->numbered() => x", "->numbered()"),
        ("fn a(x: int): string->same() => \"{x}\"", "->same()"),
        ("fn a(x: int = 1): int->same() => x", "->same()"),
        ("struct S { a: int\n fn f(): int->once() => 1 }", "->once()"),
        (
            "fn a(): int { fn b(): int->once() => 1\n return 1 }",
            "->once()",
        ),
    ] {
        let main = format!("{IMPORT}{function}\n");
        assert_eq!(
            refused(&main),
            ("KS_ADDON_TARGET".into(), marked.into()),
            "{function}"
        );
    }
}

// A declaration without a body has nothing to run, so it never compiles to
// nothing.
#[test]
fn an_add_on_without_a_body_is_refused_rather_than_skipped() {
    for function in [
        "fn a(): int->once() => 1",
        "fn a(): int->listed() => 1",
        "fn a()->once() { echo 1 }",
        "fn a(x: int): string->numbered() => \"{x}\"",
        "fn a(x: int): int->same()->same() => x",
        "modifier here<T> on fn(): T\nfn a(): int->here() => 1",
    ] {
        let (code, _) = refused(&format!("{IMPORT}{function}\n"));
        assert_eq!(code, "KS_ADDON_PENDING", "{function}");
    }
}

#[test]
fn an_add_on_must_be_declared_exported_and_imported_by_name() {
    for (main, code) in [
        ("fn a(): int->once() => 1", "KS_CALL"),
        (
            "import './lib.kscript' as lib\nfn a(): int->once() => 1",
            "KS_CALL",
        ),
        (
            "import './lib.kscript' { secret }\nfn a(): int => 1",
            "KS_PRIVATE",
        ),
        ("modifier m on fn(Nope)", "KS_TYPE"),
        ("modifier m on fn()\nfn m() => 1", "KS_DUPLICATE"),
    ] {
        assert_eq!(refused(&format!("{main}\n")).0, code, "{main}");
    }
}

#[test]
fn guards_come_first_and_the_undecided_forms_do_not_parse() {
    for function in [
        "fn a(): int->once()->can(ok) => 1",
        "fn a(): int->once => 1",
        "let f = fn(): int->once() => 1",
        "modifier can on fn()",
        "if true { modifier m on fn() }",
    ] {
        let (code, _) = refused(&format!("{IMPORT}{function}\n"));
        assert_eq!(code, "KS_SYNTAX", "{function}");
    }
    let (_, marked) = refused(&format!("{IMPORT}fn a(): int->once()->can(ok) => 1\n"));
    assert_eq!(marked, "->");
}

#[test]
fn modifier_and_arrow_results_keep_their_old_meaning() {
    let main = "const modifier = 1\nfn a() -> int { return modifier }\n\
                fn b() -> fn(): int => a\necho b()()\n";
    let (ok, text, _) = run(main, LIB);
    assert!(ok, "{text}");
}

// The link pass rewrites a library's `index()`. It must keep what is written on it.
#[test]
fn a_linked_index_keeps_its_guard_and_add_on() {
    let lib = |tail: &str| {
        format!(
            "export enum Name {{ none }}\nexport struct S {{ a: string }}\n\
             export fn modifyName(self: S, name: Name): S => self\n\
             modifier once<T> on fn(): T\nfn deny() => false\nfn refuse(): bool => false\n\
             export fn index(): map{tail} => {{}}\n"
        )
    };
    let main = "import './lib.kscript' as lib\necho lib.index()\n";
    let (ok, text, error) = run(main, &lib("->once()"));
    assert!(!ok, "{text}");
    assert_eq!(error["code"], "KS_ADDON_PENDING", "{text}");
    // A guard left on it is compiled, so its policy is checked.
    let (ok, text, error) = run(main, &lib("->can(deny)"));
    assert!(!ok, "{text}");
    assert_eq!(error["code"], "KS_SIGNATURE", "{text}");
    // The guard runs when `index()` does: the refusal is a thrown `Forbidden`.
    let (ok, text, error) = run_command("run", main, &lib("->can(refuse)"));
    assert!(!ok, "{text}");
    assert_eq!(error["code"], "KS_THROW", "{text}");
    // Only a `Forbidden` is caught here, so this run succeeds for no other error.
    let caught = "import './lib.kscript' as lib\n\
                  try { echo lib.index() } catch Forbidden as e { echo \"refused\" }\n";
    let (ok, text, _) = run_command("run", caught, &lib("->can(refuse)"));
    assert!(ok, "{text}");
    assert!(text.contains("refused"), "{text}");
}

const RUNNING: &str = r#"
export modifier retry<T> on fn(..): T {
    for i in 0..2 {
        try { return next() } catch { echo "retry {err.type}" }
    }
    return next()
}
export modifier outer<T> on fn(..): T {
    echo "outer in"
    let value = next()
    echo "outer out"
    return value
}
export modifier inner<T> on fn(..): T { echo "inner"; return next() }
export modifier plain<T> on fn(..): T => next()
export modifier twice<T> on fn(..): T { next(); return next() }
export modifier shout on fn(string): string => next()->upper()
export modifier never on fn(..): string => "skipped"
export modifier fallback on fn(..): string {
    try { return next() } catch { return "swallowed" }
}
export modifier inlined on fn(..): string {
    let value = next() catch => "swallowed"
    return value
}
export modifier masked on fn(..): string {
    try {
        try { return next() } finally { echo "cleanup"; throw {type: "Other", message: "x"} }
    } catch { return "swallowed" }
}
"#;

/// What `main` prints on the VM and in every standalone build.
fn prints(main: &str, expected: &[&str]) {
    let names = "retry, outer, inner, plain, twice, shout, never, fallback, inlined, masked";
    prints_from(RUNNING, names, main, expected);
}

fn prints_from(lib: &str, names: &str, main: &str, expected: &[&str]) {
    let main = format!("import './lib.kscript' {{ {names} }}\n{main}\n");
    let dir = folder(&main, lib);
    let invoke = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{main}\n{out:?}");
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let output = invoke(&["run", "main.kscript"]);
    let lines: Vec<_> = output["result"]["output"]
        .as_str()
        .unwrap()
        .lines()
        .collect();
    assert_eq!(lines, expected, "{main}");
    let mut modes = vec!["--native"];
    if cfg!(feature = "fast-build") {
        modes.push("--fast");
    }
    for mode in modes {
        let exe = dir.join(format!("app{mode}{}", std::env::consts::EXE_SUFFIX));
        invoke(&[
            "build",
            "main.kscript",
            "--out",
            exe.to_str().unwrap(),
            mode,
        ]);
        let out = Command::new(&exe).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert_eq!(text.lines().collect::<Vec<_>>(), expected, "{mode}");
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_left_add_on_is_outermost_and_next_passes_the_original_arguments() {
    prints(
        r#"interface Person { name: string }
fn full(n: int, word: string = "d", (a: int | b: int)?): string->outer()->inner() {
    echo "body {n} {word} {a} {b}"
    return "done"
}
fn person(name: string): Person->plain()->plain() { return {name: name} }
fn hello(name: string): string->shout() => "hi {name}"
fn bare()->outer() { echo "bare" }
fn first<T>(items: list<T>): T?->plain() => items[0]
fn down(n: int): int->plain() => n == 0 ? 0 : down(n - 1)
fn maybe(n: int): int?->plain() => n > 0 ? n : null
fn skip(): string->never() { echo "never"; return "body" }
echo full(1, b: 2)
echo person("ann").name
echo hello("bob")
bare()
echo first([4, 5])
echo down(5)
echo maybe(0) ?? 7
echo skip()
let held = hello
echo ["a"]->map(hello)
let value: fn(string): string = hello
echo value("c")"#,
        &[
            "outer in",
            "inner",
            "body 1 d null 2",
            "outer out",
            "done",
            "ann",
            "HI BOB",
            "outer in",
            "bare",
            "outer out",
            "4",
            "0",
            "7",
            "skipped",
            "[HI A]",
            "HI C",
        ],
    );
}

#[test]
fn guards_run_once_per_call_before_any_add_on() {
    prints(
        r#"fn ok(n: int): bool { echo "asked"; return n > 0 }
fn guarded(n: int): int->can(ok)->outer()->twice() { echo "body"; return n }
echo guarded(1)
try { echo guarded(0) } catch Forbidden as e { echo "refused" }"#,
        &[
            "asked",
            "outer in",
            "body",
            "body",
            "outer out",
            "1",
            "asked",
            "refused",
        ],
    );
}

// A refusal inside the wrapped body leaves through every kind of handler. An
// ordinary failure is the add-on's to handle.
#[test]
fn an_add_on_never_swallows_a_refusal() {
    prints(
        r#"fn no(): bool => false
fn secret(): string->can(no) => "secret"
fn a(): string->fallback() => secret()
fn b(): string->inlined() => secret()
fn c(): string->masked() => secret()
fn d(): string->fallback()->masked()->retry() => secret()
fn e(): string->fallback() { throw {type: "Bad", message: "m"} }
fn f(): string->masked() { throw {type: "Bad", message: "m"} }
fn g(): string->inlined() { throw {type: "Bad", message: "m"} }
fn attempt(act: fn(): string) {
    try { echo act() } catch { echo err.type }
}
attempt(a)
attempt(b)
attempt(c)
attempt(d)
attempt(e)
attempt(f)
attempt(g)"#,
        &[
            "Forbidden",
            "Forbidden",
            "cleanup",
            "Forbidden",
            "cleanup",
            "Forbidden",
            "swallowed",
            "cleanup",
            "swallowed",
            "swallowed",
        ],
    );
}

#[test]
fn a_fatal_failure_passes_through_next() {
    for body in ["[1][n]", "a(n)", "9223372036854775807 + n"] {
        let main = format!(
            "import './lib.kscript' {{ retry }}\nfn a(n: int): int->retry() => {body}\necho a(5)\n"
        );
        let plain = main.replace("->retry()", "");
        let (ok, text, error) = run_command("run", &main, RUNNING);
        let (_, _, expected) = run_command("run", &plain, RUNNING);
        assert!(!ok, "{text}");
        assert_eq!(error["code"], expected["code"], "{text}");
        assert_ne!(error["code"], "KS_SYNTAX", "{text}");
        assert!(!text.contains("retry Type"), "{text}");
    }
}

/// The code for a library whose only add-on has this source.
fn library(source: &str) -> String {
    let (ok, text, error) = run("import './lib.kscript' as lib\necho 1\n", source);
    assert!(!ok, "{source}: {text}");
    assert!(
        error["file"].as_str().unwrap().ends_with("lib.kscript"),
        "{text}"
    );
    error["code"].as_str().unwrap_or_default().into()
}

// Checked once where it is declared, used or not.
#[test]
fn next_is_only_a_call_in_the_add_ons_own_body() {
    for body in [
        "return next(1)",
        "let f = next\n return next()",
        "return next",
        "echo [next]\n return next()",
        "let f = fn() => next()\n return next()",
        "fn f() { return next() }\n return next()",
        "let r = parallel { a: next() }\n return next()",
        "let next = 1\n return next()",
        "for next in [1] { echo 1 }\n return next()",
        "let f = fn(next) => 1\n return next()",
        "try { return next() } catch Forbidden as e { throw e }",
        "try { return next() } catch Bad|Forbidden as e { throw e }",
        "let v = next() catch Forbidden => next()\n return v",
        "try { return next() } finally { return next() }",
        "for i in 0..2 { try { next() } finally { break } }\n return next()",
        "for i in 0..2 { try { next() } finally { continue } }\n return next()",
    ] {
        let source = format!("export modifier m<T> on fn(..): T {{\n {body}\n}}\n");
        assert_eq!(library(&source), "KS_ADDON_NEXT", "{body}");
    }
    // Nor can an import take the name.
    let dir = folder(
        "import './lib.kscript' { next }\nmodifier m<T> on fn(..): T => next()\n",
        "export fn next(): int => 1\n",
    );
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["check", "main.kscript"])
        .current_dir(&dir)
        .output()
        .unwrap();
    fs::remove_dir_all(&dir).unwrap();
    let data: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(data["diagnostics"][0]["code"], "KS_DUPLICATE", "{data}");
    // A loop inside the cleanup is its own.
    let source = "export modifier m<T> on fn(..): T {\n try { return next() } \
                  finally { for i in 0..2 { break } }\n}\n";
    let (ok, text, _) = run("import './lib.kscript' as lib\necho 1\n", source);
    assert!(ok, "{text}");
}

#[test]
fn a_body_returns_what_the_target_declares() {
    for (declaration, code) in [
        ("m<T> on fn(..): T => 1", "KS_TYPE"),
        ("m<T> on fn(..): T => null", "KS_TYPE"),
        ("m<T> on fn(..): T => \"1\"->parseJson()", "KS_TYPE"),
        (
            "m<T> on fn(..): T { let v = next() catch => 1\n return v }",
            "KS_TYPE",
        ),
        ("m<T> on fn(..): T { next() }", "KS_RETURN"),
        (
            "m<T> on fn(..): T => mk(next(), 1).v\nstruct Bx<T> { v: T }\n\
             fn mk<T>(x: T, y: any): Bx<T> => {v: y}",
            "KS_TYPE",
        ),
        (
            "m<T> on fn(..): T => Bx(next())->put(1).v\nstruct Bx<T> { v: T\n\
             fn put(x: any): Bx<T> => {v: x} }",
            "KS_TYPE",
        ),
        ("m on fn(..): string => 1 + 1", "KS_TYPE"),
        ("m on fn(..) { next() }", "KS_SIGNATURE"),
        ("m<T> on fn(..): T => missing()", "KS_CALL"),
        (
            "m<T> on fn(..): T => next()\nfn next() => 1",
            "KS_DUPLICATE",
        ),
    ] {
        assert_eq!(
            library(&format!("export modifier {declaration}\n")),
            code,
            "{declaration}"
        );
    }
    for function in ["fn a(): int->shout() => 1", "fn a(): int->never() => 1"] {
        let main = format!("import './lib.kscript' {{ shout, never }}\n{function}\n");
        let (ok, text, error) = run(&main, RUNNING);
        assert!(!ok, "{text}");
        assert_eq!(error["code"], "KS_ADDON_TARGET", "{function}");
    }
}

// Host work and output behind an add-on are still seen from outside.
#[test]
fn a_parallel_entry_sees_what_an_add_on_does() {
    let main = "import './lib.kscript' { inner, plain }\nfn a(): int->plain()->ADD() => 1\n\
                echo (parallel { a: a() }).a\n";
    let (ok, text, error) = run(&main.replace("ADD", "inner"), RUNNING);
    assert!(!ok, "{text}");
    assert_eq!(error["code"], "KS_PARALLEL", "{text}");
    let (ok, text, _) = run(&main.replace("ADD", "plain"), RUNNING);
    assert!(ok, "{text}");
}

#[test]
fn copied_arguments_are_bounded() {
    let params: Vec<_> = (0..1024).map(|i| format!("a{i}: int")).collect();
    let main = format!(
        "modifier m<T> on fn(..): T {{\n{}return next()\n}}\nfn f({}): int->m() => 1\n",
        "next()\n".repeat(1024),
        params.join(", ")
    );
    assert_eq!(refused(&main).0, "KS_LIMIT");
}

const TAKING: &str = r#"
export const often = 2
export const twice = 2
export modifier retry<T>(times: int = often, label: string = "try") on fn(..): T {
    for i in 0..times {
        try { return next() } catch { echo "{label} {i}" }
    }
    return next()
}
export modifier tell<T>(wait: duration, scale: float = 1, loud: bool = false) on fn(..): T {
    echo "{wait.seconds} {scale} {loud}"
    return next()
}
export modifier bare<T>() on fn(..): T => next()
"#;

#[test]
fn an_add_on_takes_constants() {
    prints_from(
        TAKING,
        "retry, tell, twice, bare",
        r#"const pause: duration = "90s"
const name = "mine"
fn bad(n: int): int { throw {type: "Bad", message: "m"} }
fn a(n: int): int->retry() => bad(n)
fn b(n: int): int->retry(1, name) => bad(n)
fn c(n: int): int->retry(label: "c", times: twice)->bare() => bad(n)
fn d(times: int): int->tell(5m)->tell(pause, 2, loud) => times
fn e(): int->tell(1500ms, not loud, scale: 0.5) => 3
fn attempt(act: fn(int): int) { try { echo act(1) } catch { echo err.type } }
attempt(a)
attempt(b)
attempt(c)
echo d(7)
echo e()"#,
        &[
            "try 0",
            "try 1",
            "Bad",
            "mine 0",
            "Bad",
            "c 0",
            "c 1",
            "Bad",
            "300.0 1.0 false",
            "90.0 2.0 true",
            "7",
            "1.5 0.5 false",
            "3",
        ],
    );
}

#[test]
fn an_argument_that_is_not_a_constant_is_refused_where_it_is_written() {
    let head = "import './lib.kscript' { retry, tell, bare }\nconst loud = true\n\
                fn some(): int => 2\nlet held = 2\n";
    for (function, marked) in [
        ("fn a(n: int): int->retry(n) => n", "n"),
        ("fn a(): int->retry(some()) => 1", "some()"),
        ("fn a(): int->retry(1 + 1) => 1", "1 + 1"),
        ("fn a(): int->retry(held) => 1", "held"),
        ("fn a(): int->retry(unknown) => 1", "unknown"),
        ("fn a(): int->retry(1, \"{held}\") => 1", "\"{held}\""),
        ("fn a(): int->retry(\"2\") => 1", "\"2\""),
        ("fn a(): int->retry(2.0) => 1", "2.0"),
        ("fn a(): int->retry(null) => 1", "null"),
        ("fn a(): int->retry([1]) => 1", "[1]"),
        ("fn a(): int->tell(\"5m\") => 1", "\"5m\""),
        // The constant and the flag share a name.
        ("fn a(): int->tell(5m, loud) => 1", "loud"),
        ("fn a(loud: bool): int->tell(5m, not loud) => 1", "not loud"),
        ("fn a(): int->retry(1, \"a\", 3) => 1", "3"),
        ("fn a(): int->bare(1) => 1", "1"),
        ("fn a(): int->retry(often: 1) => 1", "often: 1"),
        ("fn a(): int->retry(1, times: 1) => 1", "times: 1"),
        ("fn a(): int->retry(times: 1, \"a\") => 1", "\"a\""),
        ("fn a(): int->tell() => 1", "->tell()"),
        ("fn a(): int->tell(scale: 1) => 1", "->tell(scale: 1)"),
    ] {
        let main = format!("{head}{function}\n");
        let (ok, text, error) = run(&main, TAKING);
        assert!(!ok, "{function}");
        assert_eq!(error["code"], "KS_ADDON_ARGUMENT", "{function}: {text}");
        let at = |key: &str| error[key].as_u64().unwrap() as usize;
        assert_eq!(&main[at("start")..at("end")], marked, "{function}");
    }
}

// Checked where they are declared, used or not.
#[test]
fn an_add_on_declares_arguments_it_can_be_given() {
    for (declaration, code) in [
        ("m<T>(a: T) on fn(..): T => next()", "KS_ADDON_ARGUMENT"),
        ("m<T>(a: any) on fn(..): T => next()", "KS_ADDON_ARGUMENT"),
        ("m<T>(a: int?) on fn(..): T => next()", "KS_ADDON_ARGUMENT"),
        (
            "m<T>(a: list<int>) on fn(..): T => next()",
            "KS_ADDON_ARGUMENT",
        ),
        (
            "m<T>(a: fn(): int) on fn(..): T => next()",
            "KS_ADDON_ARGUMENT",
        ),
        (
            "m<T>(a: hidden string) on fn(..): T => next()",
            "KS_ADDON_ARGUMENT",
        ),
        (
            "m<T>(a: int = \"x\") on fn(..): T => next()",
            "KS_ADDON_ARGUMENT",
        ),
        (
            "m<T>(a: int = f()) on fn(..): T => next()\nfn f(): int => 1",
            "KS_ADDON_ARGUMENT",
        ),
        (
            "m<T>(a: int, a: int) on fn(..): T => next()",
            "KS_DUPLICATE",
        ),
        ("m<T>(next: int) on fn(..): T => next()", "KS_DUPLICATE"),
        (
            "m<T>(a: int) on fn(..): T => next()\nexport const a = 1",
            "KS_DUPLICATE",
        ),
        (
            "m<T>(a: int) on fn(..): T { let a = 1\n return next() }",
            "KS_DUPLICATE",
        ),
        (
            "m<T>(a: int) on fn(..): T { a = 1\n return next() }",
            "KS_IMMUTABLE",
        ),
        ("m<T>(a: int) on fn(..): T => a", "KS_TYPE"),
        ("m<T>(a) on fn(..): T => next()", "KS_SYNTAX"),
    ] {
        let source = format!("export modifier {declaration}\n");
        assert_eq!(library(&source), code, "{declaration}");
    }
}

const KEEPING: &str = r#"
export modifier cache<T>(age: duration = 5m) on fn(..): T {
    let kept = slot.get(call.key)
    if kept != null { return kept }
    let value = next()
    slot.put(call.key, value, age)
    return value
}
export modifier short<T>(age: duration) on fn(..): T {
    let kept = slot.get(call.key)
    if kept == null {
        slot.put(call.key, next(), age)
        return next()
    }
    return kept
}
export modifier same<T> on fn(..): T { let key = call.key; return next() }
export modifier print on fn(..): string => next() + call.key
export modifier twice<T> on fn(..): T { echo call.key == call.key; return next() }
export modifier shout on fn(..): string => next()->upper()
export modifier replay on fn(..): int {
    slot.put(call.key, 9, 1h)
    slot.put(call.key, slot.get(call.key) ?? 0, 1h)
    return slot.get(call.key) ?? next()
}
"#;

fn keeps(main: &str, expected: &[&str]) {
    prints_from(
        KEEPING,
        "cache, short, same, print, twice, shout, replay",
        main,
        expected,
    );
}

#[test]
fn a_kept_result_answers_only_the_same_arguments() {
    keeps(
        r#"struct Point { x: int, y: int = 0 }
enum Shape { dot, box(size: int) }
fn one(n: any, word: string = "d"): string->cache() { echo "run"; return "{n} {word}" }
fn other(n: any, word: string = "d"): string->cache() { echo "other"; return "{n} {word}" }
fn point(p: Point): Point->cache() { echo "point"; return Point(x: p.y, y: p.x) }
fn shape(n: int): Shape->cache() { echo "shape"; return Shape.box(size: n) }
fn mail(to: email): email->cache() { echo "mail"; return to }
fn none(n: int): int?->cache() { echo "none"; return null }
fn quiet(n: int)->cache() { echo "quiet" }
fn first<T>(items: list<T>): T?->cache() { echo "first"; return items[0] }
fn size(n: int): int {
    let made = shape(n)
    return match made { Shape.dot => 0, Shape.box(size) => size }
}
echo one(1)
echo one(1, "d")
echo one("1")
echo one(1, "e")
echo one(1.0)
echo one(null)
echo one([1])
echo one(["1"])
echo other(1)
echo one(1)
echo point(Point(x: 1, y: 2)).x + point(Point(x: 1, y: 2)).y
echo mail("ann@example.com").domain
echo mail("ann@example.com").domain
echo none(1) ?? 5
echo none(1) ?? 5
quiet(1)
quiet(1)
echo first([4]) ?? 0
echo first([4]) ?? 0
echo first(["a"]) ?? """#,
        &[
            "run",
            "1 d",
            "1 d",
            "run",
            "1 d",
            "run",
            "1 e",
            "run",
            "1.0 d",
            "run",
            "null d",
            "run",
            "[1] d",
            "run",
            "[1] d",
            "other",
            "1 d",
            "1 d",
            "point",
            "3",
            "mail",
            "example.com",
            "example.com",
            "none",
            "5",
            "none",
            "5",
            "quiet",
            "quiet",
            "first",
            "4",
            "4",
            "first",
            "a",
        ],
    );
}

#[test]
fn a_kept_result_never_crosses_functions_uses_or_time() {
    keeps(
        r#"fn a(n: int): string->print()->print() => "a"
fn b(n: int): string->print() => "b"
fn c(n: int): int->twice() => n
echo a(1) != a(2)
echo a(1) != b(1)
echo a(1) == a(1)
echo c(1)
fn both(n: int): int->cache()->cache() { echo "both"; return n }
echo both(1)
echo both(1)
fn brief(n: int): int->short(1ms) { echo "brief"; return n }
echo brief(1)
let until = nap()
echo brief(1)
fn nap(): int {
    var n = 0
    for i in 0..200000 { n = n + "{i}".length }
    return n
}
fn own(n: int): int->replay() => n
echo own(1)
fn loud(word: string): string->shout()->cache() { echo "loud"; return word }
echo loud("a")
echo loud("a")"#,
        &[
            "true", "true", "true", "true", "1", "both", "1", "1", "brief", "brief", "1", "brief",
            "brief", "1", "9", "loud", "A", "A",
        ],
    );
}

// A kept value answers nobody the guard would refuse.
#[test]
fn a_guard_decides_every_call_whatever_is_kept() {
    keeps(
        r#"fn may(user: string): bool { echo "ask {user}"; return user == "ann" }
fn read(user: string, id: int): string->can(may)->cache() { echo "read"; return "{user} {id}" }
fn shared(id: int): string->cache() => "all {id}"
fn mine(user: string, id: int): string->can(may) => shared(id)
fn attempt(act: fn(): string) { try { echo act() } catch { echo err.type } }
attempt(fn() => read("ann", 1))
attempt(fn() => read("ann", 1))
attempt(fn() => read("bob", 1))
attempt(fn() => read("ann", 2))
attempt(fn() => mine("ann", 1))
attempt(fn() => mine("bob", 1))"#,
        &[
            "ask ann",
            "read",
            "ann 1",
            "ask ann",
            "ann 1",
            "ask bob",
            "Forbidden",
            "ask ann",
            "read",
            "ann 2",
            "ask ann",
            "all 1",
            "ask bob",
            "Forbidden",
        ],
    );
}

#[test]
fn a_failure_is_never_kept() {
    keeps(
        r#"fn bad(n: int): int->cache() { echo "bad"; throw {type: "Bad", message: "m"} }
fn attempt(n: int) { try { echo bad(n) } catch { echo err.type } }
attempt(1)
attempt(1)"#,
        &["bad", "Bad", "bad", "Bad"],
    );
}

/// The code and marked text of what `check` says about a use of `KEEPING`.
fn unkept(body: &str) -> (String, String) {
    let main = format!("import './lib.kscript' {{ cache, same, shout }}\n{body}\n");
    let (ok, text, error) = run(&main, KEEPING);
    assert!(!ok, "{body}");
    let at = |key: &str| error[key].as_u64().unwrap_or_else(|| panic!("{text}")) as usize;
    (
        error["code"].as_str().unwrap().into(),
        main.get(at("start")..at("end")).unwrap_or_default().into(),
    )
}

#[test]
fn what_a_key_cannot_cover_is_refused_at_the_arrow() {
    for body in [
        "fn a(s: hidden string): int->cache() => 1",
        "fn a(s: hidden string): int->same() => 1",
        "fn a(f: fn(): int): int->cache() => 1",
        "fn a(f: function): int->cache() => 1",
        "fn a(n: int): hidden string->cache() => \"s\"",
        "fn a(n: int): function->cache() => fn() => 1",
        // A guard further in would be skipped by a kept value.
        "fn ok(): bool => true\nfn b(): int->can(ok) => 1\nfn a(): int->cache() => b()",
        "fn ok(): bool => true\nfn b(): int->can(ok) => 1\nfn c(): int => b()\n\
         fn a(): string->same()->cache() { let f = fn() => c()\n return \"{f()}\" }",
        "sealed type Html with [string] {}\nfn a(): Html->cache() => \"x\"",
        // A kept one never passes the check on the way out, so it only missed.
        "sealed type Html with [string] {}\nstruct Page { html: Html }\n\
         fn a(p: Page): Page->cache() => p",
        "sealed type Html with [string] {}\nstruct Page { html: Html? }\n\
         struct Out { pages: list<Page> }\nfn a(o: Out): Out?->cache() => o",
        "sealed type Html with [string] {}\nenum Pick { none, some(html: Html) }\n\
         fn a(p: Pick): list<Pick>->cache() => [p]",
        "sealed type Html with [string] {}\nfn a(): map<Html>->cache() => {}",
        "sealed type Html with [string] {}\nfn a(): list<map<Html>>->cache() => []",
        "sealed type Html with [string] {}\nstruct Page { parts: map<Html> }\n\
         fn a(p: Page): Page->cache() => p",
    ] {
        let (code, marked) = unkept(body);
        assert_eq!(code, "KS_ADDON_SLOT", "{body}");
        assert!(marked.starts_with("->"), "{body}: {marked}");
    }
    let (code, _) = unkept("fn a(n: int): int->cache() => n\nlet r = parallel { x: a(1) }");
    assert_eq!(code, "KS_PARALLEL");
}

// Only the declared type is known early. What `any` holds is refused as it runs.
#[test]
fn a_hidden_value_inside_an_argument_or_result_is_refused_as_it_runs() {
    for body in [
        "fn a(n: any): int->cache() => 1\nlet s: hidden string = \"s\"\necho a({k: [s]})",
        "fn a(n: any): int->cache() => 1\necho a(fn() => 1)",
        "fn a(n: int): any->cache() { let s: hidden string = \"s\"\n return {k: s} }\nlet r = a(1)",
    ] {
        let main = format!("import './lib.kscript' {{ cache }}\n{body}\n");
        let (ok, text, error) = run_command("check", &main, KEEPING);
        assert!(ok, "{body}: {text} {error}");
        let (ok, text, _) = run_command("run", &main, KEEPING);
        assert!(!ok, "{body}: {text}");
    }
}

#[test]
fn call_and_slot_are_used_one_way() {
    for (body, code) in [
        (
            "{ slot.put(\"mine\", next(), 5m)\n return next() }",
            "KS_ADDON_SLOT",
        ),
        ("{ return slot.get(\"mine\") ?? next() }", "KS_ADDON_SLOT"),
        (
            "{ let k = call.key\n return slot.get(k) ?? next() }",
            "KS_ADDON_SLOT",
        ),
        ("{ return slot.get() ?? next() }", "KS_ADDON_SLOT"),
        (
            "{ slot.put(call.key, next())\n return next() }",
            "KS_ADDON_SLOT",
        ),
        (
            "{ slot.put(call.key, next(), ttl: 5m)\n return next() }",
            "KS_ADDON_SLOT",
        ),
        ("{ slot.clear()\n return next() }", "KS_ADDON_SLOT"),
        ("{ let s = slot\n return next() }", "KS_ADDON_SLOT"),
        ("{ let s = call\n return next() }", "KS_ADDON_SLOT"),
        ("{ let g = slot.get\n return next() }", "KS_ADDON_SLOT"),
        ("{ echo call.args\n return next() }", "KS_ADDON_SLOT"),
        ("{ call.key = \"x\"\n return next() }", "KS_NAME"),
        (
            "{ let f = fn() => call.key\n return next() }",
            "KS_ADDON_NEXT",
        ),
        (
            "{ let f = fn() => slot.get(call.key)\n return next() }",
            "KS_ADDON_NEXT",
        ),
        (
            "{ let p = parallel { a: call.key }\n return next() }",
            "KS_ADDON_NEXT",
        ),
        // Nothing but `next()` and the slot has the function's result type.
        ("{ slot.put(call.key, 1, 5m)\n return next() }", "KS_TYPE"),
        ("{ return slot.get(call.key) }", "KS_TYPE"),
        (
            "{ slot.put(call.key, next(), 5)\n return next() }",
            "KS_TYPE",
        ),
        (
            "{ let call = 1\n echo call.key\n return next() }",
            "KS_ADDON_NEXT",
        ),
        (
            "{ echo call.key\n return next() }\nfn call() => 1",
            "KS_DUPLICATE",
        ),
        (
            "{ slot.get(call.key)\n return next() }\nexport const slot = 1",
            "KS_DUPLICATE",
        ),
    ] {
        let source = format!("export modifier m<T> on fn(..): T {body}\n");
        assert_eq!(library(&source), code, "{body}");
    }
    let taken =
        "export modifier m<T>(slot: int) on fn(..): T { slot.get(call.key)\n return next() }\n";
    assert_eq!(library(taken), "KS_DUPLICATE");
    // A library that never names them keeps the words.
    let free = "export modifier m<T> on fn(..): T => next()\n\
                export fn slot(call: int): int => call\n";
    let (ok, text, _) = run("import './lib.kscript' as lib\necho lib.slot(1)\n", free);
    assert!(ok, "{text}");
}

#[test]
fn a_slot_keeps_a_value_for_a_day_at_most() {
    for (age, ok) in [("1d", true), ("0ms", false), ("25h", false)] {
        let main = format!(
            "import './lib.kscript' {{ cache }}\nfn a(): int->cache({age}) => 1\necho a()\n"
        );
        let (ran, text, error) = run_command("run", &main, KEEPING);
        assert_eq!(ran, ok, "{age}: {text}");
        if !ok {
            assert_eq!(error["code"], "KS_ADDON_SLOT", "{age}");
        }
    }
}

// A route's guard is compiled by another path than one on a function.
#[test]
fn a_kept_function_cannot_hold_a_guarded_route() {
    let lib = format!(
        r#"{KEEPING}
export interface State {{ path: string, url: string, denied: bool }}
export fn block(url: string): State => {{path: "", url: url, denied: false}}
export fn get(self: State, path: string): State => {{path: path, url: self.url, denied: self.denied}}
export fn matches(self: State): bool => self.path == self.url and not self.denied
export fn context(self: State): string => self.path
fn decide(self: State, allowed: bool): State => {{path: self.path, url: self.url, denied: self.denied or (matches(self) and not allowed)}}
export fn guardCan(self: State, allowed: bool): State => decide(self, allowed)
export fn guardUse(self: State, allowed: bool): State => decide(self, allowed)
export fn handle(self: State, value: string): string => value
export fn finish(self: State): string => self.denied ? "denied" : "miss"
"#
    );
    let main = |keep: &str, guard: &str, handler: &str| {
        format!(
            "import './lib.kscript' as routes {{ cache }}\n\
             fn ok(ctx: string): bool => false\nfn load(): string->cache() => \"secret\"\n\
             fn show(ctx: string): string => {handler}\n\
             fn page(url: string): string{keep} {{\n return routes(url) {{ get(\"/a\", show){guard} }}\n}}\n\
             echo page(\"/a\")\n"
        )
    };
    for guard in ["->can(ok)", "->use(ok)"] {
        let (ok, text, error) = run(&main("->cache()", guard, "\"x\""), &lib);
        assert!(!ok, "{guard}: {text}");
        assert_eq!(error["code"], "KS_ADDON_SLOT", "{guard}: {text}");
        // The guarded route may call a kept function: the guard is outside it.
        let (ok, text, _) = run_command("run", &main("", guard, "load()"), &lib);
        assert!(ok && text.contains("denied"), "{guard}: {text}");
    }
    let (ok, text, _) = run(&main("->cache()", "", "\"x\""), &lib);
    assert!(ok, "{text}");
}

#[test]
fn a_kept_list_of_a_declared_type_is_answered_from_the_slot() {
    keeps(
        r#"struct P { x: int }
struct Box<T> { v: T }
fn a(n: int): list<P>->cache() { echo "a"; return [P(x: n)] }
fn b(n: int): list<P>?->cache() { echo "b"; return [P(x: n)] }
fn c(n: int): list<Box<int>>->cache() { echo "c"; return [{v: n}] }
echo a(1)[0].x + a(1)[0].x
b(1)
echo b(1)
echo c(1)[0].v + c(1)[0].v"#,
        &["a", "2", "b", "[{x: 1}]", "c", "2"],
    );
}

#[test]
fn a_flag_that_shares_a_name_with_anything_is_refused() {
    let tail = "fn a(): int->tell(5m, loud) => 1\n";
    for head in [
        "let loud = false\n",
        "var loud = false\n",
        "const loud = false\n",
        "fn loud(): bool => false\n",
        "modifier loud on fn()\n",
        "let loud = fn() => false\n",
    ] {
        let main = format!("import './lib.kscript' {{ tell }}\n{head}{tail}");
        let (ok, text, error) = run(&main, TAKING);
        assert!(!ok, "{head}");
        assert_eq!(error["code"], "KS_ADDON_ARGUMENT", "{head}: {text}");
    }
    let main = format!("import './lib.kscript' as loud {{ tell }}\n{tail}");
    let (ok, text, error) = run(&main, TAKING);
    assert!(!ok);
    assert_eq!(error["code"], "KS_ADDON_ARGUMENT", "{text}");
    let (ok, text, _) = run(
        &format!("import './lib.kscript' {{ tell }}\n{tail}"),
        TAKING,
    );
    assert!(ok, "{text}");
}

/// What `complete` offers at the caret of `marked`, beside `LISTED`.
fn offered(marked: &str) -> Vec<String> {
    let (before, after) = marked.split_once('▏').unwrap();
    let dir = folder(&format!("{before}{after}"), LISTED);
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .args(["complete", "main.kscript", &before.len().to_string()])
        .current_dir(&dir)
        .output()
        .unwrap();
    fs::remove_dir_all(&dir).unwrap();
    assert!(out.status.success(), "{marked}: {out:?}");
    let data: Value = serde_json::from_slice(&out.stdout).unwrap();
    let items = data["result"]["items"].as_array().unwrap();
    items
        .iter()
        .map(|item| item.as_str().unwrap().to_owned())
        .collect()
}

const LISTED: &str = r#"
/// Runs the function again after a failure.
/// - times: how often
export modifier retry<T>(times: int = 3) on fn(..): T { echo times; return next() }
export modifier shout on fn(..): string => next()->upper()
export modifier same<T> on fn(T): T => next()
export modifier cache<T> on fn(..): T {
    let kept = slot.get(call.key)
    if kept != null { return kept }
    slot.put(call.key, next(), 5m)
    return next()
}
export modifier declared<T> on fn(..): T
modifier private<T> on fn(..): T => next()
export modifier unlisted<T> on fn(..): T => next()
"#;
const USING: &str = "import './lib.kscript' { retry, shout, same, cache, declared }\n";

#[test]
fn completion_offers_only_the_add_ons_that_fit() {
    let all = ["cache()", "retry()", "same()", "shout()"].as_slice();
    for (code, expected) in [
        ("fn f(s: string): string->▏ => s", all),
        // Before the body is written, and with more of the file below.
        ("fn f(s: string): string->▏", all),
        ("fn f(s: string): string->▏\nlet x = 1", all),
        (
            "fn f(n: int): string->▏ => \"s\"",
            &["cache()", "retry()", "shout()"],
        ),
        (
            "fn f(n: int): int->▏ { return n }",
            &["cache()", "retry()", "same()"],
        ),
        (
            "fn f(n: int, m: int = 1): int->▏ => n",
            &["cache()", "retry()"],
        ),
        ("fn f(n: int): int->re▏ => n", &["retry()"]),
        ("fn f(n: int): int->re▏(2) => n", &["retry"]),
        ("fn f(act: fn(int): int): int?->▏ => 1", &["retry()"]),
        ("fn f(n: int): list<int>->▏ => [n]", &["cache()", "retry()"]),
        // After a guard and after another add-on.
        (
            "fn ok(): bool => true\nfn f(n: int): int->can(ok)->▏ => n",
            &["cache()", "retry()", "same()"],
        ),
        (
            "fn f(n: int): int->retry(times: 2)->▏ => n",
            &["cache()", "retry()", "same()"],
        ),
        // A kept value never covers these.
        ("fn f(s: hidden string): int->▏ => 1", &["retry()"]),
        ("fn f(n: int): hidden string->▏ => \"s\"", &["retry()"]),
        (
            "sealed type Html with [string] {}\nstruct Page { html: Html }\nfn f(p: Page): Page->▏ => p",
            &["retry()", "same()"],
        ),
        // The file's own, private or not.
        (
            "modifier own<T> on fn(): T => next()\nfn f(): int->▏ => 1",
            &["cache()", "own()", "retry()"],
        ),
        // Nothing else takes an add-on, and a guard comes first.
        (
            "fn ok(): bool => true\nfn f(n: int): int->▏->can(ok) => n",
            &[],
        ),
        ("struct P { x: int\n fn f(this): int->▏ => 1 }", &[]),
        ("let f = fn(n: int): int->▏ => n", &[]),
        ("fn g() {\n fn f(n: int): int->▏ => n\n}", &[]),
    ] {
        let mut items = offered(&format!("{USING}{code}"));
        items.sort();
        assert_eq!(items, expected, "{code}");
    }
    // A result type can stand here too.
    let items = offered(&format!(
        "{USING}struct Point {{ x: int }}\nfn f()->▏ {{ }}"
    ));
    assert!(items.contains(&"retry()".into()) && items.contains(&"Point".into()));
    // An ordinary call keeps its own list.
    let items = offered(&format!("{USING}fn f(s: string): string => s->▏"));
    assert!(items.contains(&"upper()".into()) && !items.contains(&"retry()".into()));
    // A file without imports has its own.
    let own = "modifier own<T> on fn(..): T => next()\nmodifier other on fn(..): int => next()\n";
    assert_eq!(offered(&format!("{own}fn f(): string->▏")), ["own()"]);
    let mut items = offered("import './lib.kscript' { ▏");
    items.sort();
    assert_eq!(items, ["cache", "retry", "same", "shout", "unlisted"]);
}

fn described(main: &str) -> Value {
    let (ok, text, _) = run_command("describe", main, LISTED);
    assert!(ok, "{text}");
    serde_json::from_str::<Value>(&text).unwrap()["result"].take()
}

#[test]
fn describe_lists_add_ons_and_what_each_function_takes() {
    let data = described(&format!(
        "{USING}struct Point {{ x: int }}\nfn f(s: string): string => s\nfn g(n: int)->retry() {{ }}\n"
    ));
    let names = |items: &Value| -> Vec<String> {
        let mut names: Vec<_> = items
            .as_array()
            .into_iter()
            .flatten()
            .map(|item| item["name"].as_str().or(item.as_str()).unwrap().to_owned())
            .collect();
        names.sort();
        names
    };
    // One without a body can be used nowhere.
    assert_eq!(
        names(&data["addOns"]),
        ["cache", "private", "retry", "same", "shout", "unlisted"]
    );
    let find = |list: &str, name: &str| {
        let items = data[list].as_array().unwrap();
        items.iter().find(|i| i["name"] == name).unwrap().clone()
    };
    let retry = find("addOns", "retry");
    assert_eq!(retry["on"], "fn(..): T");
    assert_eq!(retry["exported"], true);
    assert_eq!(retry["parameters"][0]["type"], "int");
    assert_eq!(retry["parameters"][0]["default"], true);
    assert_eq!(
        names(&find("functions", "f")["fits"]),
        ["cache", "retry", "same", "shout"]
    );
    assert_eq!(names(&find("functions", "g")["fits"]), ["cache", "retry"]);
    // Nobody wrote the constructor.
    assert!(find("functions", "Point")["fits"].is_null());
}

/// The list and the `->` agree for every pair here.
#[test]
fn what_is_listed_is_what_compiles() {
    let types = "struct P { x: int }\nenum Kind { a, b }\nsealed type Html with [string] {}\n\
                 struct Page { html: Html }\nmodifier point on fn(P): P => next()\n\
                 modifier pair<A, B> on fn(A, A): B => next()\nmodifier list on fn(list<P>): P? => next()\n";
    let headers = [
        "f(): int",
        "f(n: int): int",
        "f(n: int?): int?",
        "f(p: P): P",
        "f(p: P, q: P): Kind",
        "f(p: P, q: int): Kind",
        "f(s: string, (a: int | b: int)): string",
        "f(p: list<P>): P?",
        "f(p: list<P>): list<P>",
        "f(p: Page): Page",
        "f(h: hidden string): int",
        "f<T>(items: list<T>): T?",
        "f(act: fn(int): int): int",
    ];
    for header in headers {
        let main =
            format!("{USING}{types}fn {header} {{ throw {{type: \"E\", message: \"m\"}} }}\n");
        let data = described(&main);
        let items = data["functions"].as_array().unwrap();
        let fits = &items.iter().find(|i| i["name"] == "f").unwrap()["fits"];
        for name in [
            "retry", "shout", "same", "cache", "declared", "point", "pair", "list",
        ] {
            let used = main.replace(" { throw", &format!("->{name}() {{ throw"));
            let (ok, text, _) = run(&used, LISTED);
            let listed = fits.as_array().is_some_and(|f| f.iter().any(|n| n == name));
            assert_eq!(ok, listed, "{header} {name}: {text}");
        }
    }
}
