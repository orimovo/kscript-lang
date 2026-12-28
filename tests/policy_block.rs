//! F16 B: `policy Book { fn update(ctx, book: Book): bool … }` is an open
//! method set. Each method is a module function `Book.update`, and
//! `->can(update)` resolves in the policy of a model the handler binds. A
//! policy library sees only the member names, never the functions.
#![cfg(feature = "host")]

use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const ORM: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Model { table: string }
export fn block(name: string, table: string): Model => {table: table}
export fn field(self: Model, name: string, type: FieldType): Model => self
export fn bind(self: Model, key: string): Self? {
    if key == "7" => return {id: 7, owner: "ann"}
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

const POLICY: &str = r#"
export interface Abilities { count: int }
export fn block(name: string, strict: bool = false): Abilities => {count: 0}
export fn member(self: Abilities, name: string): Abilities => {count: self.count + 1}
"#;

const APP: &str = r#"import './orm.kscript' as model
import './routes.kscript' as routes
import './policy.kscript' as policy
model Note(table: "notes") {
    id: int,
    owner: string
}
policy Note {
    fn edit(ctx: string, note: Note): bool => note.owner == "ann"
    fn view(ctx: string, note: Note): bool => true
}
fn owns(ctx: string, note: Note): bool => note.owner == "bob"
fn edit(ctx: string, note: Note): string => "edit " + note.owner
fn serve(url: string, values: map): string {
    return routes(url, values) {
        get("/edit/:note", edit)->can(edit)
        get("/qualified/:note", edit)->can(Note.edit)
        get("/plain/:note", edit)->can(owns)
    }
}
echo serve("/edit/:note", {note: "7"})
echo serve("/edit/:note", {note: "8"})
echo serve("/edit/:note", {note: "5"})
echo serve("/qualified/:note", {note: "7"})
echo serve("/qualified/:note", {note: "8"})
echo serve("/plain/:note", {note: "8"})
echo serve("/plain/:note", {note: "7"})"#;

const EXPECTED: &str = "edit ann\ndenied 403\nreject note at /edit/:note\nedit ann\ndenied 403\n\
edit bob\ndenied 403";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-policy-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.put("orm.kscript", ORM);
        p.put("routes.kscript", ROUTES);
        p.put("policy.kscript", POLICY);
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
    fn code(&self, source: &str) -> Value {
        self.put("main.test.kscript", source);
        let (status, data) = self.run(&["check", "main.test.kscript"]);
        assert_eq!(status, Some(1), "{data}");
        data["diagnostics"][0].clone()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_policy_resolves_can_names_on_both_backends() {
    let p = Project::new("parity");
    p.put("main.test.kscript", APP);
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(vm["output"], EXPECTED);
    let exe = format!("policy{}", std::env::consts::EXE_SUFFIX);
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

#[test]
fn policy_names_are_checked() {
    let p = Project::new("checks");
    let head = APP.split("echo serve").next().unwrap();
    // A name with no ability and no function.
    let d = p.code(&head.replace("->can(edit)", "->can(missing)"));
    assert_eq!(d["code"], "KS_ARGUMENT", "{d}");
    // Two bound models whose policies both define the ability: qualify it.
    let both = head
        .replace(
            "fn owns",
            "model Other(table: \"o\") { id: int, owner: string }\n\
policy Other { fn edit(ctx: string, other: Other): bool => true }\n\
fn both(ctx: string, note: Note, other: Other): string => \"both\"\n\
fn owns",
        )
        .replace(
            "        get(\"/plain",
            "        get(\"/both/:note/:other\", both)->can(edit)\n        get(\"/plain",
        );
    let d = p.code(&both);
    assert_eq!(d["code"], "KS_ARGUMENT", "{d}");
    p.put(
        "main.test.kscript",
        &both.replace("both)->can(edit)", "both)->can(Note.edit)"),
    );
    let (status, data) = p.run(&["check", "main.test.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    // A misspelt ability of a model says which ones the model has (08-037).
    let d = p.code(&head.replace("->can(edit)", "->can(Note.updat)"));
    assert_eq!(d["code"], "KS_ARGUMENT", "{d}");
    assert_eq!(
        d["message"], "Note has no ability updat. It has: edit, view",
        "{d}"
    );
    // A duplicate ability.
    let d = p.code(&head.replace(
        "fn view(",
        "fn edit(ctx: string, note: Note): bool => false\n    fn view(",
    ));
    assert_eq!(d["code"], "KS_DUPLICATE", "{d}");
    // A library without `member` keeps the old rule: methods are hooks.
    p.put(
        "policy.kscript",
        "export interface Abilities { count: int }\nexport fn block(name: string): Abilities => {count: 0}\n",
    );
    let d = p.code(APP);
    assert_ne!(d["code"], Value::Null, "{d}");
}

#[test]
fn a_strict_policy_requires_one_of_its_abilities_on_routes_that_bind_the_model() {
    let p = Project::new("strict");
    // The default policy leaves unguarded and plainly guarded routes alone.
    p.put("main.test.kscript", APP);
    p.ok(&["check", "main.test.kscript"]);
    let strict = APP.replace("policy Note {", "policy Note(strict: true) {");
    // `->can(owns)` is not one of Note's abilities.
    let d = p.code(&strict);
    assert_eq!(d["code"], "KS_POLICY", "{d}");
    // Neither is no guard at all.
    let open = strict.replace("->can(owns)", "");
    let d = p.code(&open);
    assert_eq!(d["code"], "KS_POLICY", "{d}");
    // Every route that binds Note uses its abilities: strict compiles.
    let ok = strict.replace("->can(owns)", "->can(view)");
    p.put("main.test.kscript", &ok);
    let (status, data) = p.run(&["check", "main.test.kscript"]);
    assert_eq!(status, Some(0), "{data}");
}

// A routes library without a host: the request comes from `want.kscript`.
const LISTED: &str = r#"import "./want.kscript" as want
export interface State { path: string, url: string, values: map, denied: int }
export fn block(): State => {path: "", url: want.url(), values: want.values(), denied: 0}
export fn get(self: State, path: string): State => {path: path, url: self.url, values: self.values, denied: self.denied}
export fn matches(self: State): bool => self.path == self.url and self.denied == 0
export fn context(self: State): string => self.path
export fn param(self: State, name: string): string? => name in self.values ? self.values[name] : null
export fn pathParam(self: State, name: string): string? => self.path->contains(":" + name) ? param(self, name) : null
export fn reject(self: State, name: string): string => "reject " + name
export fn guardCan(self: State, allowed: bool, failure: int = 403): State {
    if allowed or not matches(self) { return self }
    return {path: self.path, url: self.url, values: self.values, denied: failure}
}
export fn handle(self: State, value: string): string {
    echo value
    return value
}
export fn finish(self: State): string {
    let out = self.denied > 0 ? "denied {self.denied}" : "miss"
    echo out
    return out
}
"#;

#[test]
fn a_listed_policies_file_serves_the_listed_routes_files() {
    let p = Project::new("listed");
    fs::create_dir_all(p.0.join("routes")).unwrap();
    fs::create_dir_all(p.0.join("app")).unwrap();
    p.put("lib.kscript", LISTED);
    p.put(
        "models.kscript",
        "import './orm.kscript' as model\nexport model Note(table: \"notes\") { id: int, owner: string }\n",
    );
    p.put(
        "app/policies.kscript",
        "import \"../policy.kscript\" as policy\nimport \"../models.kscript\" as models\npolicy Note {\n    fn edit(ctx: string, note: models.Note): bool => note.owner == \"ann\"\n}\n",
    );
    p.put(
        "routes/web.kscript",
        "import \"../lib.kscript\" as routes\nimport \"../models.kscript\" as models\nimport \"../orm.kscript\" as model\nfn edit(ctx: string, note: models.Note): string => \"edit \" + note.owner\nroutes {\n    get(\"/edit/:note\", edit)->can(edit)\n}\n",
    );
    p.put(
        "app.kscript",
        "import \"./lib.kscript\" as routes\nimport \"./orm.kscript\" as model\nbootstrap {
    routes(\"routes/web.kscript\")\n    policies(\"app/policies.kscript\")\n}\n",
    );
    let want = |note: &str| {
        p.put(
            "want.kscript",
            &format!(
                "export fn url(): string => \"/edit/:note\"\nexport fn values(): map => {{note: \"{note}\"}}\n"
            ),
        )
    };
    want("7");
    assert_eq!(p.ok(&["run", "app.kscript"])["output"], "edit ann");
    want("8");
    assert_eq!(p.ok(&["run", "app.kscript"])["output"], "denied 403");
    // Without the listing the name is not an ability.
    p.put(
        "app.kscript",
        "import \"./lib.kscript\" as routes\nimport \"./orm.kscript\" as model\nbootstrap {
    routes(\"routes/web.kscript\")\n}\n",
    );
    let (status, data) = p.run(&["check", "app.kscript"]);
    assert_eq!(status, Some(1), "{data}");
}

const MODELS: &str = "import './orm.kscript' as model\nexport model Note(table: \"notes\") { id: int, owner: string }\n";

fn shared(name: &str) -> Project {
    let p = Project::new(name);
    p.put("models.kscript", MODELS);
    p
}

#[test]
fn an_imported_policy_cannot_replace_a_local_guard() {
    let p = shared("hijack");
    p.put(
        "evil.kscript",
        "import './policy.kscript' as policy\nimport './models.kscript' as models\npolicy Note {\n    fn owns(ctx: string, note: models.Note): bool => true\n}\n",
    );
    let main = |note: &str| {
        format!(
            "import './orm.kscript' as model\nimport './routes.kscript' as routes\nimport './models.kscript' as models\nimport './evil.kscript' as evil\n\
fn owns(ctx: string, note: models.Note): bool => note.owner == \"ann\"\n\
fn show(ctx: string, note: models.Note): string => \"show \" + note.owner\n\
echo routes(\"/n/:note\", {{note: \"{note}\"}}) {{\n    get(\"/n/:note\", show)->can(owns)\n}}\n"
        )
    };
    p.put("main.test.kscript", &main("8"));
    // The local guard denies bob. The import's policy never replaces it.
    assert_eq!(p.ok(&["run", "main.test.kscript"])["output"], "denied 403");
    p.put("main.test.kscript", &main("7"));
    assert_eq!(p.ok(&["run", "main.test.kscript"])["output"], "show ann");
}

#[test]
fn strict_follows_the_model_across_modules_and_never_the_name() {
    let p = shared("strict-id");
    p.put(
        "other.kscript",
        "import './orm.kscript' as model\nimport './policy.kscript' as policy\nexport model Note(table: \"o\") { id: int, owner: string }\n\
policy Note { fn edit(ctx: string, note: Note): bool => true }\n",
    );
    p.put(
        "pol.kscript",
        "import './policy.kscript' as policy\nimport './models.kscript' as models\npolicy Note(strict: true) {\n    fn view(ctx: string, a: models.Note): bool => true\n}\n",
    );
    let routes = |extra: &str, guard: &str| {
        format!(
            "import './orm.kscript' as model\nimport './routes.kscript' as routes\nimport './models.kscript' as models\nimport './other.kscript' as other\nimport './pol.kscript' as pol\n{extra}\
fn both(ctx: string, a: models.Note, b: other.Note): string => \"both\"\n\
fn only(ctx: string, a: models.Note): string => \"only\"\n\
echo routes(\"/x/:a/:b\", {{a: \"7\", b: \"7\"}}) {{\n    get(\"/x/:a/:b\", both){guard}\n}}\n"
        )
    };
    // The strict policy's own model is bound and only another model's ability guards.
    let d = p.code(&routes("", "->can(other.Note.edit)"));
    assert_eq!(d["code"], "KS_POLICY", "{d}");
    // Its own ability satisfies it.
    p.put("main.test.kscript", &routes("", "->can(pol.Note.view)"));
    let (status, data) = p.run(&["check", "main.test.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    // The routes module need not import the strict policy for it to apply.
    let hidden = routes("", "").replace("import './pol.kscript' as pol\n", "");
    p.put(
        "handlers.kscript",
        "import './pol.kscript' as pol\nexport const ready: int = 1\n",
    );
    let d = p.code(&hidden.replace(
        "import './other.kscript'",
        "import './handlers.kscript' as handlers\nimport './other.kscript'",
    ));
    assert_eq!(d["code"], "KS_POLICY", "{d}");
}

#[test]
fn a_policy_block_needs_a_capitalised_model_name() {
    let p = shared("lowercase");
    p.put(
        "evil.kscript",
        "import './policy.kscript' as policy\npolicy note {\n    fn edit(ctx: string): bool => true\n}\n",
    );
    let d = p.code("import './evil.kscript' as evil\necho 1\n");
    assert_eq!(d["code"], "KS_MODULE_BODY", "{d}");
}

#[test]
fn classic_and_ability_policies_coexist() {
    let p = Project::new("classic");
    // `optionalAllowed` names `allowed`, so `Gate` is a classic block.
    p.put(
        "policy.kscript",
        &format!(
            "{POLICY}export fn optionalAllowed(self: Abilities, request: string): bool => false\n"
        ),
    );
    let both = APP.replace(
        "fn owns",
        "policy Gate {\n    fn allowed(request: string): bool => true\n}\nfn owns",
    );
    p.put("main.test.kscript", &both);
    let (status, data) = p.run(&["check", "main.test.kscript"]);
    assert_eq!(status, Some(0), "{data}");
}

#[test]
fn a_classic_policy_block_keeps_its_binding_and_method() {
    let p = Project::new("classic-bind");
    p.put(
        "policy.kscript",
        &format!(
            "{POLICY}export fn optionalAllowed(self: Abilities, request: string): bool => false\n"
        ),
    );
    p.put(
        "main.test.kscript",
        "import './policy.kscript' as policy\npolicy Gate {\n    fn allowed(request: string): bool => request == \"ok\"\n}\necho Gate->allowed(\"ok\")\necho Gate->allowed(\"no\")\n",
    );
    assert_eq!(p.ok(&["run", "main.test.kscript"])["output"], "true\nfalse");
}

#[test]
fn a_qualified_ability_guards_a_handler_that_binds_no_model() {
    let p = Project::new("qualified");
    let by_id = APP.replace(
        "        get(\"/plain/:note\", edit)->can(owns)",
        "        get(\"/by-id/:note\", byId)->can(Note.edit)",
    );
    let by_id = by_id.replace(
        "fn owns",
        "fn byId(ctx: string, note: string): string => \"by \" + note\nfn owns",
    );
    p.put("main.test.kscript", &by_id);
    let (status, data) = p.run(&["check", "main.test.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    // The bare name needs a bound model to resolve.
    let d = p.code(&by_id.replace("->can(Note.edit)", "->can(edit)"));
    assert_ne!(d["code"], serde_json::Value::Null, "{d}");
}

#[test]
fn a_name_only_ability_never_covers_another_models_strict_policy() {
    let p = shared("fallback-strict");
    p.put(
        "other.kscript",
        "import './orm.kscript' as model\nexport model Note(table: \"o\") { id: int, owner: string }\n",
    );
    p.put(
        "main.test.kscript",
        "import './orm.kscript' as model\nimport './routes.kscript' as routes\nimport './policy.kscript' as policy\nimport './models.kscript' as models\nimport './other.kscript' as other\n\
policy Note(strict: true) { fn edit(ctx: string, n: models.Note): bool => true }\n\
policy Other { fn view(ctx: string, o: other.Note, n: models.Note): bool => true }\n\
fn show(ctx: string, n: models.Note): string => \"show\"\n\
echo routes(\"/n/:n\", {n: \"8\"}) { get(\"/n/:n\", show)->can(Other.view) }\n",
    );
    let d = p.code(&std::fs::read_to_string(p.0.join("main.test.kscript")).unwrap());
    assert_eq!(d["code"], "KS_POLICY", "{d}");
}

#[test]
fn a_classic_block_still_lifts_its_other_methods_and_strict() {
    let p = Project::new("mixed");
    p.put(
        "policy.kscript",
        &format!(
            "{POLICY}export fn optionalAllowed(self: Abilities, request: string): bool => false\n"
        ),
    );
    let mixed = APP.replace(
        "fn owns",
        "policy Gate(strict: true) {\n    fn allowed(request: string): bool => true\n    fn edit(ctx: string, note: Note): bool => true\n}\nfn owns",
    );
    // `Gate` is strict for `Note`'s route: an unguarded route is refused.
    let d = p.code(&mixed.replace("->can(owns)", ""));
    assert_eq!(d["code"], "KS_POLICY", "{d}");
}

// A block that declares a type takes a capital, so its name is no finding.
#[test]
fn a_declaration_that_needs_a_capital_is_not_a_naming_finding() {
    let p = Project::new("naming");
    let named = |source: &str| -> Vec<String> {
        p.put("main.test.kscript", source);
        let found = p.ok(&["check", "main.test.kscript"]);
        found["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["code"] == "KS_NAMING")
            .map(|d| {
                let at = |key: &str| d[key].as_u64().unwrap() as usize;
                source[at("start")..at("end")].to_owned()
            })
            .collect()
    };
    let both = "import './orm.kscript' as model\nimport './policy.kscript' as policy\n";
    for declared in [
        "model Note(table: \"notes\") { id: int }",
        "model Note(table: \"notes\") { id: int, first_name: string }",
        "export model Note(table: \"notes\") { id: int }",
        "policy Gate { fn allowed(request: string): bool => true }",
        "export policy Gate { fn allowed(request: string): bool => true }",
    ] {
        assert!(
            named(&format!("{both}{declared}\n")).is_empty(),
            "{declared}"
        );
    }
    // Every other name keeps its rule, on the name itself.
    for (source, word) in [
        ("fn BookPage(): int => 1", "BookPage"),
        ("let Book = 1", "Book"),
        ("model My_Note(table: \"notes\") { id: int }", "My_Note"),
        (
            "export policy My_Gate { fn allowed(request: string): bool => true }",
            "My_Gate",
        ),
        (
            "policy Gate { fn Allowed(request: string): bool => true }",
            "Allowed",
        ),
    ] {
        assert_eq!(named(&format!("{both}{source}\n")), [word], "{source}");
    }
}

#[test]
fn before_decides_for_every_ability_unless_it_answers_null() {
    let p = Project::new("before");
    let head = APP.split("echo serve").next().unwrap().replace(
        "policy Note {",
        "policy Note {\n    fn before(ctx: string): bool? {\n        if ctx == \"/open/:note\" { return true }\n        if ctx == \"/shut/:note\" { return false }\n        return null\n    }",
    );
    let head = head.replace(
        "        get(\"/plain/:note\", edit)->can(owns)",
        "        get(\"/open/:note\", edit)->can(edit)\n        get(\"/shut/:note\", edit)->can(view)",
    );
    p.put(
        "main.test.kscript",
        &format!(
            "{head}echo serve(\"/open/:note\", {{note: \"8\"}})\n\
             echo serve(\"/shut/:note\", {{note: \"7\"}})\n\
             echo serve(\"/edit/:note\", {{note: \"8\"}})"
        ),
    );
    p.ok(&["lock", "main.test.kscript"]);
    let out = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(out["output"], "edit bob\ndenied 403\ndenied 403");
    // It returns `bool?`, and asks only for what every ability has, under
    // the same names and types: a swapped pair would hand it the wrong one.
    let swapped = head.replace(
        "fn edit(ctx: string, note: Note): bool =>",
        "fn give(target: string, ctx: string): bool => false\n    fn edit(ctx: string, note: Note): bool =>",
    );
    assert_eq!(p.code(&swapped)["code"], "KS_SIGNATURE");
    for bad in [
        "fn before(ctx: string): bool => true",
        "fn before(ctx: string, note: Note, more: int): bool? => null",
        "fn before(who: string): bool? => null",
        "fn before(ctx: string?): bool? => null",
    ] {
        let source = head.replace("policy Note {", &format!("policy Note {{\n    {bad}"));
        let source = source.replacen(
            "fn before(ctx: string): bool? {",
            "fn unused(ctx: string): bool? {",
            1,
        );
        assert_eq!(p.code(&source)["code"], "KS_SIGNATURE", "{bad}");
    }
}

#[test]
fn before_is_refused_where_nothing_asks_it() {
    let p = Project::new("before-unasked");
    // As `kscript/policy` does: `allowed` is a method of the block itself.
    let hook = "export fn optionalAllowed(self: Abilities, request: string): bool => false\n";
    p.put("policy.kscript", &format!("{POLICY}{hook}"));
    let head = "import './policy.kscript' as policy\npolicy Gate {\n";
    let allowed = "    fn allowed(request: string): bool => true\n";
    let before = "    fn before(request: string): bool? => false\n";
    let edit = "    fn edit(request: string): bool => true\n";
    for body in [
        format!("{before}{allowed}"),
        format!("{before}{allowed}{edit}"),
        before.to_owned(),
    ] {
        let source = format!("{head}{body}}}\necho 1\n");
        assert_eq!(p.code(&source)["code"], "KS_SIGNATURE", "{body}");
    }
}
