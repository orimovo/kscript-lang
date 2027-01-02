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

#[test]
fn a_write_in_a_loop_or_a_try_forgets_what_was_proved() {
    const SHAPES: &str = r#"struct U { name: string }
fn greet(u: U): string => "hi {u.name}"
struct S { user: U? = null }
var s = S(user: U(name: "a"))
"#;
    for body in [
        "if s.user != null { for i in 0..2 { echo greet(s.user)\n s.user = null } }",
        "var n = 0\nif s.user != null { while n < 2 { echo greet(s.user)\n s.user = null\n n += 1 } }",
        "if s.user != null { try { s.user = null\n throw \"x\" } catch { echo 1 }\n echo greet(s.user) }",
    ] {
        let refused = Program::new(&format!("{SHAPES}{body}")).invoke("check", &[], 1);
        assert_eq!(refused["code"], "KS_NULLABLE", "{body}: {refused}");
    }
    let method = r#"struct U { name: string }
fn greet(u: U): string => "hi {u.name}"
struct S { user: U? = null
    fn run() { if this.user != null { for i in 0..2 { echo greet(this.user)
        this.user = null } } } }
var s = S(user: U(name: "a"))
s->run()
"#;
    Program::new(method).invoke("check", &[], 1);
}

#[test]
fn a_struct_writes_its_own_private_fields() {
    Program::new(
        r#"struct K { n: private set int = 0, p: int = 1, q: private string = "x"
    fn bump() { this.n += 1 }
    fn rename(v: string) { this.q = v }
    fn read(): string => "{this.n} {this.p}"
}
struct Inner { c: private set int = 0, free: int = 0
    fn up() { this.c += 1 } }
struct Outer { inner: Inner = Inner(), many: list<Inner> = [Inner()], by: map<Inner> = {a: Inner()} }
var k = K()
k.p = 5
k->bump()
k->bump()
k->rename("y")
echo k->read()
var o = Outer()
o.inner.free = 2
o.many[0].free = 3
o.by["a"].free = 4
o.many[1] = Inner()
echo o"#,
    )
    .prints(
        "2 5\n{inner: {c: 0, free: 2}, many: [{c: 0, free: 3}, {c: 0, free: 0}], by: {a: {c: 0, free: 4}}}",
    );
}

#[test]
fn a_value_written_through_another_struct_does_not_keep_its_private_fields() {
    let (failed, _) = Program::new(
        r#"struct Admin { level: private set int = 0, name: string = "a" }
struct Guest { level: int = 0, name: string = "a" }
var g: Guest = Admin()
g.level = 99
let back: any = g
let admin: Admin = back
echo admin"#,
    )
    .stops("KS_PRIVATE");
    assert_eq!(failed["span"]["line"], 6, "{failed}");
}

#[test]
fn a_write_does_not_go_through_a_value_of_type_any() {
    const SHAPES: &str = r#"struct B { used: int = 0
    cap: int = 1
    rule used <= cap }
struct H { a: any = B()
    l: list<any> = [B()]
    m: map = {a: {b: 1}} }
var h = H()
"#;
    for body in ["h.a.used = 5", "h.l[0].used = 7", "h.m[\"a\"][\"b\"] = 2"] {
        let refused = Program::new(&format!("{SHAPES}{body}")).invoke("check", &[], 1);
        assert_eq!(refused["code"], "KS_TYPE", "{body}: {refused}");
    }
    Program::new(&format!("{SHAPES}h.a = 5\nh.m[\"c\"] = 3\necho h.a")).prints("5");
}

const WRITTEN: &str = r#"struct P { name: string, age: int = 0 }
fn raw(v: any): any => v
var p = P(name: "a")
"#;

#[test]
fn a_written_set_or_merge_takes_only_fields_at_their_types() {
    for (body, code) in [
        ("p->set(\"age\", \"old\")", "KS_TYPE"),
        ("p->set(\"nope\", 1)", "KS_FIELD"),
        ("p->merge({age: \"9\"})", "KS_TYPE"),
        ("p->merge({name: \"b\", nope: 1})", "KS_FIELD"),
        ("p->merge({age: 1, age: 2})", "KS_DUPLICATE"),
        ("p = p->set(\"nope\", 1)", "KS_FIELD"),
        (
            "struct H { u: P = P(name: \"h\") }\nvar h = H()\nh.u = h.u->set(\"nope\", 1)",
            "KS_FIELD",
        ),
        (
            "var l: list<P> = [p]\nl[0] = l[0]->set(\"nope\", 1)",
            "KS_FIELD",
        ),
        (
            "interface I { name: string }\nvar i: I = {name: \"a\"}\ni->set(\"nope\", 1)",
            "KS_FIELD",
        ),
        (
            "struct H { l: list<P> = [P(name: \"h\")] }\nvar h = H()\nlet i = 0\nh.l[i] = h.l[i]->set(\"nope\", 1)",
            "KS_FIELD",
        ),
        ("var r = parallel { a: 1 }\nr->set(\"a\", \"x\")", "KS_TYPE"),
        ("p = p->set(\"age\", 2)->merge({nope: 1})", "KS_FIELD"),
    ] {
        let failed = Program::new(&format!("{WRITTEN}{body}\n")).invoke("check", &[], 1);
        assert_eq!(failed["code"], code, "{body}: {failed}");
    }
}

