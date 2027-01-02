//! Which fields of a model a value from elsewhere reaches: only declared,
//! visible ones. Naming a field in code at the call is the way to the others.
use crate::model_records::Project;

const LIB: &str = r#"
export fn give(self: Model, row: map): Self => row
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, hidden?: bool }
export interface Model { table: string }
export enum Filled { Id }
export type Id with [int] { min: 1 }
export fn block(name: string, table: string? = null): Model => {table: table ?? "-"}
export fn field(self: Model, name: string, type: FieldType): Model => self
fn one(v: any): string => v->isHidden() ? "hidden" : "{v}"
fn show(values: map): string => values->keys()->map(fn(k) => "{k}:{one(values[k])}")->join(" ")
export fn where(self: Model, values?: Self.Partial, test?: Self.Filter): string => test == null ? show(values ?? {}) : "{test}"
export fn update(self: Model, id: any, changes: Self.Partial): string => show(changes)
export fn create(self: Model, values: Self.New): string => show(values)
export fn save(self: Model, values: Self): string => show(values)
export fn sortBy(self: Model, column: Self.Field): string => "sort {column}"
export fn pick(self: Model, fields: list<Self.Field>): string => "pick {fields}"
"#;

const MODELS: &str = r#"
orm Member { id: orm.Id, name: string, token: hidden string = "t" }
orm Plain { id: orm.Id, name: string, token: hidden string }
struct Edit { name: string, token: string }
struct Held { name: string, token: hidden string }
struct Full { id: int, name: string, token: string }
struct Rename { name: string }
enum Sort { name, id }
enum Open { name, token }
enum Other { name, title }
fn raw(v: any): any => v
"#;

fn project() -> Project {
    let p = Project::new();
    p.put("orm.kscript", LIB);
    p
}

