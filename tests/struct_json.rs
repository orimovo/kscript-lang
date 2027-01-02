//! `json field read function`: what JSON writes of a struct, and how it is
//! read back from a text.
use crate::support::program::Program;

const BIG: &str = r#"struct Big {
    digits: string
    json digits read fromText
}
fn fromText(value: string): Big {
    if value->contains(".") { throw Type "no fraction" }
    return Big(digits: value)
}
struct Row { id: Big, many: list<Big> }
fn raw(v: any): any => v
fn big(v: any): string {
    let x: Big = v catch Type => return "Type"
    return x.digits
}
"#;

fn program(body: &str) -> Program {
    Program::new(&format!("{BIG}{body}"))
}

#[test]
fn a_struct_is_written_as_the_field_and_read_from_a_text() {
    program(
        r#"let b = Big(digits: "123456789012345678901234567890")
echo b->toJson()
echo [b, b]->toJson()
echo Row(id: b, many: [b])->toJson()
let read: Row = '{"id":"99999999999999999999999","many":["1",2]}'->parseJson()
echo read->toJson()
echo read.many[1].digits
var w = Big(digits: "8")
w = w->set("digits", "9")
echo w->toJson()
let literal: Big = {digits: "7"}
echo literal->toJson()
let again: Big = raw(w)
echo again->toJson()"#,
    )
    .prints(concat!(
        "\"123456789012345678901234567890\"\n",
        "[\"123456789012345678901234567890\",\"123456789012345678901234567890\"]\n",
        "{\"id\":\"123456789012345678901234567890\",\"many\":[\"123456789012345678901234567890\"]}\n",
        "{\"id\":\"99999999999999999999999\",\"many\":[\"1\",\"2\"]}\n",
        "2\n\"9\"\n\"7\"\n\"9\""
    ));
}

#[test]
fn a_value_that_the_reader_does_not_take_is_a_type_failure() {
    program(
        r#"echo big(5)
for v in [raw("1.5"), raw(1.5), raw(true), raw([1])] { echo big(v) }"#,
    )
    .prints("5\nType\nType\nType\nType");
}

#[test]
fn a_line_that_cannot_stand_is_refused_at_check() {
    for (line, code, at) in [
        ("json nope read f", "KS_FIELD", "nope"),
        ("json secret read f", "KS_FIELD", "secret"),
        ("json covered read f", "KS_FIELD", "covered"),
        ("json digits read missing", "KS_TYPE", "missing"),
        ("json digits read wrong", "KS_TYPE", "wrong"),
        (
            "json digits read f\n    json digits read f",
            "KS_DUPLICATE",
            "json",
        ),
    ] {
        let source = format!(
            "struct Big {{
    digits: string
    secret: private string = \"s\"
    covered: hidden string = \"h\"
    {line}
}}
fn f(v: string): Big => Big(digits: v)
fn wrong(v: int): Big => Big(digits: \"1\")
"
        );
        let failed = Program::new(&source).invoke("check", &[], 1);
        assert_eq!(failed["code"], code, "{line}: {failed}");
        let place = source.find(line).unwrap() + line.rfind(at).unwrap();
        assert_eq!(failed["start"], place, "{line}: {failed}");
    }
}

#[test]
fn a_reader_uses_its_argument_alone_and_other_structs_are_as_before() {
    let failed = Program::new(
        "struct Big {
    digits: string
    json digits read fromText
}
fn fromText(value: string): Big {
    echo value
    return Big(digits: value)
}
",
    )
    .invoke("check", &[], 1);
    assert_eq!(failed["code"], "KS_CHECK", "{failed}");
    Program::new("struct K { json: int, read: string }\necho K(json: 1, read: \"a\")->toJson()")
        .prints("{\"json\":1,\"read\":\"a\"}");
}

/// The editor offers what can stand on the line.
#[test]
fn the_names_on_the_line_are_completed() {
    let source = "struct Big {
    digits: string
    count: int = 0
    secret: private string = \"s\"
    covered: hidden string = \"h\"
    json digits read fromText
}
fn fromText(value: string): Big => Big(digits: value)
fn other(value: int): Big => Big(digits: \"1\")
";
    for (after, offered) in [
        ("    json ", &["digits", "count"][..]),
        ("json digits read ", &["fromText"][..]),
    ] {
        let at = source.find(after).unwrap() + after.len();
        let found = Program::new(source).invoke("complete", &[&at.to_string()], 0);
        let items: Vec<&str> = found["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.as_str().unwrap())
            .collect();
        assert_eq!(items, offered, "{after}: {found}");
    }
}

/// What reads and writes as a text is told so, and what cannot stand is
/// refused while compiling.
#[test]
fn the_schema_and_the_checks_know_the_reader() {
    program(
        r#"echo Big.schema->toJson()
struct Holder { id: Big }
echo Holder.schema->get("properties")->toJson()"#,
    )
    .prints("{\"title\":\"Big\",\"type\":\"string\"}\n{\"id\":{\"type\":\"string\"}}");
    for (source, code) in [
        (
            "type Covered with [string] { hidden: true }
struct S { digits: Covered
    json digits read f }
fn f(v: string): S => S(digits: v)",
            "KS_FIELD",
        ),
        (
            "fn reads(v: string): bool { let x: list<Big> = raw(v)
    return x.length > 0 }
type Text with [string] { check: reads }",
            "KS_CHECK",
        ),
        (
            "fn reads(v: string): bool { let x: Big = raw(v)
    return x.digits == v }
type Text with [string] { check: reads }",
            "KS_CHECK",
        ),
        (
            "type Covered with [string] { hidden: true }
struct S { digits: list<Covered>
    json digits read f }
fn f(v: string): S => S(digits: [v])",
            "KS_FIELD",
        ),
        (
            "fn reads(v: string): bool { let x: Big = raw(v) catch Type => return false
    return true }
type Text with [string] { check: reads }",
            "KS_CHECK",
        ),
    ] {
        let failed = program(source).invoke("check", &[], 1);
        assert_eq!(failed["code"], code, "{source}: {failed}");
    }
}

