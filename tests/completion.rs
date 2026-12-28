use serde_json::{Value, json};
use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

fn complete(marked: &str) -> Value {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ks-complete-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("measure.kscript"),
        "export fn docblock(s: string): int => s.length",
    )
    .unwrap();
    let script = dir.join("main.kscript");
    let (before, after) = marked.split_once('▏').unwrap();
    fs::write(&script, format!("{before}{after}")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg("complete")
        .arg(script)
        .arg(before.len().to_string())
        .output()
        .unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert!(out.status.success(), "{out:?}");
    serde_json::from_slice::<Value>(&out.stdout).unwrap()["result"].take()
}

#[test]
fn members_in_incomplete_functions_use_parameters_and_prior_locals() {
    for (source, items) in [
        ("fn f(mail: email) => mail.▏", json!(["local", "domain"])),
        ("fn f(mail?: email) { return mail?.do▏", json!(["domain"])),
        ("fn f(mail: email) { if mail.do▏", json!(["domain"])),
        (
            "fn f(names: list) { for name in names->fi▏",
            json!(["first()", "filter()"]),
        ),
        ("fn f(rows: list<int>) { echo rows->jo▏", json!(["join()"])),
        ("fn f() { var id = @Joan; echo id.▏", json!(["name"])),
        ("fn f() { const delay = 2h; echo delay.h▏", json!(["hours"])),
        (
            "fn f() { let mail: email = 'a@b.com'; echo mail.do▏",
            json!(["domain"]),
        ),
        (
            "fn f(mail: email) { let copy = mail; return [copy.do▏",
            json!(["domain"]),
        ),
        (
            "type Tag with [handle] { min: 2 }\nfn f(tag: Tag) => tag.na▏",
            json!(["name"]),
        ),
    ] {
        assert_eq!(complete(source)["items"], items, "{source}");
    }
}

#[test]
fn shadowing_and_loop_lifetimes_follow_the_compiler() {
    let outer = "fn f(value: email) { if true { let value = @Joan; ";
    for (tail, items) in [
        ("while (value.na▏", json!(["name"])),
        ("while true { echo value.▏", json!(["name"])),
        ("} else { echo value.▏", json!(["local", "domain"])),
        ("}\nreturn value.▏", json!(["local", "domain"])),
        ("if true { let value = value.na▏", json!(["name"])),
        ("if true { let value = unknown(); echo value.▏", json!([])),
        ("for value in 0..3 { echo value->a▏", json!(["abs()"])),
        ("for value in [1] { echo value.▏", json!([])),
        ("for value in [1] {}\necho value.▏", json!(["name"])),
    ] {
        assert_eq!(
            complete(&format!("{outer}{tail}"))["items"],
            items,
            "{tail}"
        );
    }
}

#[test]
fn inaccessible_or_unrelated_names_do_not_supply_members() {
    for source in [
        "let mail: email = 'a@b.com'\nfn f() { return mail.▏",
        "fn f(mail: email) {}\necho mail.▏",
        "fn f() { echo mail.do▏main; let mail: email = 'a@b.com' }",
        "if true { let mail: email = 'a@b.com' } else { echo mail.▏",
        "let mail = @Joan; echo other.mail.▏",
        "let mail = @Joan; let mail.▏",
        "let mail: email? = null; echo mail.▏",
    ] {
        assert_eq!(complete(source)["items"], json!([]), "{source}");
    }
}

#[test]
fn utf8_edit_replaces_the_full_identifier_without_duplicating_parentheses() {
    let prefix = "// 🧭\r\nfn format(名: string) {\r\n    return 名->";
    for (suffix, item) in [("", "upper()"), ("()", "upper")] {
        let source = format!("{prefix}up▏錯{suffix}\r\n}}");
        assert_eq!(
            complete(&source),
            json!({"start":prefix.len(),"end":prefix.len()+"up錯".len(),"items":[item]})
        );
    }
}

#[test]
fn comments_strings_and_nested_literals_are_not_completion_sites() {
    let prefix = "fn show(first: list, limit: int) {}\nlet mail: email = 'a@b.com'\n";
    for tail in [
        "// mail.do▏",
        "/* mail.do▏ */",
        "echo \"mail.do▏\"",
        "echo 'mail.do▏'",
        "mail->show(▏",
        "show([1, ▏",
        "show({a: 1, ▏",
        "show(first: ▏",
        "show(first: [1] ▏",
    ] {
        assert_eq!(
            complete(&format!("{prefix}{tail}"))["items"],
            json!([]),
            "{tail}"
        );
    }
    assert_eq!(
        complete(&format!("{prefix}show(first: [1, 2], li▏mit: 3)"))["items"],
        json!(["limit"])
    );
}

#[test]
fn fence_members_follow_the_visible_handler_signature() {
    let literal = "let x = ```measure\nhello\n```\necho x->";
    let bound = format!("import './measure.kscript' as measure\n{literal}");
    let missing = format!("import './hidden.kscript' as measure\n{literal}");
    for (prefix, suffix, items) in [
        (literal, "upp▏", json!(["upper()"])),
        (&bound, "ab▏", json!(["abs()"])),
        (&bound, "upp▏", json!([])),
        (&missing, "upp▏", json!([])),
    ] {
        assert_eq!(complete(&format!("{prefix}{suffix}"))["items"], items);
    }
}

#[test]
fn a_contract_offers_only_its_own_methods() {
    let contract =
        "interface Store { fn read(key: string): string\n fn write(key: string): bool }\n";
    for (tail, items) in [
        ("fn f(s: Store) => s->▏", json!(["read()", "write()"])),
        ("fn f(s: Store) => s->re▏", json!(["read()"])),
        // Nothing of the map or of a struct behind it.
        ("fn f(s: Store) => s->ke▏", json!([])),
    ] {
        assert_eq!(
            complete(&format!("{contract}{tail}"))["items"],
            items,
            "{tail}"
        );
    }
}

#[test]
fn a_generic_instance_offers_its_fields_and_the_types_inside_its_brackets() {
    let decls =
        "struct Issue { title: string }\nstruct Page<T> { items: list<T>, next: string? = null }\n";
    for (tail, items) in [
        ("fn f(p: Page<Issue>) => p.▏", json!(["items", "next"])),
        ("fn f(p: Page<Issue>) => p.ne▏", json!(["next"])),
        ("let x: Page<Is▏", json!(["Issue"])),
        ("let x: list<Page<Is▏", json!(["Issue"])),
        // A comparison is not a type position.
        ("let a = 1\necho Page < Is▏", json!([])),
    ] {
        assert_eq!(
            complete(&format!("{decls}{tail}"))["items"],
            items,
            "{tail}"
        );
    }
}

#[test]
fn own_methods_and_both_arrows_are_completed() {
    for (source, items) in [
        (
            "fn shout(self: string): string => self\nfn f(name: string) => name->sho▏",
            json!(["shout()"]),
        ),
        ("fn f(name: string?) => name?->upp▏", json!(["upper()"])),
    ] {
        assert_eq!(complete(source)["items"], items, "{source}");
    }
}

#[test]
fn a_set_offers_add_and_not_push() {
    let names = |source: &str| complete(source)["items"].clone();
    let own = names("var tags: set<string> = []\ntags->ad▏");
    assert_eq!(own, json!(["add()"]));
    assert_eq!(names("var tags: set<string> = []\ntags->pus▏"), json!([]));
    assert_eq!(
        names("var tags: set<string> = []\ntags->unio▏"),
        json!(["union()"])
    );
    assert_eq!(names("fn f(tags: set<int>) => tags->ad▏"), json!(["add()"]));
}
