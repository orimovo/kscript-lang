//! F15 and F16: a handler or lazy guard parameter typed by a block-declared
//! model binds through the model library's `bind(self, key: string): Self?`.
//! A missing record rejects like invalid text. A declared guard takes typed
//! parameters after its context, filled like a handler's.
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const ORM: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Model { table: string }
export fn block(name: string, table: string): Model => {table: table}
export fn field(self: Model, name: string, type: FieldType): Model => self
export fn bind(self: Model, key: string): Self? {
    if key == "7" => return {id: 7, owner: "ann", password: "s3cret"}
    if key == "8" => return {id: 8, owner: "bob"}
    if key == "66" => return {id: "bad"}
    if key == "99" => throw Unavailable "store down"
    return null
}
"#;

const ROUTES: &str = r#"
export interface State { path: string, url: string, values: map, denied: int }
export fn block(url: string, values: map): State => {path: "", url: url, values: values, denied: 0}
export fn get(self: State, path: string): State => {path: path, url: self.url, values: self.values, denied: self.denied}
export fn matches(self: State): bool => self.path == self.url and self.denied == 0
export fn context(self: State): string => self.path
export fn param(self: State, name: string): string? => name in self.values ? self.values[name] : null
// Guards read path segments only. Here a value counts as a path segment when
// the route pattern names it.
export fn pathParam(self: State, name: string): string? => self.path->contains(":" + name) ? param(self, name) : null
export fn reject(self: State, name: string): string => "reject " + name + " at " + self.path
export fn guardCan(self: State, allowed: bool, failure: int = 403): State {
    if allowed or not matches(self) { return self }
    return {path: self.path, url: self.url, values: self.values, denied: failure}
}
export fn handle(self: State, value: string): string => value
export fn finish(self: State): string => self.denied > 0 ? "denied {self.denied}" : "miss"
export fn fail(self: State, err: map): string => "fail " + err.type
"#;

const MODELS: &str = r#"import './orm.kscript' as model
export model Book(table: "books") {
    id: int,
    owner: string
}
"#;

const APP: &str = r#"import './orm.kscript' as model
import './routes.kscript' as routes
import './models.kscript' as models
model Note(table: "notes") {
    id: int,
    owner: string
}
fn show(ctx: string, note: Note): string => "show " + note.owner
fn maybe(ctx: string, note: Note?): string => "maybe " + (note?.owner ?? "-")
fn book(ctx: string, book: models.Book): string => "book " + book.id->toString()
fn owns(ctx: string, note: Note): bool => note.owner == "ann"
fn edit(ctx: string, note: Note): string => "edit " + note.owner
fn ownsNote(ctx: string, note: Note): bool => note.owner == "ann"
fn byId(ctx: string, id: int): string => "byid " + id->toString()
fn serve(url: string, values: map): string {
    return routes(url, values) {
        get("/notes/:note", show)
        get("/maybe", maybe)
        get("/books/:book", book)
        get("/edit/:note", edit)->can(owns)
    }
}
echo serve("/notes/:note", {note: "7"})
echo serve("/notes/:note", {note: "5"})
echo serve("/notes/:note", {})
echo serve("/notes/:note", {note: "99"})
echo serve("/maybe", {})
echo serve("/maybe", {note: "8"})
echo serve("/maybe", {note: "5"})
echo serve("/books/:book", {book: "8"})
echo serve("/edit/:note", {note: "7"})
echo serve("/edit/:note", {note: "8"})
echo serve("/edit/:note", {note: "5"})
echo serve("/nope", {note: "7"})"#;

// `reject` reads its state, so a guard's rejection must pass the live scope.
const EXPECTED: &str = "show ann\nreject note at /notes/:note\nreject note at /notes/:note\nfail Unavailable\n\
maybe -\nmaybe bob\nreject note at /maybe\nbook 8\nedit ann\ndenied 403\n\
reject note at /edit/:note\nmiss";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-binding-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.put("orm.kscript", ORM);
        p.put("routes.kscript", ROUTES);
        p.put("models.kscript", MODELS);
        p
    }
    fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
    }
    fn run(&self, args: &[&str]) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        let data = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), data)
    }
    fn ok(&self, args: &[&str]) -> Value {
        let (code, mut data) = self.run(args);
        assert_eq!(code, Some(0), "{data}");
        data["result"].take()
    }
    // The first diagnostic must carry this code and cover the last
    // occurrence of `offending` in the entry source.
    fn reject(&self, source: &str, code: &str, offending: &str) {
        self.put("main.test.kscript", source);
        let (status, data) = self.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(3), "{data}");
        let d = &data["diagnostics"][0];
        assert_eq!(d["code"], code, "{data}");
        let start = source.rfind(offending).unwrap();
        assert_eq!(d["start"], start, "{data}");
        assert_eq!(d["end"], start + offending.len(), "{data}");
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn models_bind_for_handlers_and_guards_on_both_backends() {
    let p = Project::new("parity");
    p.put("main.test.kscript", APP);
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(vm["output"], EXPECTED);
    let exe = format!("binding{}", std::env::consts::EXE_SUFFIX);
    let mode = if cfg!(feature = "fast-build") {
        "--fast"
    } else {
        "--native"
    };
    p.ok(&[
        "build",
        "main.test.kscript",
        "--out",
        &exe,
        mode,
        "--locked",
    ]);
    let output = Command::new(p.0.join(&exe))
        .current_dir(&p.0)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{EXPECTED}\n").as_bytes());
}

