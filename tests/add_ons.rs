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

fn run_command(command: &str, main: &str, lib: &str) -> (bool, String, Value) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "kscript-add-ons-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("main.kscript"), main).unwrap();
    fs::write(dir.join("lib.kscript"), lib).unwrap();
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

// How an add-on runs is undecided, so a fitting one never compiles to nothing.
#[test]
fn a_fitting_add_on_is_refused_rather_than_skipped() {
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
        "fn a(): int->once(5) => 1",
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