/// Data reaches the struct only through the reader, wherever it stands.
#[test]
fn an_object_from_data_is_refused() {
    program(
        r#"struct Held { big: Big }
fn one(text: string): string {
    let x: Big = text->parseJson() catch Type => return "Type"
    return x.digits
}
fn listed(text: string): string {
    let x: list<Big> = text->parseJson() catch Type => return "Type"
    return x[0].digits
}
fn held(text: string): string {
    let x: Held = text->parseJson() catch Type => return "Type"
    return x.big.digits
}
echo one('{"digits":"1.5"}')
echo one('{"digits":"3"}')
echo one('"3"')
echo listed('[{"digits":"1.5"}]')
echo listed('["3"]')
echo held('{"big":{"digits":"1.5"}}')
echo held('{"big":"3"}')
echo big({digits: "3"}->toJson()->parseJson())
let optional: Big? = raw(null)
echo optional == null"#,
    )
    .prints("Type\nType\n3\nType\n3\nType\n3\nType\ntrue");
}

/// A written field that leads back to its struct ends, and does not crash.
#[test]
fn a_schema_of_a_struct_that_writes_itself_ends() {
    for structs in [
        "struct B { inner: B?, n: int = 1
    json inner read f }
fn f(v: string): B => B(inner: null)",
        "struct B { inner: list<B> = []
    json inner read f }
fn f(v: string): B => B(inner: [])",
        "struct B { other: C?
    json other read f }
struct C { back: B?
    json back read g }
fn f(v: string): B => B(other: null)
fn g(v: string): C => C(back: null)",
    ] {
        let found =
            Program::new(&format!("{structs}\necho B.schema->toJson()")).run(&["main.kscript"]);
        assert!(found.to_string().contains("object"), "{structs}: {found}");
    }
}

/// Two structs with the same fields are two structs: each keeps its own rules.
#[test]
fn structs_with_the_same_fields_stay_apart() {
    const TWO: &str = r#"struct Bb { s: string
    json s read fb
    fn who(): string => "b" }
struct A { s: string
    rule s != "9"
    json s read fa
    fn who(): string => "a" }
fn fb(v: string): Bb => Bb(s: v)
fn fa(v: string): A => A(s: v)
"#;
    Program::new(&format!(
        "{TWO}echo [A(s: \"1\"), Bb(s: \"2\")]->map(fn(z) => z->who())"
    ))
    .prints("[a, b]");
    // The one is not taken for the other.
    let (failed, _) = Program::new(&format!(
        "{TWO}fn raw(v: any): any => v\nfn take(a: A) {{ echo a.s }}\ntake(raw(Bb(s: \"2\")))"
    ))
    .stops("KS_TYPE");
    assert!(failed["code"] == "KS_TYPE", "{failed}");
    let (failed, _) = Program::new(&format!(
        "{TWO}echo Bb(s: \"9\")->toJson()\necho A(s: \"9\")"
    ))
    .stops("KS_REFINEMENT");
    assert_eq!(failed["calls"][0]["span"]["line"], 11, "{failed}");
}

/// A write whose name or content comes from data is data: the struct takes it
/// only through its reader.
#[test]
fn a_write_from_data_does_not_keep_the_struct() {
    program(
        r#"fn kept(v: any): string {
    let x: Big = v catch Type => return "Type"
    return x.digits
}
let b = Big(digits: "1")
echo kept(b->merge(raw('{"digits":"1.5"}'->parseJson())))
echo kept(b->set(raw("digits"), "1.5"))
var m: any = b
m[raw("digits")] = "1.5"
echo kept(m)
echo kept(b->set("digits", "2"))
echo kept(b->merge({digits: raw("3")}))"#,
    )
    .prints("Type\nType\nType\n2\n3");
}

#[test]
fn a_written_text_goes_to_the_reader_and_a_refused_reader_has_a_place() {
    program(
        r#"let b: Big = "5"
echo b->toJson()
let s = "6"
let c: Big = s
echo c.digits
fn f(): Big => "7"
echo f().digits
let many: list<Big> = ["8"]
echo many[0].digits"#,
    )
    .prints("\"5\"\n6\n7\n8");
    let failed = Program::new(
        "struct B { s: string
    json s read f }
fn f(v: string): B {
    echo v
    return B(s: v)
}
",
    )
    .invoke("check", &[], 1);
    assert_eq!(failed["code"], "KS_CHECK", "{failed}");
    assert_eq!(failed["span"]["line"], 2, "{failed}");
}
