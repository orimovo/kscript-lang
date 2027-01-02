//! `this.count += 1` and `row.field = v`: a write of a field of a struct, which
//! gives a new value checked as a written one is.
use crate::support::program::Program;

const BOX: &str = r#"type Small with [int] { max: 10 }
struct Inner { total: Small = 1, names: list<string> = [] }
struct Box {
    count: int = 0
    used: int = 0
    cap: int = 1
    parent: map = {}
    rows: list<Inner> = [Inner()]
    inner: Inner = Inner()
    rule used <= cap

    fn bump() { this.count += 1 }
    fn add(name: string): int {
        this.inner.names[this.inner.names.length] = name
        this.parent[name] = "x"
        this.rows[0].total += 2
        return this.count
    }
}
"#;

fn with_box(body: &str) -> Program {
    Program::new(&format!("{BOX}{body}"))
}

#[test]
fn a_method_and_a_var_write_fields_and_items_and_others_keep_the_value() {
    with_box(
        r#"var b = Box()
b->bump()
b->bump()
let before = b
echo b->add("a")
echo b.count
echo b.inner.names
echo b.parent
echo b.rows[0].total
echo before.rows[0].total
b.used = 1
b.inner.total += 2
echo "{b.used} {b.inner.total} {before.used} {before.inner.total}""#,
    )
    .prints("2\n2\n[a]\n{a: x}\n3\n1\n1 3 0 1");
}

#[test]
fn a_write_runs_the_checks_of_every_struct_on_its_way() {
    // The rule between two fields, and the type of a field inside a field.
    for body in [
        "var b = Box()\nb.used = 2\n",
        "var b = Box()\nlet n = \"99\"->toInt()\nb.inner.total = n\n",
        "var b = Box()\nlet n = \"99\"->toInt()\nb.rows[0].total = n\n",
    ] {
        with_box(body).stops("KS_REFINEMENT");
    }
}

#[test]
fn a_method_that_fails_leaves_the_var_as_it_was() {
    with_box(
        r#"struct Job {
    done: int = 0
    fn work(): int {
        this.done = 5
        throw Gone {message: "no"}
    }
}
error Gone {}
var job = Job()
try { job->work() } catch Gone { echo job.done }"#,
    )
    .prints("0");
}

#[test]
fn a_write_that_cannot_stand_is_refused_at_check() {
    for (body, code) in [
        ("let b = Box()\nb.count = 1\n", "KS_IMMUTABLE"),
        ("let b = Box()\nb->bump()\n", "KS_IMMUTABLE"),
        ("var b = Box()\nb.nothing = 1\n", "KS_FIELD"),
        ("var b = Box()\nb.inner.nothing = 1\n", "KS_FIELD"),
        ("var b = Box()\nb.count = \"x\"\n", "KS_TYPE"),
        ("var b: Box? = Box()\nb.count = 1\n", "KS_NULLABLE"),
    ] {
        let failed = with_box(body).invoke("check", &[], 1);
        assert_eq!(failed["code"], code, "{body}: {failed}");
    }
}

#[test]
fn a_private_field_is_written_only_where_it_is_declared() {
    let program = Program::new(
        r#"import "./kept.kscript" { Kept, make }
var k = make()
k.secretCount = 2
"#,
    )
    .file(
        "kept.kscript",
        "export struct Kept { secretCount: private int = 0 }\nexport fn make(): Kept => Kept()\n",
    );
    assert_eq!(program.invoke("check", &[], 1)["code"], "KS_PRIVATE");
}
