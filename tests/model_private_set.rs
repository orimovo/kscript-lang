//! `private set` on a model: read anywhere, set only by the model's own file,
//! and brought back by a row of a library that may read rows.
use crate::model_records::Project;

const LIB: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Model { table: string }
export enum Filled { Id }
export type Id with [int] { min: 1 }
export fn block(name: string): Model => {table: name}
export fn field(self: Model, name: string, type: FieldType): Model => self
fn show(values: map): string => values->keys()->map(fn(k) => "{k}:{values[k]}")->join(" ")
export fn save(self: Model, values: Self): string => show(values)
export fn create(self: Model, values: Self.New): string => show(values)
export fn update(self: Model, id: int, changes: Self.Partial): string => show(changes)
export fn where(self: Model, test?: Self.Filter): string => "{test}"
export fn read(self: Model, row: map): Self => row
"#;

const MODELS: &str = r#"import 'acme/orm' as orm
export orm User { id: int, name: string, admin: private set bool = false }
export fn promote(u: User): User {
    var out = u
    out.admin = true
    return out
}
export fn made(): User {
    var u: User = {id: 1, name: 'a'}
    u.admin = true
    return u
}
"#;

const HEAD: &str = "import './models.kscript' as m\nfn raw(v: any): any => v\n";

fn project(granted: bool) -> Project {
    let p = Project::new();
    p.put("orm.kscript", LIB);
    p.grant();
    if !granted {
        p.put(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"acme/orm":{"path":"libs/orm"}}}"#,
        );
    }
    p.put("models.kscript", MODELS);
    p
}

#[test]
fn only_the_models_file_sets_the_field() {
    let p = project(true);
    p.parity(
        &format!(
            "{HEAD}echo m.made().admin
echo m.promote(m.made()).admin
echo m.User->create(id: 2, name: 'a')
echo m.User->create({{id: 2, name: 'a'}})
echo m.User->update(1, name: 'z')
echo m.User->where(.admin == true)"
        ),
        &[
            "true",
            "true",
            "id:2 name:a admin:false",
            "id:2 name:a admin:false",
            "name:z",
            "{field: admin, op: eq, value: true}",
        ],
    );
    for written in [
        "echo m.User->create(id: 2, name: 'a', admin: true)",
        "echo m.User->create({id: 2, name: 'a', admin: true})",
        "echo m.User->update(1, admin: true)",
        "let u: m.User = {id: 1, name: 'a', admin: true}\necho u",
        "var u = m.made()\nu.admin = false\necho u",
        "echo m.made()->set('admin', false)",
        "struct S { admin: bool }\necho m.User->update(1, S(admin: true))",
    ] {
        p.main(&format!("{HEAD}{written}"));
        let (status, said) = p.invoke(&["check", "main.kscript"]);
        let code = &said["diagnostics"][0]["code"];
        assert_eq!(
            (status, code),
            (Some(1), &"KS_PRIVATE".into()),
            "{written}\n{said}"
        );
    }
}

#[test]
fn data_never_sets_the_field_and_a_row_of_a_library_that_reads_keeps_it() {
    let row = "{id: 1, name: 'a', admin: true}";
    let p = project(true);
    p.parity(
        &format!("{HEAD}echo m.User->save(m.User->read({row}))"),
        &["id:1 name:a admin:true"],
    );
    let refused = |p: &Project, body: &str| {
        p.main(&format!("{HEAD}{body}"));
        let (status, said) = p.invoke(&["run", "main.kscript"]);
        let code = &said["diagnostics"][0]["code"];
        assert_eq!(
            (status, code),
            (Some(3), &"KS_PRIVATE".into()),
            "{body}\n{said}"
        );
    };
    refused(&p, &format!("echo m.User->save(raw({row}))"));
    refused(&p, &format!("let u: m.User = raw({row})\necho u"));
    // A write whose field name is data takes the mark off the row.
    refused(
        &p,
        &format!(
            "let k: string = raw('name')\necho m.User->save(m.User->read({row})->set(k, 'q'))"
        ),
    );
    // A library without the right is not believed.
    refused(&project(false), &format!("echo m.User->read({row})"));
}

#[test]
fn a_private_field_and_a_missing_default_are_said() {
    let p = project(true);
    let source = "orm Acc { id: int, token: private string }\necho 1";
    p.main(source);
    let (_, said) = p.invoke(&["check", "main.kscript"]);
    let message = said["diagnostics"][0]["message"].as_str().unwrap();
    assert!(message.contains("`private set`"), "{said}");
    p.put(
        "models.kscript",
        "import 'acme/orm' as orm\nexport orm Key { id: int, owner: private set string }\n",
    );
    p.main("import './models.kscript' as m\necho m.Key->create(id: 1)");
    let (_, said) = p.invoke(&["check", "main.kscript"]);
    let message = said["diagnostics"][0]["message"].as_str().unwrap();
    assert!(message.contains("has no default"), "{said}");
}