// A library checks `Self` only as a plain map, so the caller checks it as the
// record. Row "7" carries a `password` the model does not declare.
#[test]
fn a_library_self_result_holds_declared_fields_only() {
    let p = Project::new("self-result");
    p.put(
        "main.test.kscript",
        r#"import './orm.kscript' as model
model Note(table: "notes") {
    id: int,
    owner: string
}
fn js(n: any): string => n->toJson()
let row: Note? = Note->bind("7")
assert(js(row) == '{"id":7,"owner":"ann"}')
let inferred = Note->bind("7")
assert(js(inferred) == '{"id":7,"owner":"ann"}')
let shown = Note->bind("7") ?? {id: 0, owner: "none"}
assert(shown->toJson() == '{"id":7,"owner":"ann"}')
assert(js(Note->bind("5")) == 'null')
"#,
    );
    p.ok(&["run", "main.test.kscript"]);
    let exe = format!("self{}", std::env::consts::EXE_SUFFIX);
    p.ok(&["build", "main.test.kscript", "--out", &exe]);
    let output = Command::new(p.0.join(&exe)).output().unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_bad_library_self_result_is_catchable_at_a_typed_boundary() {
    let p = Project::new("self-catch");
    p.put(
        "main.test.kscript",
        r#"import './orm.kscript' as model
model Note(table: "notes") {
    id: int,
    owner: string
}
let n: Note = Note->bind("66") catch Type => {id: 0, owner: "fallback"}
assert(n.owner == 'fallback')
let m: Note? = Note->bind("66") catch Type => null
assert(m == null)
let absent: Note = Note->bind("5") catch Type => {id: 0, owner: "absent"}
assert(absent.owner == 'absent')
// Every check inside the bound expression belongs to the boundary.
fn pick(first: bool): string {
    let c: Note = first ? Note->bind("66") : Note->bind("7") catch Type => {id: 0, owner: "fallback"}
    let d: Note = first ? Note->bind("7") : Note->bind("66") catch Type => {id: 0, owner: "fallback"}
    return c.owner + " " + d.owner
}
assert(pick(true) == 'fallback ann')
assert(pick(false) == 'ann fallback')
let coalesced: Note = Note->bind("66") ?? {id: 0, owner: "none"} catch Type => {id: 0, owner: "fallback"}
assert(coalesced.owner == 'fallback')
fn owner(n: Note?): string => n?.owner ?? "-"
let passed: string = owner(Note->bind("66")) catch Type => "fallback"
assert(passed == 'fallback')
"#,
    );
    p.ok(&["run", "main.test.kscript"]);
    let exe = format!("caught{}", std::env::consts::EXE_SUFFIX);
    p.ok(&["build", "main.test.kscript", "--out", &exe]);
    let output = Command::new(p.0.join(&exe)).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    // Without such a boundary it stays fatal.
    p.put(
        "main.test.kscript",
        r#"import './orm.kscript' as model
model Note(table: "notes") {
    id: int,
    owner: string
}
let n = Note->bind("66")
"#,
    );
    let (status, data) = p.run(&["run", "main.test.kscript"]);
    assert_eq!(status, Some(3), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_TYPE", "{data}");
}

#[test]
fn a_malformed_bound_record_fails_closed() {
    let p = Project::new("shape");
    let source = APP.split("echo ").next().unwrap().to_owned()
        + "echo serve(\"/notes/:note\", {note: \"66\"})";
    p.put("main.test.kscript", &source);
    let (status, data) = p.run(&["run", "main.test.kscript"]);
    assert_ne!(status, Some(0), "{data}");
    assert_eq!(data["diagnostics"][0]["code"], "KS_TYPE", "{data}");
}

#[test]
fn model_parameters_need_a_bind_hook_and_a_reachable_model() {
    let p = Project::new("invalid");
    let app = |handler: &str| {
        format!(
            "import './orm.kscript' as model\nimport './routes.kscript' as routes\nmodel Note(table: \"notes\") {{ id: int, owner: string }}\n{handler}\necho routes('/a', {{}}) {{ get('/a/:note', show) }}"
        )
    };
    let good = app("fn show(ctx: string, note: Note): string => ctx");
    // A guard reads the path only, so a guard model with no segment is
    // refused rather than filled from the query (`?note=`).
    p.reject(
        "import './orm.kscript' as model\nimport './routes.kscript' as routes\nmodel Note(table: \"notes\") { id: int, owner: string }\nfn owns(ctx: string, note: Note): bool => true\nfn byId(ctx: string, id: int): string => ctx\necho routes('/a', {}) { get('/byid/:id', byId)->can(owns) }",
        "KS_ROUTE_PARAM",
        "owns",
    );
    // A model library without the hook cannot bind.
    p.put("orm.kscript", &ORM.replace("export fn bind(", "fn bind("));
    p.reject(&good, "KS_TYPE", "show");
    // The hook must return the receiver's model.
    p.put(
        "orm.kscript",
        &ORM.replace("key: string): Self?", "key: string): map?"),
    );
    p.reject(&good, "KS_SIGNATURE", "show");
    p.put("orm.kscript", ORM);
    // A model the handler's module cannot reach is not bindable.
    p.put(
        "views.kscript",
        "import './models.kscript' as models\nexport fn show(ctx: string, book: models.Book): string => ctx",
    );
    p.reject(
        "import './orm.kscript' as model\nimport './routes.kscript' as routes\nimport './views.kscript' as views\necho routes('/a', {}) { get('/a/:book', views.show) }",
        "KS_TYPE",
        "views.show",
    );
    // The handler's file names the model. Without the library it cannot bind,
    // and a name of the block's file never stands in for the model.
    p.put(
        "views.kscript",
        "import './models.kscript' as models\nexport fn show(ctx: string, book: models.Book): string => ctx",
    );
    p.reject(
        "import './orm.kscript' as model\nimport './routes.kscript' as routes\nimport './views.kscript' as views\nlet Book = 1\nlet models = 2\necho routes('/a', {}) { get('/a/:book', views.show) }",
        "KS_TYPE",
        "views.show",
    );
    // Guard parameters need a path-only hook, so a query value can never
    // choose what a guard authorises.
    p.put(
        "routes.kscript",
        &ROUTES.replace("export fn pathParam(", "fn pathParam("),
    );
    p.reject(
        &app("fn show(ctx: string, note: Note): string => ctx\nfn owns(ctx: string, note: Note): bool => true")
            .replace("get('/a/:note', show)", "get('/a/:note', show)->can(owns)"),
        "KS_SIGNATURE",
        "owns",
    );
    p.put("routes.kscript", ROUTES);
    // Guards take the same parameter types as handlers.
    p.reject(
        &app("fn show(ctx: string, note: Note): string => ctx\nfn owns(ctx: string, notes: list<string>): bool => true")
            .replace("get('/a/:note', show)", "get('/a/:note', show)->can(owns)"),
        "KS_TYPE",
        "owns",
    );
}

#[test]
fn a_guard_without_extra_parameters_is_unchanged() {
    let p = Project::new("plain");
    p.put(
        "main.test.kscript",
        "import './routes.kscript' as routes\nfn open(ctx: string): bool => ctx == '/a'\nfn show(ctx: string): string => 'ok ' + ctx\necho routes('/a', {}) { get('/a', show)->can(open) }",
    );
    assert_eq!(p.ok(&["run", "main.test.kscript"])["output"], "ok /a");
}

// A guarded route binds its model once. Later guards and the handler reuse
// that record. Each leaf starts unbound, and a name two guards type with
// different models binds separately for each.
#[test]
fn a_guarded_route_binds_its_model_once_on_both_backends() {
    let p = Project::new("once");
    p.put(
        "orm.kscript",
        &ORM.replace(
            "export fn bind(self: Model, key: string): Self? {",
            "export fn bind(self: Model, key: string): Self? {\n    echo \"bind \" + self.table + \" \" + key",
        ),
    );
    let app = r#"import './orm.kscript' as model
import './routes.kscript' as routes
model Note(table: "notes") { id: int, owner: string }
model Memo(table: "memos") { id: int, owner: string }
fn owns(ctx: string, note: Note): bool => note.owner == "ann"
fn open(ctx: string, note: Note?): bool => true
fn memo(ctx: string, note: Memo): bool => true
fn edit(ctx: string, note: Note): string => "edit " + note.owner
fn plain(ctx: string): bool => true
fn serve(url: string, values: map): string {
    return routes(url, values) {
        get("/edit/:note", edit)->can(owns)->can(open)
        get("/free/:note", edit)->can(plain)
        get("/mixed/:note", edit)->can(memo)
    }
}
echo serve("/edit/:note", {note: "7"})
echo serve("/edit/:note", {note: "8"})
echo serve("/free/:note", {note: "7"})
echo serve("/mixed/:note", {note: "7"})"#;
    let expected = "bind notes 7\nedit ann\nbind notes 8\ndenied 403\n\
bind notes 7\nedit ann\nbind memos 7\nbind notes 7\nedit ann";
    p.put("main.test.kscript", app);
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(vm["output"], expected);
    let exe = format!("once{}", std::env::consts::EXE_SUFFIX);
    let mode = if cfg!(feature = "fast-build") {
        "--fast"
    } else {
        "--native"
    };
    p.ok(&[
        "build",
        "main.test.kscript",
        "--out",
        &exe,
        mode,
        "--locked",
    ]);
    let output = Command::new(p.0.join(&exe))
        .current_dir(&p.0)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{expected}\n").as_bytes());
}

// A bound record that breaks a refinement, an enum or a native text type is
// unusable input: it answers through `reject` on both backends and the block
// keeps running. A record of the wrong type stays fatal.
#[test]
fn a_bound_record_that_breaks_its_declaration_rejects() {
    let p = Project::new("declaration");
    p.put(
        "orm.kscript",
        &ORM.replace(
            r#"if key == "66" => return {id: "bad"}"#,
            r#"if key == "66" => return {id: "bad"}
    if key == "0" => return {id: 0, owner: "ann", mail: "ann@x.test", tone: "warm"}
    if key == "1" => return {id: 1, owner: "ann", mail: "nope", tone: "warm"}
    if key == "2" => return {id: 2, owner: "ann", mail: "ann@x.test", tone: "cold"}
    if key == "3" => return {id: 3, owner: "ann", mail: "ann@x.test", tone: "warm"}"#,
        ),
    );
    let source = APP.split("model Note").next().unwrap().to_owned()
        + r#"type Id with [int] { min: 1 }
enum Tone { warm, calm }
model Note(table: "notes") {
    id: Id,
    owner: string,
    mail: email,
    tone: Tone
}
fn show(ctx: string, note: Note): string => "show " + note.owner
fn serve(url: string, values: map): string {
    return routes(url, values) {
        get("/notes/:note", show)
    }
}
echo serve("/notes/:note", {note: "3"})
echo serve("/notes/:note", {note: "0"})
echo serve("/notes/:note", {note: "1"})
echo serve("/notes/:note", {note: "2"})"#;
    p.put("main.test.kscript", &source);
    p.ok(&["lock", "main.test.kscript"]);
    let expected = "show ann\nreject note at /notes/:note\nreject note at /notes/:note\nreject note at /notes/:note";
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(vm["output"], expected);
    let exe = format!("declaration{}", std::env::consts::EXE_SUFFIX);
    let mode = if cfg!(feature = "fast-build") {
        "--fast"
    } else {
        "--native"
    };
    p.ok(&[
        "build",
        "main.test.kscript",
        "--out",
        &exe,
        mode,
        "--locked",
    ]);
    let output = Command::new(p.0.join(&exe))
        .current_dir(&p.0)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{expected}\n").as_bytes());
}

/// A file of routes needs no import that only its handlers use.
const HANDLERS: &str = r#"import './orm.kscript' as model
import './models.kscript' { Book }
export model Note(table: "notes") {
    id: int,
    owner: string
}
export fn show(ctx: string, book: Book): string => "book " + book.owner
export fn owns(ctx: string, book: Book): bool => book.owner == "ann"
export fn note(ctx: string, note: Note): string => "note " + note.owner
"#;

#[test]
fn the_file_of_the_handler_names_the_model() {
    let p = Project::new("handler-file");
    p.put("handlers.kscript", HANDLERS);
    p.put(
        "main.test.kscript",
        r#"import './routes.kscript' as routes
import './handlers.kscript' as handlers
let Book = "not the model"
let Note = "not the model"
let model = "not the library"
fn serve(url: string, values: map): string {
    return routes(url, values) {
        get("/books/:book", handlers.show)->can(handlers.owns)
        get("/notes/:note", handlers.note)
    }
}
echo serve("/books/:book", {book: "7"})
echo serve("/books/:book", {book: "8"})
echo serve("/books/:book", {book: "5"})
echo serve("/notes/:note", {note: "8"})
echo Book"#,
    );
    let expected = "book ann\ndenied 403\nreject book at /books/:book\nnote bob\nnot the model";
    assert_eq!(p.ok(&["run", "main.test.kscript"])["output"], expected);
    let exe = format!("handlers{}", std::env::consts::EXE_SUFFIX);
    p.ok(&["build", "main.test.kscript", "--out", &exe]);
    let output = Command::new(p.0.join(&exe)).output().unwrap();
    assert_eq!(output.stdout, format!("{expected}\n").as_bytes());
}