#[test]
fn naming_a_field_at_the_call_keeps_working() {
    project().parity(
        &format!(
            "{MODELS}let given: string = raw(\"x\")
echo Member->where(token: given)
echo Member->where(.token == given)
echo Member->update(1, token: given)
echo Member->update(1, {{token: given}})
echo Plain->create(name: \"a\", token: given)
echo Plain->create({{name: \"a\", token: given}})
let whole: Plain = {{id: 1, name: \"a\", token: given}}
echo Plain->save(whole)
echo Plain->save(raw(whole))
echo Member->update(1, Rename(name: \"b\"))
echo Member->sortBy(.name)
echo Member->sortBy(\"name\")
echo Member->pick([.name, id])
fn chosen(by: Sort): string => Member->sortBy(by)
echo chosen(Sort.id)
echo Member->sortBy(.token)
echo Member->pick([token])
fn any_visible(by: Member.Field): string => Member->sortBy(by)
echo any_visible(name)"
        ),
        &[
            "token:x",
            "{field: token, op: eq, value: x}",
            "token:x",
            "token:x",
            "name:a token:hidden",
            "name:a token:hidden",
            "id:1 name:a token:hidden",
            "id:1 name:a token:hidden",
            "name:b",
            "sort name",
            "sort name",
            "pick [name, id]",
            "sort id",
            "sort token",
            "pick [token]",
            "sort name",
        ],
    );
}

#[test]
fn a_record_of_another_shape_reaches_no_hidden_field() {
    let p = project();
    let refused =
        |body: &str, code: &str, at: &str| p.refused(&format!("{MODELS}{body}"), code, at);
    let edit = "let edit = Edit(name: \"a\", token: \"x\")\n";
    for call in ["where(edit)", "update(1, edit)", "update(1, changes: edit)"] {
        refused(&format!("{edit}echo Member->{call}"), "KS_HIDDEN", "edit");
    }
    refused(
        &format!("{edit}echo Plain->create(edit)"),
        "KS_HIDDEN",
        "edit",
    );
    // The shape's own type for the field does not matter.
    refused(
        "let held = Held(name: \"a\", token: \"x\")\necho Member->update(1, held)",
        "KS_HIDDEN",
        "held",
    );
    let full = "let full = Full(id: 1, name: \"a\", token: \"x\")\n";
    refused(
        &format!("{full}echo Plain->save(full)"),
        "KS_HIDDEN",
        "full",
    );
}

#[test]
fn data_sets_no_hidden_field() {
    let p = project();
    let stops = |body: &str, at: &str| p.stops(&format!("{MODELS}{body}"), "KS_HIDDEN", at);
    let data = "raw({id: 1, name: \"a\", token: \"x\"})";
    stops(&format!("echo Plain->save({data})"), data);
    let data = "raw({name: \"a\", token: \"x\"})";
    stops(&format!("echo Plain->create({data})"), data);
    // Text decoded into `Field` takes a hidden name as it takes an unknown one.
    p.stops(
        &format!("{MODELS}let by: Member.Field = raw(\"token\")\necho 1"),
        "KS_ENUM",
        "raw(\"token\")",
    );
    let decoded = "'{\"id\":1,\"name\":\"a\",\"token\":\"x\"}'->parseJson()";
    let body = format!("{MODELS}let m: Plain = {decoded}\necho 1");
    p.main(&body);
    let (status, data) = p.invoke(&["run", "main.kscript"]);
    assert_eq!(
        (status, &data["diagnostics"][0]["code"]),
        (Some(3), &"KS_HIDDEN".into())
    );
}

#[test]
fn a_column_is_a_word_or_a_closed_list() {
    let p = project();
    let refused =
        |body: &str, code: &str, at: &str| p.refused(&format!("{MODELS}{body}"), code, at);
    for (kind, value) in [("string", "by"), ("any", "by")] {
        refused(
            &format!("fn f(by: {kind}): string => Member->sortBy(by)"),
            "KS_TYPE",
            value,
        );
        refused(
            &format!("fn f(by: {kind}): string => Member->pick([by])"),
            "KS_TYPE",
            value,
        );
    }
    refused(
        "fn f(by: Open): string => Member->sortBy(by)",
        "KS_HIDDEN",
        "by",
    );
    refused(
        "fn f(by: Other): string => Member->sortBy(by)",
        "KS_FIELD",
        "by",
    );
    // A hidden name is no member of `Field`, so no value of it carries one.
    refused(
        "echo Member->sortBy(Member.Field.token)",
        "KS_ENUM",
        "token",
    );
}

#[test]
fn another_type_does_not_become_a_model_with_a_hidden_field() {
    let p = project();
    let full = "let full = Full(id: 1, name: \"a\", token: \"x\")\n";
    let refused = |body: &str| {
        p.refused(&format!("{MODELS}{full}{body}"), "KS_HIDDEN", "full");
    };
    refused("let m: Plain = full");
    refused("fn f(m: Plain): string => Plain->save(m)\necho f(full)");
}

#[test]
fn a_value_read_as_data_does_not_become_a_model_with_a_hidden_field() {
    let p = project();
    let body = "raw({id: 1, name: \"a\", token: \"x\"})";
    p.stops(
        &format!("{MODELS}let m: Plain = {body}\necho 1"),
        "KS_HIDDEN",
        body,
    );
    // Without a hidden field, data still becomes the model.
    p.parity(
        "orm Open { id: orm.Id, name: string }
fn raw(v: any): any => v
let m: Open = raw({id: 1, name: \"a\"})
echo m.name",
        &["a"],
    );
}

/// A value keeps that it came from the library or from code, whatever is
/// written to it by name.
#[test]
fn a_row_stays_the_model_and_data_never_does() {
    let p = Project::new();
    p.put("orm.kscript", LIB);
    p.grant();
    const MEMBER: &str = "orm Member { id: orm.Id, name: string, note: hidden string? }
fn raw(v: any): any => v
fn put(m: Member): string => Member->save(m)
";
    p.parity(
        &format!(
            "{MEMBER}let row = Member->give({{id: 1, name: \"a\", note: null}})
echo put(row)
let held: Member = raw(row)
echo put(held)
echo put(row->set(\"name\", \"b\"))
let written: Member = {{id: 2, name: \"c\", note: \"n\"}}
let again: Member = raw(written)
echo put(again)"
        ),
        &[
            "id:1 name:a note:null",
            "id:1 name:a note:null",
            "id:1 name:b note:null",
            "id:2 name:c note:hidden",
        ],
    );
    for data in [
        "raw({id: 1, name: \"a\", note: null})",
        "raw({id: 1, name: \"a\"})",
    ] {
        for body in [
            format!("let m: Member = {data}\necho 1"),
            format!("echo put({data})"),
            format!("fn made(): Member => {data}\necho made()"),
        ] {
            p.main(&format!("{MEMBER}{body}"));
            let (status, said) = p.invoke(&["run", "main.kscript"]);
            let code = &said["diagnostics"][0]["code"];
            assert_eq!((status, code), (Some(3), &"KS_HIDDEN".into()), "{body}");
        }
    }
    // A write whose fields data chooses is no write of the model.
    let row = "let row = Member->give({id: 1, name: \"a\", note: null})\nlet sent: map = {}\n";
    p.refused(
        &format!("{MEMBER}{row}echo row->merge(sent)"),
        "KS_HIDDEN",
        "sent",
    );
    p.refused(
        &format!("{MEMBER}{row}let key: string = \"note\"\necho row->set(key, null)"),
        "KS_HIDDEN",
        "key",
    );
}

/// Through a value with no type of its own, a write keeps the model only when
/// it names ordinary fields.
#[test]
fn data_that_chooses_a_field_through_an_untyped_value_ends_the_model() {
    let p = Project::new();
    p.put("orm.kscript", LIB);
    p.grant();
    const MEMBER: &str = "orm Member { id: orm.Id, name: string, note: hidden string? }
fn raw(v: any): any => v
fn put(m: Member): string => Member->save(m)
fn patch(value: any, sent: map): any => value->merge(sent)
fn change(value: any, field: string): any => value->set(field, null)
let row = Member->give({id: 1, name: \"a\", note: null})
let key: string = raw(\"note\")
var r: any = row
const NAMED = \"name\"
";
    for write in [
        "r = r->set(key, null)",
        "r = r->merge(raw({note: null}))",
        "r = r->merge(raw({other: 1}))",
        "r = r->remove(key)",
        "r[key] = null",
        "r.note = \"x\"",
        "r = patch(row, raw({note: null}))",
        "r = r->set(key, \"x\")",
        "r = change(r, \"note\")",
        "var held: map = row\nheld[key] = null\nr = held",
    ] {
        p.main(&format!("{MEMBER}{write}\necho put(r)"));
        let (status, said) = p.invoke(&["run", "main.kscript"]);
        let code = said["diagnostics"][0]["code"].as_str().unwrap_or_default();
        assert_eq!(status, Some(3), "{write}\n{said}");
        assert!(matches!(code, "KS_HIDDEN" | "KS_FIELD"), "{write}\n{said}");
    }
    // Untouched, it stays the model through `any`.
    p.parity(&format!("{MEMBER}echo put(r)"), &["id:1 name:a note:null"]);
}

#[test]
fn a_hook_of_a_model_with_a_hidden_field_takes_a_map() {
    let p = Project::new();
    p.put("orm.kscript", &format!("{LIB}\n").replace(
        "export fn block(name: string, table: string? = null): Model => {table: table ?? \"-\"}",
        "export fn block(name: string, table: string? = null, created: any = null): Model => {table: table ?? \"-\"}",
    ));
    let found = p.refused(
        "fn announce(m: Member) {}
orm Member(created: announce) { id: orm.Id, note: hidden string? }",
        "KS_HIDDEN",
        "announce",
    );
    assert!(found["message"].as_str().unwrap().contains("row: map"));
}

/// The check looks at the value when it runs, whatever type the code gave it.
#[test]
fn a_write_by_data_is_refused_however_the_row_was_typed() {
    let p = Project::new();
    p.put("orm.kscript", LIB);
    p.grant();
    const MEMBER: &str = "orm Member { id: orm.Id, name: string, note: hidden string? }
fn raw(v: any): any => v
fn change<T>(row: T, sent: map): T => row->merge(sent)
let row = Member->give({id: 1, name: \"a\", note: null})
";
    for write in [
        "echo Member->save(change(row, raw({note: null})))",
        "let all = [row]->map(fn(r) => r->merge(raw({note: null})))\necho Member->save(all[0])",
        "echo Member->save((true ? row : row)->merge(raw({name: \"b\"})))",
    ] {
        p.main(&format!("{MEMBER}{write}"));
        let (status, said) = p.invoke(&["run", "main.kscript"]);
        assert_ne!(status, Some(0), "{write}\n{said}");
        assert_eq!(
            said["diagnostics"][0]["code"], "KS_HIDDEN",
            "{write}\n{said}"
        );
    }
    // Fields written at the call keep the row, as for `set`.
    p.parity(
        &format!("{MEMBER}echo Member->save(row->merge({{name: \"b\"}}))"),
        &["id:1 name:b note:null"],
    );
}

/// What one program says about its models holds for it alone.
#[cfg(feature = "testing")]
#[test]
fn two_test_files_do_not_share_what_their_models_are() {
    let p = Project::new();
    p.put("orm.kscript", LIB);
    p.put("kscript.json", "{\"schemaVersion\":1}");
    for (file, model, field) in [
        ("a.test.kscript", "Uuu", "name"),
        ("b.test.kscript", "Bbb", "title"),
    ] {
        p.put(
            file,
            &format!(
                "import './orm.kscript' as orm
orm {model} {{ id: orm.Id, {field}: string, token: hidden string }}
fn save(m: {model}): string => {model}->save(m)
/// A written field keeps the row
fn testAWrittenFieldKeepsTheRow() {{
    let row: {model} = {{id: 1, {field}: \"a\", token: \"t\"}}
    assert(save(row->set(\"{field}\", \"b\")) != \"\")
    assert(save(row->set(\"token\", \"u\")) != \"\")
    assert(save(row->merge({{token: \"v\"}})) != \"\")
}}
"
            ),
        );
    }
    let (status, said) = p.invoke(&["test"]);
    assert_eq!(status, Some(0), "{said}");
}

/// What a written write gives is the model, so the next one keeps it too.
#[test]
fn written_writes_in_a_row_keep_the_model() {
    let p = Project::new();
    p.put("orm.kscript", LIB);
    p.grant();
    const MEMBER: &str = "orm Member { id: orm.Id, name: string, note: hidden string? }
fn renamed(m: Member): Member => m->set(\"name\", \"f\")->set(\"name\", \"g\")
let row = Member->give({id: 1, name: \"a\", note: null})
";
    p.parity(
        &format!(
            "{MEMBER}echo Member->save(row->set(\"name\", \"b\")->merge({{name: \"c\"}}))
echo Member->save(renamed(row))
let next = row->set(\"name\", \"d\")
echo Member->save(next->set(\"name\", \"e\"))"
        ),
        &[
            "id:1 name:c note:null",
            "id:1 name:g note:null",
            "id:1 name:e note:null",
        ],
    );
}

/// Code that names the field in the source keeps the model, whatever type the
/// value has where it is written: nothing that `check` passes then fails.
#[test]
fn a_written_name_keeps_the_model_on_any_receiver() {
    let p = Project::new();
    p.put("orm.kscript", LIB);
    p.grant();
    const MEMBER: &str = "orm Member { id: orm.Id, name: string, note: hidden string? }
fn raw(v: any): any => v
const NAMED = \"name\"
let row = Member->give({id: 1, name: \"a\", note: null})
var l: list<Member> = [row]
var r: any = row
";
    p.parity(
        &format!(
            "{MEMBER}l[0] = l[0]->set(\"name\", \"list\")
echo Member->save(l[0])
echo Member->save([row]->map(fn(x) => x->set(\"name\", \"map\"))[0])
for x in [row] {{ echo Member->save(x->set(\"name\", \"for\")) }}
r = r->set(NAMED, \"constant\")
echo Member->save(r)
r = r->merge({{name: \"merged\"}})
echo Member->save(r)
r.name = \"property\"
echo Member->save(r)
r[\"name\"] = \"index\"
echo Member->save(r)"
        ),
        &[
            "id:1 name:list note:null",
            "id:1 name:map note:null",
            "id:1 name:for note:null",
            "id:1 name:constant note:null",
            "id:1 name:merged note:null",
            "id:1 name:property note:null",
            "id:1 name:index note:null",
        ],
    );
}

/// A field assignment on a row is a `set` with the name written in code: it
/// keeps the row, and may name a hidden field.
#[test]
fn a_field_assignment_on_a_row_is_a_written_set() {
    let p = Project::new();
    p.put("orm.kscript", LIB);
    p.grant();
    const MEMBER: &str = "orm Member { id: orm.Id, name: string, note: hidden string? }
struct Held { m: Member }
fn renamed(m: Member): Member {
    var out = m
    out.name = \"f\"
    out.name += \"g\"
    return out
}
let row = Member->give({id: 1, name: \"a\", note: null})
var next: Member = row
var h = Held(m: row)
";
    p.parity(
        &format!(
            "{MEMBER}next.name = \"b\"
echo Member->save(next)
echo Member->save(renamed(row))
next.note = \"n\"
echo Member->save(next)
h.m.name = \"held\"
echo Member->save(h.m)
echo Member->save(row)"
        ),
        &[
            "id:1 name:b note:null",
            "id:1 name:fg note:null",
            "id:1 name:b note:hidden",
            "id:1 name:held note:null",
            "id:1 name:a note:null",
        ],
    );
    // A key that data may choose is no name written in code.
    p.refused(
        &format!("{MEMBER}let key: string = \"note\"\nnext[key] = null"),
        "KS_TYPE",
        "key",
    );
}

/// A struct that names no hidden field is the author's list of what is
/// written, as a sign-up or a generated controller has it.
#[test]
fn a_struct_of_visible_fields_still_makes_a_row() {
    let p = Project::new();
    p.put("orm.kscript", LIB);
    p.parity(
        "orm Member { id: orm.Id, name: string, note: hidden string = \"n\" }
struct Input { name: string }
echo Member->create(Input(name: \"a\"))
fn store(input: Input): string => Member->create(input)
echo store(Input(name: \"b\"))",
        &["note:hidden name:a", "note:hidden name:b"],
    );
}

/// Only a value that is nothing but structs of visible fields makes a row: a
/// map beside a struct is data still, and a wider struct's other fields are
/// left behind.
#[test]
fn data_beside_a_struct_makes_no_row() {
    let p = Project::new();
    p.put("orm.kscript", LIB);
    const MEMBER: &str = "orm Member { id: orm.Id, name: string, note: hidden string = \"n\" }
struct Input { name: string }
struct Wide { name: string, note: string }
interface Named { name: string }
fn sent(): map => {name: \"a\", note: \"x\"}
fn none(): Input? => null
fn named(input: Named): string => Member->create(input)
";
    for call in [
        "Member->create(none() ?? sent())",
        "Member->create(false ? Input(name: \"a\") : sent())",
        "Member->create([Input(name: \"a\"), sent()][1])",
    ] {
        p.main(&format!("{MEMBER}echo {call}"));
        let (status, said) = p.invoke(&["run", "main.kscript"]);
        let code = &said["diagnostics"][0]["code"];
        assert_eq!((status, code), (Some(3), &"KS_HIDDEN".into()), "{call}");
    }
    p.parity(
        &format!("{MEMBER}echo named(Wide(name: \"a\", note: \"x\"))"),
        &["note:hidden name:a"],
    );
}

/// A library without the right to read rows is not believed about a hidden
/// field: what it returns has to hold a hidden value already.
#[test]
fn a_result_without_the_right_takes_no_hidden_field_from_data() {
    let body = "orm Member { id: orm.Id, note: hidden string? }
fn raw(v: any): any => v
fn seen(m: Member): string => \"{m.id}\"
";
    let plain = "echo seen(Member->give(raw({id: 1, note: 'x'})))";
    let null = "echo seen(Member->give(raw({id: 1, note: null})))";
    let covered = "echo seen(Member->give({id: 1, note: raw('x')->hide()}))";
    let p = project();
    for refused in [plain, null] {
        p.main(&format!("{body}{refused}"));
        let (status, said) = p.invoke(&["run", "main.kscript"]);
        let code = &said["diagnostics"][0]["code"];
        assert_eq!((status, code), (Some(3), &"KS_HIDDEN".into()), "{refused}");
        let message = said["diagnostics"][0]["message"].as_str().unwrap();
        assert!(message.contains("the hidden field note"), "{message}");
        assert!(message.contains("kscript.json"), "{message}");
    }
    // Nothing catches it: the program's own text is what is wrong.
    for caught in [
        "try { echo seen(Member->give(raw({id: 1, note: 'x'}))) } catch any => echo 'caught'",
        "fn made(): Member => Member->give(raw({id: 1, note: 'x'}))\ntry { echo seen(made()) } catch Type => echo 'caught'",
        "try {\n  let m: Member = Member->give(raw({id: 1, note: 'x'}))\n  echo seen(m)\n} catch Type => echo 'caught'",
    ] {
        p.main(&format!("{body}{caught}"));
        let (status, said) = p.invoke(&["run", "main.kscript"]);
        let code = &said["diagnostics"][0]["code"];
        assert_eq!(
            (status, code),
            (Some(3), &"KS_HIDDEN".into()),
            "{caught}\n{said}"
        );
    }
    p.parity(&format!("{body}{covered}"), &["1"]);
    p.grant();
    for fine in [plain, null] {
        p.parity(&format!("{body}{fine}"), &["1"]);
    }
}