#[test]
fn a_filter_by_name_and_a_set_by_arrow_say_what_to_write() {
    let p = project(true);
    let library = p.0.join("libs/orm/index.kscript");
    std::fs::write(
        &library,
        format!(
            "{LIB}export fn find(self: Model, values?: Self.Partial): string => \"{{values}}\"\n"
        ),
    )
    .unwrap();
    // The named form is refused, on the name, and the condition reads it.
    let source = p.main(&format!("{HEAD}echo m.User->find(admin: true)"));
    let (_, said) = p.invoke(&["check", "main.kscript"]);
    let found = &said["diagnostics"][0];
    assert_eq!(found["code"], "KS_PRIVATE", "{said}");
    assert_eq!(
        found["start"],
        source.rfind("admin: true").unwrap(),
        "{said}"
    );
    assert!(
        found["message"]
            .as_str()
            .unwrap()
            .contains(".admin == value")
    );
    p.parity(
        &format!("{HEAD}echo m.User->where(.admin == true)"),
        &["{field: admin, op: eq, value: true}"],
    );
    p.put(
        "models.kscript",
        &MODELS.replace(
            "var out = u\n    out.admin = true\n    return out",
            "return u->set('admin', true)",
        ),
    );
    p.main(&format!("{HEAD}echo m.promote(m.made())"));
    let (status, said) = p.invoke(&["run", "main.kscript"]);
    let found = &said["diagnostics"][0];
    assert_eq!(
        (status, &found["code"]),
        (Some(3), &"KS_PRIVATE".into()),
        "{said}"
    );
    let message = found["message"].as_str().unwrap();
    assert!(message.contains("value.admin = .."), "{said}");
}

/// The shapes that reach a field by its name, from another file. A plain
/// private field stands on no model at all.
#[test]
fn another_file_reaches_a_private_set_field_by_a_condition_only() {
    let p = project(true);
    let library = p.0.join("libs/orm/index.kscript");
    let more = "export fn find(self: Model, values?: Self.Partial, test?: Self.Filter): string => \"{values} {test}\"
export fn count(self: Model, values?: Self.Partial, test?: Self.Filter): string => \"{values} {test}\"
export fn sortBy(self: Model, column: Self.Field): string => column
export fn pick(self: Model, fields: list<Self.Field>): string => \"{fields}\"
";
    std::fs::write(&library, format!("{LIB}{more}")).unwrap();
    for (call, code) in [
        ("find(admin: true)", "KS_PRIVATE"),
        ("count(admin: true)", "KS_PRIVATE"),
        ("update(1, admin: true)", "KS_PRIVATE"),
        ("update(1, {admin: true})", "KS_PRIVATE"),
    ] {
        p.main(&format!("{HEAD}echo m.User->{call}"));
        let (status, said) = p.invoke(&["check", "main.kscript"]);
        let found = &said["diagnostics"][0]["code"];
        assert_eq!((status, found), (Some(1), &code.into()), "{call}\n{said}");
    }
    // Reading is allowed: a condition, and the column to sort or return.
    p.parity(
        &format!(
            "{HEAD}echo m.User->count(.admin == true)
echo m.User->sortBy(.admin)
echo m.User->pick([.admin])"
        ),
        &[
            "null {field: admin, op: eq, value: true}",
            "admin",
            "[admin]",
        ],
    );
    // A model takes no plain private field, so nothing can reach one.
    p.put(
        "parts.kscript",
        "export struct Lock { code: private string }\n",
    );
    p.put(
        "safes.kscript",
        "import 'acme/orm' as orm\nimport './parts.kscript' as parts\nexport orm Safe with [parts.Lock] { id: int }\n",
    );
    p.main("import './safes.kscript' as safes\necho safes.Safe->pick([.code])");
    let (status, said) = p.invoke(&["check", "main.kscript"]);
    let found = &said["diagnostics"][0]["code"];
    assert_eq!((status, found), (Some(1), &"KS_PRIVATE".into()), "{said}");
}

#[test]
fn a_field_type_that_asks_learns_of_private_set() {
    let p = Project::new();
    p.put(
        "orm.kscript",
        &LIB.replace("default: any }", "default: any, setPrivately?: bool }")
            .replace(
                "FieldType): Model => self",
                "FieldType): Model {\n    if type.setPrivately ?? false { throw NoSet \"no {name}\" }\n    return self\n}",
            ),
    );
    p.main("export orm User { id: int, role: private set string = '' }\necho User.table");
    let (status, said) = p.invoke(&["run", "main.kscript"]);
    assert!(
        status != Some(0) && said["diagnostics"][0]["message"] == "no role",
        "{said}"
    );
    // It is no flag that a program writes.
    p.main("export orm User { id: int, role: string(setPrivately) }");
    let (status, said) = p.invoke(&["check", "main.kscript"]);
    let found = &said["diagnostics"][0]["code"];
    assert_eq!((status, found), (Some(1), &"KS_ARGUMENT".into()), "{said}");
}
