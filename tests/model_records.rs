//! What a model library is given: a whole record for `Self`, rules between
//! fields before its code runs, and a failure the caller can catch. Accepted
//! programs run alike on the VM and as built programs.
use crate::support::Package;
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const ORM: &str = r#"
export interface Relation { kind: string, by: string, to?: string, key?: string, toKey?: string, model?: Model, through?: Model }
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, relation?: Relation, hidden?: bool }
export type Id with [int] { min: 1 }
export struct HasMany<T> { items: list<T>, loaded: bool = false }
export interface Model { table: string }
export fn block(name: string): Model => {table: name}
export fn field(self: Model, name: string, type: FieldType): Model => self
fn show(values: map): string => values->keys()->map(fn(k) => values[k]->isHidden() ? "{k}:hidden" : "{k}:{values[k]}")->join(" ")
export fn add(self: Model, values: Self, times: int = 1): string => "{show(values)} x{times}"
export fn update(self: Model, id: int, changes: Self.Partial): string => show(changes)
export fn search(self: Model, values?: Self.Partial): string => values == null ? "all" : "[{show(values)}]"
export fn say(self: Model, values: Self): string { echo "library ran"; return show(values) }
export fn stored(self: Model, values: Self): Self => values
"#;

const NOTE: &str = r#"orm Note { id: orm.Id, title: string = "n", age: int? }
fn raw(v: any): any => v
"#;

const TRIP: &str = r#"struct Times { starts: int, ends: int = 4; rule starts < ends }
orm Trip with [Times] { id: orm.Id }
fn raw(v: any): any => v
"#;

pub(crate) struct Project(pub PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "ks-model-records-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&root).unwrap();
        fs::write(root.join("orm.kscript"), ORM).unwrap();
        Self(root)
    }

    pub(crate) fn put(&self, name: &str, source: &str) {
        fs::write(self.0.join(name), source).unwrap();
    }

    pub(crate) fn invoke(&self, args: &[&str]) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        let data = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), data)
    }

    /// Makes the library that stands in `orm.kscript` a package with the
    /// right to read rows, so that a hidden field of what it returns is
    /// believed.
    pub(crate) fn grant(&self) {
        let file = self.0.join("orm.kscript");
        fs::create_dir_all(self.0.join("libs/orm")).unwrap();
        fs::rename(file, self.0.join("libs/orm/index.kscript")).unwrap();
        self.put(
            "libs/orm/kscript.json",
            &json!({"schemaVersion":1,"kind":"library","name":"acme/orm","version":"1.0.0",
                "exports":{".":"index.kscript"}})
            .to_string(),
        );
        self.put(
            "kscript.json",
            &json!({"schemaVersion":1,
                "dependencies":{"acme/orm":{"path":"libs/orm","service":true}}})
            .to_string(),
        );
    }

    pub(crate) fn main(&self, body: &str) -> String {
        let spec = match self.0.join("libs/orm").exists() {
            true => "acme/orm",
            false => "./orm.kscript",
        };
        let source = format!("import '{spec}' as orm\n{body}\n");
        self.put("main.kscript", &source);
        source
    }

    /// The VM and a built program print the same lines.
    pub(crate) fn parity(&self, body: &str, expected: &[&str]) {
        self.main(body);
        let text = expected.join("\n");
        let (status, data) = self.invoke(&["run", "main.kscript"]);
        assert_eq!(status, Some(0), "{body}\n{data}");
        assert_eq!(data["result"]["output"], text, "{body}");
        let output = self.built();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, format!("{text}\n").as_bytes(), "{body}");
    }

    pub(crate) fn built(&self) -> std::process::Output {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let exe = format!("app{next}{}", std::env::consts::EXE_SUFFIX);
        let (status, data) = self.invoke(&["build", "main.kscript", "--out", &exe]);
        assert_eq!(status, Some(0), "{data}");
        Command::new(self.0.join(&exe)).output().unwrap()
    }

    /// `check` passes, then the call stops with `code` at `offending`, both on
    /// the VM and as a built program.
    pub(crate) fn stops(&self, body: &str, code: &str, offending: &str) {
        let source = self.main(body);
        let (status, data) = self.invoke(&["check", "main.kscript"]);
        assert_eq!(status, Some(0), "{body}\n{data}");
        let (status, mut data) = self.invoke(&["run", "main.kscript"]);
        assert_eq!(status, Some(3), "{body}\n{data}");
        Self::found(&source, &data["diagnostics"][0].take(), code, offending);
        let output = self.built();
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(stderr.split_whitespace().next(), Some(code), "{stderr}");
        assert!(output.stdout.is_empty(), "{:?}", output.stdout);
    }

    /// `check` refuses `body` with `code` exactly at the last `offending`.
    pub(crate) fn refused(&self, body: &str, code: &str, offending: &str) -> Value {
        let source = self.main(body);
        let (status, mut data) = self.invoke(&["check", "main.kscript"]);
        assert_eq!(
            status,
            Some(1),
            "the model records case that expects {code}"
        );
        let found = data["diagnostics"][0].take();
        Self::found(&source, &found, code, offending);
        found
    }

    fn found(source: &str, diagnostic: &Value, code: &str, offending: &str) {
        assert_eq!(diagnostic["code"], code, "{source}\n{diagnostic}");
        let start = source.rfind(offending).unwrap();
        assert_eq!(diagnostic["start"], start, "{source}\n{diagnostic}");
        let end = start + offending.len();
        assert_eq!(diagnostic["end"], end, "{source}\n{diagnostic}");
    }
}