#[test]
fn a_write_that_data_names_or_fills_is_checked_when_it_runs() {
    Program::new(&format!(
        "{WRITTEN}p = p->set(raw(\"age\"), 4)\np = p->merge(raw({{name: \"b\"}}))\necho p"
    ))
    .prints("{name: b, age: 4}");
    for (body, code) in [
        ("p->set(raw(\"nope\"), 1)", "KS_FIELD"),
        ("p->merge(raw({nope: 1}))", "KS_FIELD"),
        ("p = p->set(raw(\"age\"), \"old\")", "KS_TYPE"),
        ("p = p->merge(raw({age: \"old\"}))", "KS_TYPE"),
        ("p = p->set(\"age\", raw(\"old\"))", "KS_TYPE"),
        ("p = p->merge({age: raw(\"old\")})", "KS_TYPE"),
    ] {
        Program::new(&format!("{WRITTEN}{body}\necho p")).stops(code);
    }
}

#[test]
fn a_value_that_a_written_write_refuses_is_caught() {
    Program::new(
        r#"type Small with [int] { max: 10 }
struct Q { n: Small = 1 }
fn raw(v: any): any => v
fn put(q: Q, n: int): Q {
    let next: Q = q->set("n", n) catch Type => Q(n: 2)
    return next
}
var q = Q()
echo put(q, 11).n
try { q->set("n", raw(12)) } catch e { echo e.type }
try { q->merge({n: raw("x")}) } catch e { echo e.type }
try { q->set(raw("nope"), 1) } catch e { echo e.code }
try { q->merge(raw({nope: 1})) } catch e { echo e.code }
echo q.n"#,
    )
    .prints("2\nType\nType\nKS_FIELD\nKS_FIELD\n1");
}

#[test]
fn a_struct_that_gains_a_field_elsewhere_is_a_plain_map() {
    Program::new(&format!(
        "{WRITTEN}echo p->set(\"nope\", 1)->keys()\necho p->merge({{q: 1}})->keys()\necho p->set(raw(\"z\"), 1)->keys()"
    ))
    .prints("[name, age, nope]\n[name, age, q]\n[name, age, z]");
}

#[test]
fn a_shape_keeps_a_new_key_after_a_write_that_is_kept() {
    Program::new(
        r#"fn raw(v: any): any => v
var r = parallel { a: 1 }
r->set("x", 2)
r = r->set(raw("y"), 3)
r->merge({ z: 4, a: 5 })
echo r->keys()
echo r.a
r = raw({a: 6, parsed: 1})
echo r->keys()
var q = parallel { a: 1 }
q->set("x", 2)
echo q->keys()
let m = r->set("w", 1)
echo m->keys()"#,
    )
    .prints("[a, x, y, z]\n5\n[a]\n[a, x]\n[a, w]");
}

#[test]
fn a_write_gives_marks_back_along_its_own_path_only() {
    Program::new(
        r#"struct Inner { c: private set int = 0, free: int = 0
    fn up() { this.c += 1 } }
struct Deep { by: map<list<Inner>> = {a: [Inner(), Inner()]}, n: list<int> = [] }
struct Outer { deep: Deep = Deep() }
var o = Outer()
o.deep.by["a"][1].free = 2
o.deep.by["a"][0].free = 3
o.deep.n[0] = 1
o.deep.by["b"] = [Inner()]
o.deep.by["b"][0].free += 4
o.deep.by["a"][2] = Inner()
o.deep.by["a"][1].free = 5
echo o"#,
    )
    .prints(
        "{deep: {by: {a: [{c: 0, free: 3}, {c: 0, free: 5}, {c: 0, free: 0}], b: [{c: 0, free: 4}]}, n: [1]}}",
    );
}
