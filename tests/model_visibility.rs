//! Which fields of a model a value from elsewhere reaches: only declared,
//! visible ones. Naming a field in code at the call is the way to the others.
use crate::model_records::Project;

const LIB: &str = r#"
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
struct Kept { secret: private set string = "s" }
orm Member with [Kept] { id: orm.Id, name: string, token: hidden string = "t" }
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
echo chosen(Sort.id)"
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
        ],
    );
}

#[test]
fn a_record_of_another_shape_reaches_no_hidden_or_private_field() {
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
    refused(
        "struct Secret { secret: string }\nlet sent = Secret(secret: \"x\")\necho Member->update(1, sent)",
        "KS_PRIVATE",
        "sent",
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
    refused("echo Member->sortBy(.token)", "KS_HIDDEN", "token");
    refused("echo Member->sortBy(\"token\")", "KS_HIDDEN", "\"token\"");
    refused("echo Member->pick([token])", "KS_HIDDEN", "token");
    // A private field is no member of the model's `Field`.
    refused("echo Member->sortBy(.secret)", "KS_ENUM", "secret");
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
    refused(
        "fn f(by: Member.Field): string => Member->sortBy(by)",
        "KS_HIDDEN",
        "by",
    );
}