#[test]
fn self_takes_a_literal_a_value_or_named_fields() {
    Project::new().parity(
        &format!(
            "{NOTE}enum Kind {{ cat, dog }}
struct Other {{ id: Note.Id, title: string, age: int?, extra: string }}
orm Pet {{ id: orm.Id, kind: Kind = Kind.cat, code: hidden string = \"d\", tags: list<string> }}
orm Settings {{ data: map }}
orm Other2 {{ values: int }}
echo Note->add(id: 7, title: \"x\", age: null)
echo Note->add({{id: 7, title: \"x\", age: null}})
echo Note->add({{id: 7, age: 3}}, 4)
echo Note->add(times: 4, values: {{age: 3, id: 7}})
let note: Note = {{id: 8, title: \"y\", age: 2}}
echo Note->add(note)
echo Note->add(values: note, times: 2)
let other: Other = {{id: 3, title: \"o\", age: 1, extra: \"e\"}}
echo Note->add(other)
let data: map = {{id: 3, title: \"m\", age: 1, extra: \"e\"}}
echo Note->add(data)
echo Note->add(raw(data))
echo Note->add(data.length == 4 ? {{id: 4, age: 1}} : note)
echo Pet->add({{id: 1, tags: [\"a\"]}})
echo Settings->add({{data: {{theme: \"dark\"}}}})
echo Settings->add(data: {{theme: \"dark\"}})
echo Other2->add({{values: 2}})"
        ),
        &[
            "id:7 title:x age:null x1",
            "id:7 title:x age:null x1",
            "id:7 age:3 title:n x4",
            "age:3 id:7 title:n x4",
            "id:8 title:y age:2 x1",
            "id:8 title:y age:2 x2",
            "id:3 title:o age:1 x1",
            "id:3 title:m age:1 x1",
            "id:3 title:m age:1 x1",
            "id:4 age:1 title:n x1",
            "id:1 tags:[a] kind:cat code:hidden x1",
            "data:{theme: dark} x1",
            "data:{theme: dark} x1",
            "values:2 x1",
        ],
    );
}

#[test]
fn a_record_literal_is_as_strict_as_named_fields() {
    let p = Project::new();
    let note =
        |call: &str, code: &str, at: &str| p.refused(&format!("{NOTE}echo {call}"), code, at);
    let found = note(
        "Note->add({id: 7, titel: \"x\", age: null})",
        "KS_FIELD",
        "titel",
    );
    assert_eq!(found["fix"], "title");
    // Every field is written, a nullable one too, unless it has a default.
    note("Note->add({id: 7})", "KS_FIELD", "{id: 7}");
    note("Note->add({})", "KS_FIELD", "{}");
    note("Note->add({id: 7, id: 8, age: 1})", "KS_DUPLICATE", "id");
    note("Note->add({id: 0, age: null})", "KS_REFINEMENT", "0");
    note("Note->add({id: \"x\", age: null})", "KS_TYPE", "\"x\"");
    let branch = "Note->add(1 == 1 ? {id: 1} : {id: 1, age: 2})";
    note(branch, "KS_FIELD", "{id: 1}");
    // One record or its fields, never both, and only one record.
    let both = [
        "Note->add({id: 3, age: 1}, title: \"x\")",
        "Note->add(title: \"x\", {id: 3, age: 1})",
        "Note->add(title: \"x\", values: {id: 3, age: 1})",
    ];
    for call in both {
        note(call, "KS_ARGUMENT", "title: \"x\"");
    }
    let twice = "Note->add({id: 3, age: 1}, values: raw({id: 4, age: 1}))";
    note(twice, "KS_ARGUMENT", "values: raw({id: 4, age: 1})");
    // A misspelt parameter is no field, so it is not a second record.
    for call in [
        "Note->add(raw({id: 4}), tmes: 3)",
        "Note->add(values: raw({id: 4}), tmes: 3)",
        "Note->add(id: 4, age: 1, times: 2, tmes: 3)",
        "Note->add(tmes: 3, {id: 4, age: 1})",
        "Note->add(tmes: 3, values: {id: 4, age: 1})",
        "Note->update(1, {title: \"x\"}, tmes: 3)",
    ] {
        note(call, "KS_LABEL", "tmes: 3");
    }
    // The argument is always the whole record.
    let theme = "orm Settings { data: map }\necho Settings->add({theme: \"dark\"})";
    p.refused(theme, "KS_FIELD", "theme");
    let named = "orm Other { values: int }\necho Other->add(values: 2)";
    p.refused(named, "KS_ARGUMENT", "values: 2");
}

#[test]
fn only_a_record_is_a_record() {
    let p = Project::new();
    for value in ["null", "3", "[3]", "text", "count"] {
        let body = format!("{NOTE}let text = \"t\"\nlet count = 4\necho Note->add({value})");
        p.refused(&body, "KS_TYPE", value);
    }
    let nullable = format!("{NOTE}fn load(): Note? => null\necho Note->add(load())");
    p.refused(&nullable, "KS_NULLABLE", "load()");
    // Data is checked when the call runs, and defaults never fill it.
    for (value, code) in [
        ("{id: 3, age: 1}", "KS_FIELD"),
        ("{id: 3, age: \"x\", title: \"t\"}", "KS_TYPE"),
        ("{id: 0, age: 4, title: \"t\"}", "KS_REFINEMENT"),
    ] {
        let body = format!("{NOTE}let data = raw({value})\necho Note->say(data)");
        p.stops(&body, code, "data");
    }
}

#[test]
fn a_model_takes_no_private_field_from_a_struct() {
    let p = Project::new();
    for (mark, field) in [
        ("private string = \"s\"", "secret"),
        ("private string?", "optional"),
    ] {
        let holder = format!("struct Account {{ {field}: {mark} }}\n");
        p.put("account.kscript", &format!("export {holder}"));
        let model = "orm Note with [Account] { id: orm.Id }";
        let found = p.refused(&format!("{holder}{model}\necho 1"), "KS_PRIVATE", model);
        assert!(
            found["message"].as_str().unwrap().contains(field),
            "{found}"
        );
        // Also of a struct of another file, also through one more struct.
        let model = "orm Note with [account.Account] { id: orm.Id }";
        let import = "import './account.kscript' as account\n";
        p.refused(&format!("{import}{model}\necho 1"), "KS_PRIVATE", model);
        let model = "orm Note with [Wrapped] { id: orm.Id }";
        let wrapped = "struct Wrapped with [account.Account] { other: int = 1 }\n";
        p.refused(
            &format!("{import}{wrapped}{model}\necho 1"),
            "KS_PRIVATE",
            model,
        );
    }
    // A struct that is no model keeps its marks.
    p.parity(
        "struct Account { balance: private set int = 0 }
struct Card with [Account] { id: int = 1 }
echo Card().balance",
        &["0"],
    );
}

/// A library that takes only whole records keeps none by this rule, so its
/// models may still compose a private field.
fn whole_records() -> Project {
    let p = Project::new();
    let lines = ORM.lines().filter(|line| !line.contains("Self.Partial"));
    p.put("orm.kscript", &lines.collect::<Vec<_>>().join("\n"));
    p
}

#[test]
fn private_fields_stay_with_their_file() {
    let p = whole_records();
    let holder = "struct Account { balance: private set int = 0, secret?: private string }\n";
    p.put("account.kscript", &format!("export {holder}"));
    p.parity(
        &format!(
            "{holder}orm Note with [Account] {{ id: orm.Id }}
fn raw(v: any): any => v
let note: Note = {{id: 1, secret: \"s\"}}
echo Note->add({{id: 1, balance: 3, secret: \"x\"}})
echo Note->add(note)
echo Note->add(raw({{id: 1, balance: 3, secret: \"x\"}})) catch Type => \"{{err.code}} {{err.errors->map(fn(e) => e.path)}}\""
        ),
        &[
            "id:1 balance:3 secret:hidden x1",
            "id:1 secret:hidden balance:0 x1",
            "KS_PRIVATE [balance, secret]",
        ],
    );
    let elsewhere =
        "import './account.kscript' as account\norm Note with [account.Account] { id: orm.Id }\n";
    let literal = format!("{elsewhere}echo Note->add({{id: 1, balance: 3, secret: \"x\"}})");
    p.refused(&literal, "KS_PRIVATE", "balance");
    let data = format!(
        "{elsewhere}fn raw(v: any): any => v\nlet data = raw({{id: 1, balance: 3}})\necho Note->say(data)"
    );
    p.stops(&data, "KS_PRIVATE", "data");
}

/// A struct of a stranger's own could be filled from data, so its value says
/// nothing about who may set the model's private field.
#[test]
fn another_structs_value_never_sets_a_private_field() {
    let p = whole_records();
    let holder = "struct Account { balance: private set int = 0, secret?: private string }\n";
    p.put(
        "account.kscript",
        &format!("export {holder}export fn made(): Account => Account(balance: 7)\n"),
    );
    let elsewhere = "import './account.kscript' as account\norm Note with [account.Account] { id: orm.Id }\nfn raw(v: any): any => v\n";
    let own =
        format!("{holder}orm Note with [Account] {{ id: orm.Id }}\nfn raw(v: any): any => v\n");
    let lookalikes = [
        "struct Some { id: int = 1, balance?: int }\nlet some: Some = raw({balance: 3})",
        "struct Some { id: int = 1, secret?: string }\nlet some: Some = raw({secret: \"x\"})",
        "struct Some { id: int, balance: int }\nlet some = Some(id: 1, balance: 3)",
        "struct Some<T> { id: int = 1, balance: T }\nlet some: Some<int> = raw({balance: 3})",
    ];
    for declared in [elsewhere, &own] {
        for some in lookalikes {
            let add = format!("{declared}{some}\necho Note->add(some)");
            p.refused(&add, "KS_PRIVATE", "some");
        }
    }
    let composed = format!("{elsewhere}let some = account.made()\necho Note->add(some)");
    p.refused(&composed, "KS_PRIVATE", "some");
}

#[test]
fn some_fields_come_from_a_literal_or_a_checked_struct() {
    let p = Project::new();
    let filter = "struct Filter { title?: string, age?: int }\n";
    p.parity(
        &format!(
            "{NOTE}{filter}let some: Filter = {{title: \"x\"}}
let none: Filter = {{}}
let null_age: Filter = {{age: null}}
let note: Note = {{id: 1, age: 4}}
echo Note->update(3, some)
echo Note->update(3, none).length
echo Note->update(3, null_age)
echo Note->update(3, note)
echo Note->update(3, {{title: \"x\"}})
echo Note->search(some)
echo Note->search(none)
echo Note->search(values: null_age)
echo Note->search({{title: \"x\", age: null}})
echo Note->search({{}})
echo Note->search()"
        ),
        &[
            "title:x",
            "0",
            "age:null",
            "id:1 age:4 title:n",
            "title:x",
            "[title:x]",
            "all",
            "[age:null]",
            "[title:x age:null]",
            "all",
            "all",
        ],
    );
    let refuse = |body: &str, code: &str, at: &str| {
        p.refused(&format!("{NOTE}{filter}{body}"), code, at);
    };
    refuse("echo Note->update(3, {})", "KS_MISSING", "{}");
    refuse("echo Note->update(3, {titel: \"x\"})", "KS_FIELD", "titel");
    refuse("echo Note->search(null)", "KS_TYPE", "null");
    // Data from outside could name any field, so it becomes a struct first.
    for kind in ["map", "any"] {
        let body = format!("let data: {kind} = {{title: \"x\"}}\necho Note->update(3, data)");
        refuse(&body, "KS_TYPE", "data");
    }
    // A branch is a value of its own, so it gets a struct type first.
    let choice = "raw(true) ? {title: \"x\"} : {age: 4}";
    refuse(
        &format!("echo Note->update(3, {choice})"),
        "KS_TYPE",
        choice,
    );
    let typed = format!("{NOTE}{filter}let some: Filter = {choice}\necho Note->update(3, some)");
    p.parity(&typed, &["title:x"]);
    // A covered struct is not opened for its fields.
    let covered = "let some: hidden Filter = {title: \"x\"}\necho Note->update(3, some)";
    refuse(covered, "KS_HIDDEN", "some");
    let missing = "struct Odd { title?: string, name?: int }\nlet odd: Odd = {title: \"x\"}\necho Note->update(3, odd)";
    refuse(missing, "KS_FIELD", "odd");
    let wrong = "struct Odd { title?: int }\nlet odd: Odd = {title: 3}\necho Note->update(3, odd)";
    refuse(wrong, "KS_TYPE", "odd");
    let both = "let some: Filter = {title: \"x\"}\necho Note->update(3, some, age: 1)";
    refuse(both, "KS_ARGUMENT", "age: 1");
    // A query compares the plain value, so a covered one is revealed first.
    let hidden = "orm User { id: orm.Id, code: hidden string }\nstruct Odd { code?: hidden string }\nlet odd: Odd = {code: \"x\"}\necho User->update(3, odd)";
    p.refused(hidden, "KS_HIDDEN", "odd");
    // Each value still meets the model's own field type.
    let aged = "type Age with [int] { min: 18 }\norm User { id: orm.Id, age: Age }\nstruct Some { age?: int }\nlet some: Some = {age: 3}\necho User->update(3, some)";
    p.stops(aged, "KS_REFINEMENT", "some");
}

#[test]
fn rules_between_fields_run_before_the_library() {
    let p = Project::new();
    for (call, at) in [
        ("Trip->say(id: 1, starts: 9)", "Trip->say(id: 1, starts: 9)"),
        ("Trip->say({id: 1, starts: 9})", "{id: 1, starts: 9}"),
        ("Trip->say(data)", "data"),
        (
            "Trip->update(4, starts: 5, ends: 2)",
            "Trip->update(4, starts: 5, ends: 2)",
        ),
    ] {
        let body = format!("{TRIP}let data = raw({{id: 1, starts: 9, ends: 2}})\necho {call}");
        p.stops(&body, "KS_REFINEMENT", at);
    }
    // A change or a query that names one side of a rule says nothing about it.
    p.parity(
        &format!(
            "{TRIP}struct Moved {{ starts?: int, ends?: int }}
let later: Moved = {{starts: 9}}
echo Trip->add(id: 1, starts: 1)
echo Trip->add({{id: 1, starts: 1}})
echo Trip->update(4, ends: 2)
echo Trip->update(4, later)
echo Trip->search(starts: 9)
echo Trip->update(4, starts: 5, ends: null)
echo Trip->update(4, starts: 5, ends: 8)
later = {{starts: 9, ends: 3}}
echo Trip->update(4, later) catch Type => \"{{err.errors}}\""
        )
        .replace("let later", "var later"),
        &[
            "id:1 starts:1 ends:4 x1",
            "id:1 starts:1 ends:4 x1",
            "ends:2",
            "starts:9",
            "[starts:9]",
            "starts:5 ends:null",
            "starts:5 ends:8",
            "[{code: KS_REFINEMENT, path: , expected: Trip, fields: [starts, ends]}]",
        ],
    );
}

#[test]
fn a_rule_match_runs_on_every_record() {
    let model = "enum Pay { card, cash }
struct Paid { pay: Pay, card: string?, till: int?
    rule match (pay) {
        where pay == \"card\" => [card]
        where pay == \"cash\" => [till]
    }
}
orm Sale with [Paid] { id: orm.Id }
fn raw(v: any): any => v
fn seen(errors: list): string => errors->map(fn(e) => \"{e.path}{e.fields}\")->join(\" \")
";
    Project::new().parity(
        &format!(
            "{model}echo Sale->add(id: 1, pay: cash, card: null, till: 3)
echo Sale->add(id: 1, pay: cash, card: \"4\", till: null) catch Type => seen(err.errors)
echo Sale->add({{id: 1, pay: card, card: null, till: 1}}) catch Type => seen(err.errors)
echo Sale->update(1, pay: cash)
echo Sale->update(1, pay: cash, card: null, till: null) catch Type => seen(err.errors)"
        ),
        &[
            "id:1 pay:cash card:null till:3 x1",
            "[till]",
            "[card]",
            "pay:cash",
            "[till]",
        ],
    );
}

#[test]
fn a_catch_takes_every_failing_field_of_a_record() {
    let model = r#"struct Address { zip: int, city: string }
orm Note { id: orm.Id, title: string, age: int, home: Address }
fn raw(v: any): any => v
fn seen(err: map): string => "{err.type} {err.code} {err.path} " + err.errors->map(fn(e) => "{e.path}={e.code}={e.expected}")->join(" ")
"#;
    let all = "Type KS_TYPE age age=KS_TYPE=int home.zip=KS_TYPE=int title=KS_TYPE=string";
    Project::new().parity(
        &format!(
            "{model}let home: Address = {{zip: 1, city: \"c\"}}
echo Note->say(id: 1, title: raw(4), age: raw(\"x\"), home: {{zip: raw(\"z\"), city: \"c\"}}) catch Type => seen(err)
echo Note->say({{id: 1, title: raw(4), age: raw(\"x\"), home: {{zip: raw(\"z\"), city: \"c\"}}}}) catch => seen(err)
echo Note->say(raw({{id: 1, title: 4, age: \"x\", home: {{zip: \"z\", city: \"c\"}}}})) catch Type => seen(err)
echo Note->say(raw({{id: 0, title: \"t\", age: 1}})) catch Type => seen(err)
echo Note->say(raw(3)) catch Type => seen(err)
echo Note->say(id: 1, title: raw(\"t\"), age: raw(2), home: home) catch Type => seen(err)
fn save(title: any): string {{
    let saved = Note->say(id: 1, title: title, age: 2, home: {{zip: 3, city: \"c\"}}) catch Type => return seen(err)
    return \"saved {{saved}}\"
}}
echo save(3)
echo save(\"t\")
echo Note->update(1, title: raw(4), age: raw(\"x\")) catch Type => seen(err)"
        ),
        &[
            all,
            all,
            all,
            "Type KS_FIELD home home=KS_FIELD=Address id=KS_REFINEMENT=Note.Id",
            "Type KS_TYPE  =KS_TYPE=Note",
            "library ran",
            "id:1 title:t age:2 home:{zip: 1, city: c}",
            "Type KS_TYPE title title=KS_TYPE=string",
            "library ran",
            "saved id:1 title:t age:2 home:{zip: 3, city: c}",
            "Type KS_TYPE age age=KS_TYPE=int title=KS_TYPE=string",
        ],
    );
}

#[test]
fn arguments_run_before_a_caught_check_and_the_first_failure_ends_a_chain() {
    Project::new().parity(
        &format!(
            "{NOTE}fn say(text: string, value: any): any {{ echo text; return value }}
echo Note->add(id: 1, title: say(\"title\", 4), age: say(\"age\", 3), times: say(\"times\", 3)) catch Type => err.path
echo Note->add({{id: 1, title: say(\"title\", \"t\"), age: 3}}, times: say(\"times\", 3)) catch Type => err.path
echo Note->add(times: say(\"times\", 3), id: say(\"id\", \"x\"), age: 3) catch Type => err.path
echo Note->add(id: 1, age: raw(\"x\")) + Note->add(id: say(\"never\", 1), age: 3) catch Type => err.path
echo Note->update(1, title: Note->add(id: raw(\"x\"), age: 3)) catch Type => err.path
echo Note->stored(id: 1, age: raw(\"x\")).title catch Type => err.path"
        ),
        &[
            "title",
            "age",
            "times",
            "title",
            "title",
            "times",
            "id:1 title:t age:3 x3",
            "times",
            "id",
            "id",
            "age",
            "id",
            "age",
        ],
    );
}

#[test]
fn only_a_catch_on_the_expression_takes_a_failed_record() {
    let p = Project::new();
    for (body, code, at) in [
        // Without one, and with one for another failure.
        (
            "echo Note->say(id: 1, age: value)",
            "KS_TYPE",
            "Note->say(id: 1, age: value)",
        ),
        (
            "echo Note->say(id: 1, age: value) catch Validation => \"no\"",
            "KS_TYPE",
            "Note->say(id: 1, age: value)",
        ),
    ] {
        let source = format!("{NOTE}let value = raw(\"x\")\n{body}");
        let whole = p.main(&source);
        let (status, data) = p.invoke(&["run", "main.kscript"]);
        assert_eq!(status, Some(3), "{body}\n{data}");
        let found = &data["diagnostics"][0];
        assert_eq!(found["code"], code, "{body}\n{found}");
        let (start, end) = (found["start"].as_u64(), found["end"].as_u64());
        let text = &whole[start.unwrap() as usize..end.unwrap() as usize];
        assert_eq!(text, at, "{body}\n{found}");
    }
    // A handler around the call takes a value that does not fit, as it takes
    // any failure of the run's data.
    for body in [
        "fn save(v: any): string => Note()->say(id: 1, age: v)\necho save(value) catch Type => \"no\"",
        "fn save(v: any): string {\n  try { return Note()->say(id: 1, age: v) } catch err { return \"no\" }\n}\necho save(value)",
        "echo [value]->map(fn(v) => Note->say(id: 1, age: v)) catch Type => \"no\"",
    ] {
        p.main(&format!("{NOTE}let value = raw(\"x\")\n{body}"));
        let (status, data) = p.invoke(&["run", "main.kscript"]);
        assert_eq!(status, Some(0), "{body}\n{data}");
        assert_eq!(data["result"]["output"], "no", "{body}");
    }
    // What the compiler can tell is never left for the catch.
    for (call, code, at) in [
        ("Note->add(id: 0, age: 1)", "KS_REFINEMENT", "0"),
        ("Note->add({id: 1, agee: 1})", "KS_FIELD", "agee"),
        ("Note->add({id: 1})", "KS_FIELD", "{id: 1}"),
        ("Note->add(id: 1)", "KS_FIELD", "Note->add(id: 1)"),
        ("Note->add(id: 1, age: \"x\")", "KS_TYPE", "\"x\""),
    ] {
        p.refused(&format!("{NOTE}echo {call} catch Type => \"no\""), code, at);
    }
}

#[test]
fn a_union_field_keeps_its_struct_in_a_caught_record() {
    let model = "struct Cat { kind: \"cat\", lives: int }
struct Dog { kind: \"dog\", name: string }
type Pet = Cat | Dog
orm Owner { id: orm.Id, pet: Pet }
fn raw(v: any): any => v
fn seen(err: map): string => err.errors->map(fn(e) => \"{e.path} {e.code}\")->join(\",\")
let cat: Cat = {kind: \"cat\", lives: 9}
";
    Project::new().parity(
        &format!(
            "{model}echo Owner->add(id: 1, pet: cat) catch Type => seen(err)
echo Owner->add(id: 1, pet: {{kind: \"dog\", name: \"r\"}}) catch Type => seen(err)
echo Owner->add(id: 1, pet: raw({{kind: \"dog\", name: 3}})) catch Type => seen(err)"
        ),
        &[
            "id:1 pet:{kind: cat, lives: 9} x1",
            "id:1 pet:{kind: dog, name: r} x1",
            "pet.name KS_TYPE",
        ],
    );
}

#[test]
fn a_library_in_another_package_gets_checked_records() {
    let p = Project::new();
    Package::new("acme/orm", "0.1.0")
        .file("src/index.kscript", ORM)
        .write_to(&p.0.join("vendor/orm"));
    let manifest = json!({"schemaVersion": 1, "main": "main.kscript",
        "dependencies": {"acme/orm": {"path": "vendor/orm"}}});
    p.put("kscript.json", &manifest.to_string());
    p.put(
        "models.kscript",
        &format!(
            "import 'acme/orm' as orm\nexport {}",
            &TRIP.replacen("orm Trip", "export orm Trip", 1)
        ),
    );
    let source = "import './models.kscript' as models
import 'acme/orm' as orm
fn raw(v: any): any => v
let trip: models.Trip = {id: 3, starts: 2}
echo models.Trip()->add({id: 1, starts: 1})
echo models.Trip()->add(trip)
echo models.Trip()->update(1, {ends: 2})
echo models.Trip()->say(id: 1, starts: raw(9)) catch Type => \"{err.code} {err.fields}\"
echo models.Trip()->say(id: raw(0), starts: raw(\"x\")) catch Type => \"{err.errors->map(fn(e) => e.path)}\"\n";
    p.put("main.kscript", source);
    let (status, data) = p.invoke(&["lock", "main.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    let expected = "id:1 starts:1 ends:4 x1\nid:3 starts:2 ends:4 x1\nends:2\nKS_REFINEMENT [starts, ends]\n[id, starts]";
    let (status, data) = p.invoke(&["run", "main.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    assert_eq!(data["result"]["output"], expected);
    let output = p.built();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{expected}\n").as_bytes());
}

/// Relations need the `host` feature.
#[cfg(feature = "host")]
mod relations {
    use super::*;

    const AUTHOR: &str = "orm Author { id: orm.Id, name: string, books: orm.HasMany<Book> }
orm Book { id: orm.Id, author: Author.Id }
fn raw(v: any): any => v
";

    // A row loaded with its relations is saved without them.
    #[test]
    fn a_relation_is_not_part_of_the_record() {
        let p = Project::new();
        p.parity(
            &format!(
                "{AUTHOR}let books: list<Book> = [{{id: 5, author: 1}}]
let author: Author = {{id: 1, name: \"z\", books: {{items: books, loaded: true}}}}
echo Author->add({{id: 1, name: \"a\"}})
echo Author->add(author)
echo Author->add(raw(author))
echo Author->add(raw({{id: 2, name: \"r\"}}))
echo Author->update(1, author)
echo Author->add(Author->stored(author))
echo Author->add(raw({{id: \"q\", name: \"r\", books: 3}})) catch Type => \"{{err.errors}}\""
            ),
            &[
                "id:1 name:a x1",
                "id:1 name:z x1",
                "id:1 name:z x1",
                "id:2 name:r x1",
                "id:1 name:z",
                "id:1 name:z x1",
                "[{code: KS_TYPE, path: id, expected: Author.Id}]",
            ],
        );
        for call in [
            "Author->add({id: 1, name: \"a\", books: {items: []}})",
            "Author->add(1 == 1 ? {id: 1, name: \"a\", books: {items: []}} : raw(1))",
            "Author->update(1, {books: {items: []}})",
        ] {
            p.refused(&format!("{AUTHOR}echo {call}"), "KS_ARGUMENT", "books");
        }
    }

    // The library says what naming a relation means. A check that dropped it
    // would widen a query without a word.
    #[test]
    fn a_relation_named_in_a_query_reaches_the_library() {
        let p = Project::new();
        p.parity(
            &format!(
                "{AUTHOR}struct Times {{ starts: int, ends: int; rule starts < ends }}
orm Span with [Times] {{ id: orm.Id, books: orm.HasMany<Page> }}
orm Page {{ id: orm.Id, span: Span.Id }}
echo Author->update(1, books: null)
echo Author->update(1, name: \"a\", books: null)
echo Author->update(1, name: \"a\", books: null) catch Type => \"no\"
echo Author->update(1, name: \"a\", books: null) catch => \"no\"
echo Span->update(1, starts: raw(1), books: null)
echo Span->update(1, starts: raw(5), ends: 2, books: null) catch Type => \"{{err.errors}}\""
            ),
            &[
                "books:null",
                "name:a books:null",
                "name:a books:null",
                "name:a books:null",
                "starts:1 books:null",
                "[{code: KS_REFINEMENT, path: , expected: Span, fields: [starts, ends]}]",
            ],
        );
    }
}
