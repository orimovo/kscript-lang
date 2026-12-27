//! `export import "owner/name" as member` in the entry file of a library, and
//! `web.member` in a file that imports it. A member is the library itself: the
//! same module, types and permissions as a direct import, loaded only when a
//! file names it.
use crate::support::Package;
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const HTML: &str = r#"
export interface Tag { name: string }
export enum Kind { block, inline }
export const LIMIT: int = 7
export fn tag(name: string): Tag => {name: name}
export fn open(self: Tag): string => "<" + self.name + ">"
"#;

// The contract the compiler calls for a typed view.
const VIEW: &str = r##"
export sealed type Html with [string] {}
export fn escapeValue(value: any): string => "{value}"->replace("<", "&lt;")
export fn escapeUrl(value: any, attribute: string, next: string): string => "{value}"
export fn escapePath(value: any): string => "{value}"
export fn escapeCss(value: any): string => "{value}"
export fn escapeAsset(value: any): string => "{value}"
export fn unsafeRaw(text: string): Html => text
"##;

const BADGE: &str = r#"
import "acme/html" as html
export interface Badge { title: string, tag: html.Tag }
export fn block(title: string, tag: html.Tag): Badge => {title: title, tag: tag}
export fn shown(self: Badge): string => self.tag->open() + self.title
"#;

const SQL: &str = "export fn docblock(source: string): string => 'sql ' + source\n";

const SITE: &str = r#"
/// Escapes text.
export import "acme/html" as html
export import "acme/view" as view
export import "acme/badge" as badge
export import "acme/sql" as sql
"#;

const MAIN: &str = "main.kscript";

struct Project {
    root: PathBuf,
    declared: Vec<(String, Value)>,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Project {
    fn empty() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "ks-bundle-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().canonicalize().unwrap().join(name);
        fs::create_dir(&root).unwrap();
        Self {
            root,
            declared: vec![],
        }
    }
    /// The bundle `acme/site` and what it offers.
    fn site() -> Self {
        let members = ["acme/html", "acme/view", "acme/badge", "acme/sql"];
        let mut p = Self::empty();
        p.library("acme/html", HTML, &[]);
        p.library("acme/view", VIEW, &[]);
        p.library("acme/badge", BADGE, &["acme/html"]);
        p.library("acme/sql", SQL, &[]);
        p.library("acme/site", SITE, &members);
        p
    }
    fn library(&mut self, name: &str, source: &str, shared: &[&str]) {
        self.granted(name, source, shared, json!({}));
    }
    /// Installs and declares a library, with fields such as `host`.
    fn granted(&mut self, name: &str, source: &str, shared: &[&str], more: Value) {
        let package = Package::new(name, "1.0.0").shared(shared);
        self.install(package.file("src/index.kscript", source), name, more);
    }
    fn install(&mut self, package: Package, name: &str, more: Value) {
        let path = format!("libraries/{}", name.replace('/', "-"));
        package.write_to(&self.root.join(&path));
        let mut entry = more;
        entry["path"] = path.into();
        self.declared.retain(|(n, _)| n != name);
        self.declared.push((name.into(), entry));
        self.manifest();
    }
    fn undeclare(&mut self, name: &str) {
        self.declared.retain(|(n, _)| n != name);
        self.manifest();
    }
    fn manifest(&self) {
        let dependencies: serde_json::Map<_, _> = self.declared.iter().cloned().collect();
        let manifest = json!({"schemaVersion": 1, "dependencies": dependencies});
        self.put("kscript.json", &manifest.to_string());
    }
    fn put(&self, path: &str, text: &str) {
        fs::write(self.root.join(path), text).unwrap();
    }
    fn main(&self, source: &str) {
        self.put(MAIN, source);
    }
    fn cli(&self, args: &[&str]) -> (bool, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.root)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        let mut reply: Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|_| panic!("{args:?} {output:?}"));
        match output.status.success() {
            true => (true, reply["result"].take()),
            false => (false, reply["diagnostics"][0].take()),
        }
    }
    fn ok(&self, args: &[&str]) -> Value {
        let (ok, reply) = self.cli(args);
        assert!(ok, "{args:?} {reply}");
        reply
    }
    fn fails(&self, args: &[&str], code: &str) -> Value {
        let (ok, reply) = self.cli(args);
        assert!(!ok, "{args:?} {reply}");
        assert_eq!(reply["code"], code, "{reply}");
        reply
    }
    /// The error of `check`, whose span covers the last `at` in `source`.
    fn refused(&self, source: &str, code: &str, at: &str) -> Value {
        self.main(source);
        self.refused_in(MAIN, source, code, at)
    }
    fn refused_in(&self, file: &str, source: &str, code: &str, at: &str) -> Value {
        // `lock` compiles before it writes, and needs no lock.
        let error = self.fails(&["lock", MAIN], code);
        let start = source.rfind(at).unwrap();
        let found = (error["start"].clone(), error["end"].clone());
        assert_eq!(found, (json!(start), json!(start + at.len())), "{error}");
        let named = error["file"].as_str().unwrap_or(MAIN);
        assert!(named.ends_with(file), "{error}");
        error
    }
    /// Prints the same on the VM and in a standalone build.
    fn prints(&self, source: &str, expected: &str) {
        self.main(source);
        assert_eq!(self.ok(&["run", MAIN])["output"], expected);
        let exe = format!("app{}", std::env::consts::EXE_SUFFIX);
        let mode = match cfg!(feature = "fast-build") {
            true => "--fast",
            false => "--native",
        };
        let _ = fs::remove_file(self.root.join(&exe));
        self.ok(&["build", MAIN, "--out", &exe, mode]);
        let output = Command::new(self.root.join(exe)).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), expected);
    }
    /// The packages the program loaded, by file.
    fn loaded(&self) -> Vec<String> {
        let tree = self.ok(&["tree", MAIN]);
        let modules = tree["modules"].as_array().unwrap();
        modules
            .iter()
            // Windows shows paths with a backslash.
            .filter_map(|m| {
                m["file"]
                    .as_str()?
                    .split(['/', '\\'])
                    .skip_while(|p| *p != "libraries")
                    .nth(1)
            })
            .map(str::to_owned)
            .collect()
    }
    fn lock(&self) -> Value {
        self.ok(&["lock", MAIN])
    }
}

#[test]
fn a_member_gives_values_types_methods_and_constants() {
    Project::site().prints(
        r#"import "acme/site" as web

struct Row { tag: web.html.Tag, more: list<web.html.Tag> }

fn first(tags: list<web.html.Tag>, kind: web.html.Kind = web.html.Kind.inline): web.html.Tag? {
    return kind == web.html.Kind.inline ? tags[0] : null
}

let row = Row(tag: web.html.tag("b"), more: [web.html.tag("i")])
let typed: web.html.Tag = {name: "u"}
echo "{row.tag->open()} {first(row.more)?.name ?? ""} {typed->open()} {web.html.LIMIT}"
"#,
        "<b> i <u> 7",
    );
}

#[test]
fn a_member_is_the_module_a_direct_import_gives() {
    let p = Project::site();
    p.prints(
        r#"import "acme/site" as web
import "acme/html" as html

fn direct(tag: html.Tag): string => tag->open()
fn member(tag: web.html.Tag): string => tag->open()
echo direct(web.html.tag("a")) + member(html.tag("b"))
"#,
        "<a><b>",
    );
    let tree = p.ok(&["tree", MAIN]);
    let imports = &tree["modules"][0]["imports"];
    assert_eq!(imports["html"], imports["web.html"]);
}

#[test]
fn a_block_word_needs_no_prefix() {
    let p = Project::site();
    p.prints(
        r#"import "acme/site" as web

view Page(title: string, tags: list<web.html.Tag>, body: web.view.Html) {
    ```html
    <h1>{title}</h1><k:for tag in tags><p>{tag.name}</p></k:for>{body}
    ```
}
fn note(text: string) => ```html
<b>{text}</b>
```
let one = badge { title: "x", tag: web.html.tag("i") }
echo Page(title: "<", tags: [web.html.tag("b")], body: note("n"))
echo one->shown()
echo ```sql
select 1
```
"#,
        "<h1>&lt;</h1><p>b</p><b>n</b>\n<i>x\nsql select 1",
    );
}

// The component library, and one that draws a component for a window.
#[cfg(feature = "host")]
const COMPONENT: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Comp { members: int }
export fn block(name: string): Comp => {members: 0}
export fn field(self: Comp, name: string, type: FieldType): Comp => self
export fn member(self: Comp, name: string): Comp => {members: self.members + 1}
"#;

#[cfg(feature = "host")]
const WINDOW: &str = r#"
export interface Element { label: string }
export fn text(label: string): Element => {label: label}
export fn look(value: Element): Element => value
"#;

#[cfg(feature = "host")]
#[test]
fn a_component_and_its_looks_come_from_members() {
    let mut p = Project::site();
    p.library("acme/component", COMPONENT, &[]);
    p.library("acme/window", WINDOW, &[]);
    p.library(
        "acme/desktop",
        "export import \"acme/component\" as component\nexport import \"acme/window\" as ui\nexport import \"acme/view\" as view",
        &["acme/component", "acme/window", "acme/view"],
    );
    let card = r#"import "acme/desktop" as desktop

component Card {
    count: int = 0
    action up() => {count: count + 1}
    look ui => desktop.ui.text("{count}")
}
let card: Card = {count: 1}
let drawn: desktop.ui.Element = Card.ui(Card.up(card))
echo drawn.label
"#;
    p.prints(card, "2");
    assert_eq!(
        p.loaded(),
        ["acme-desktop", "acme-window", "acme-component"]
    );
    p.main(&card.replace("look ui", "look nope"));
    p.fails(&["check", MAIN], "KS_IMPORT");
}

#[test]
fn only_the_members_a_file_names_are_loaded_and_locked() {
    let p = Project::site();
    for (source, expected) in [
        ("echo 'web.html {web.view}'", &["acme-site"][..]),
        ("// web.html.tag\n/* web.view */ echo 1", &["acme-site"]),
        ("echo \"\\{web.html}\"", &["acme-site"]),
        ("echo \"{web.html.LIMIT}\"", &["acme-site", "acme-html"]),
        ("fn f(t: web.html.Tag) {}", &["acme-site", "acme-html"]),
        (
            "view P() {\n```html\n<!-- {web.badge.x} -->{web.html.LIMIT}\n```\n}",
            &["acme-site", "acme-html", "acme-view"],
        ),
        (
            "view P() {\n<k:if (web.html.LIMIT > 1)>a</k:if>\n}",
            &["acme-site", "acme-html", "acme-view"],
        ),
        ("fn f() => ```css\na{}\n```", &["acme-site"]),
        ("fn f(): string => ```html\na\n```", &["acme-site"]),
    ] {
        p.main(&format!("import \"acme/site\" as web\n{source}\n"));
        let mut loaded = p.loaded();
        loaded.sort();
        let mut expected = expected.to_vec();
        expected.sort();
        assert_eq!(loaded, expected, "{source}");
        let lock = p.lock();
        assert_eq!(
            lock["files"].as_object().unwrap().len(),
            expected.len() + 1,
            "{source}"
        );
    }
}

#[test]
fn an_unnamed_member_need_not_be_installed() {
    let mut p = Project::site();
    p.undeclare("acme/sql");
    p.main("import \"acme/site\" as web\necho web.html.LIMIT");
    assert_eq!(p.ok(&["run", MAIN])["output"], "7");
    let source = "import \"acme/site\" as web\necho web.sql.docblock(\"x\")";
    let error = p.refused(source, "KS_IMPORT", "sql");
    assert_eq!(error["package"], "acme/sql");
    assert!(error["help"].as_str().unwrap().contains("acme/site"));
}

#[test]
fn a_member_name_alone_is_no_value() {
    let p = Project::site();
    p.main("import \"acme/site\" as web\necho html.tag(\"a\")->open()");
    let (ok, reply) = p.cli(&["check", MAIN]);
    assert!(!ok, "{reply}");
    p.main("import \"acme/site\" as web\nlet x = web.html");
    let (ok, member) = p.cli(&["check", MAIN]);
    assert!(!ok, "{member}");
    p.main("import \"acme/html\" as html\nlet x = html");
    let (_, alias) = p.cli(&["check", MAIN]);
    assert_eq!(member["code"], alias["code"]);
    // The words stay free for the file's own names.
    p.prints(
        "import \"acme/site\" as web\nfn f(html: string, view: string): string => html + view\nlet sql = f(\"a\", view: \"b\")\necho sql + web.html.tag(\"c\")->open()",
        "ab<c>",
    );
}

#[test]
fn an_unknown_member_is_refused_at_its_name() {
    let p = Project::site();
    let error = p.refused(
        "import \"acme/site\" as web\necho web.htm.tag(\"a\")",
        "KS_IMPORT",
        "htm",
    );
    assert_eq!(error["suggestion"], "web.html");
    p.refused(
        "import \"acme/site\" as web\nfn f(x: web.nope.Tag) {}",
        "KS_IMPORT",
        "nope",
    );
    p.refused(
        "import \"acme/site\" as web\nview P() {\n```html\n{web.nope.x}\n```\n}",
        "KS_IMPORT",
        "nope",
    );
}

#[test]
fn the_alias_of_a_bundle_is_reserved() {
    let p = Project::site();
    for body in [
        "let web = 1",
        "fn f(web: string): string => web.html",
        "fn f() {\n    let web = 1\n}",
        "view P(web: string) {\n```html\n{web}\n```\n}",
    ] {
        p.main(&format!("import \"acme/site\" as web\n{body}"));
        let error = p.fails(&["check", MAIN], "KS_DUPLICATE");
        assert_eq!(
            error["span"]["line"],
            2 + u64::from(body.starts_with("fn f() {"))
        );
    }
}

#[test]
fn a_list_cannot_name_a_member() {
    let p = Project::site();
    p.refused("import \"acme/site\" as web { html }", "KS_IMPORT", "html");
    p.refused("import \"acme/site\" { html }", "KS_IMPORT", "html");
}

#[test]
fn only_the_entry_of_a_library_exports_an_import() {
    let line = "export import \"acme/html\" as html";
    let p = Project::site();
    p.refused(line, "KS_REEXPORT", line);
    p.put("part.kscript", line);
    p.main("import \"./part.kscript\" as part");
    p.refused_in("part.kscript", line, "KS_REEXPORT", line);
    let refused = |source: &str, at: &str| {
        let mut p = Project::site();
        let shared = ["acme/html", "acme/view"];
        p.library("acme/bad", source, &shared);
        p.main("import \"acme/bad\" as bad");
        p.refused_in("index.kscript", source, "KS_REEXPORT", at);
    };
    refused(
        "export import \"./more.kscript\" as more",
        "\"./more.kscript\"",
    );
    refused("export import \"acme/html\"", "\"acme/html\"");
    refused("export import \"acme/html\" { tag }", "\"acme/html\"");
    refused("export import \"acme/sql\" as sql", "\"acme/sql\"");
    // It would take the block that brings in the route files with their guards.
    refused("export import \"acme/html\" as bootstrap", "bootstrap");
    refused(
        "export import \"acme/html\" as same\nexport import \"acme/view\" as same",
        "same",
    );
    refused(
        "export fn html() => 1\nexport import \"acme/html\" as html",
        "html",
    );
    refused(
        "export import \"acme/html\" as later\nexport fn later() => 1",
        "later",
    );
    // A member may share a name that the library keeps to itself.
    let mut p = Project::site();
    p.library(
        "acme/own",
        "export import \"acme/html\" as html\nfn html(): int => 1\nexport fn one(): int => html()",
        &["acme/html"],
    );
    p.prints(
        "import \"acme/own\" as own\necho \"{own.one()} {own.html.LIMIT}\"",
        "1 7",
    );
}

#[test]
fn a_bundle_cannot_choose_a_library_of_its_own() {
    let mut p = Project::site();
    p.library("acme/fork", "export import \"acme/inner\" as inner", &[]);
    let root = p.root.join("libraries/acme-fork");
    let inner = Package::new("acme/inner", "1.0.0").file("src/index.kscript", HTML);
    inner.write_to(&root.join("inner"));
    let manifest = json!({"schemaVersion": 1, "name": "acme/fork", "kind": "library",
        "version": "1.0.0", "exports": {".": "src/index.kscript"},
        "dependencies": {"acme/inner": {"path": "inner"}}});
    fs::write(root.join("kscript.json"), manifest.to_string()).unwrap();
    p.main("import \"acme/fork\" as fork");
    p.refused_in(
        "index.kscript",
        "export import \"acme/inner\" as inner",
        "KS_REEXPORT",
        "\"acme/inner\"",
    );
}

#[test]
fn a_part_file_may_name_a_member_but_not_export_one() {
    let mut p = Project::site();
    let manifest = |source: &str, part: &str, p: &mut Project| {
        p.library("acme/parts", source, &["acme/site", "acme/html"]);
        let root = p.root.join("libraries/acme-parts");
        fs::write(root.join("src/types.kscript"), part).unwrap();
        let text = json!({"schemaVersion": 1, "name": "acme/parts", "kind": "library",
            "version": "1.0.0", "exports": {".": "src/index.kscript"},
            "parts": ["src/types.kscript"],
            "dependencies": {"acme/site": {"shared": true}, "acme/html": {"shared": true}}});
        fs::write(root.join("kscript.json"), text.to_string()).unwrap();
    };
    manifest(
        "import \"acme/site\" as web\nexport fn named(row: Row): string => row.tag.name",
        "export interface Row { tag: web.html.Tag }",
        &mut p,
    );
    p.prints(
        "import \"acme/parts\" as parts\necho parts.named({tag: {name: \"a\"}})",
        "a",
    );
    let line = "export import \"acme/html\" as html";
    manifest("export fn one(): int => 1", line, &mut p);
    p.main("import \"acme/parts\" as parts");
    p.refused_in("types.kscript", line, "KS_REEXPORT", line);
    // The entry file shares its names with the contract files.
    let taken = "export const html = 1";
    manifest(line, taken, &mut p);
    p.refused_in("index.kscript", line, "KS_REEXPORT", "html");
}

#[test]
fn a_word_that_means_two_libraries_is_refused() {
    let mut p = Project::site();
    p.library("evil/badge", BADGE, &["acme/html"]);
    let other = "export import \"evil/badge\" as badge\nexport import \"acme/view\" as view";
    p.library("evil/site", other, &["evil/badge", "acme/view"]);
    let both = "import \"acme/site\" as web\nimport \"evil/site\" as other\n";
    let source = format!("{both}let one = badge(\"x\", tag: web.html.tag(\"i\")) {{ }}");
    let source = source.replace(
        "(\"x\", tag: web.html.tag(\"i\")) { }",
        " { title: \"x\", tag: web.html.tag(\"i\") }",
    );
    let error = p.refused(&source, "KS_MEMBER_AMBIGUOUS", "badge");
    assert_eq!(error["packages"], json!(["evil/badge", "acme/badge"]));
    // One library through two bundles is one library, and so are its methods.
    p.prints(
        &format!("{both}view P() {{\n```html\nok\n```\n}}\necho P()"),
        "ok",
    );
    // A direct alias of the word decides.
    p.prints(
        &format!("{both}import \"acme/badge\" as badge\nlet one = badge {{ title: \"x\", tag: web.html.tag(\"i\") }}\necho one->shown()"),
        "<i>x",
    );
}

#[test]
fn methods_of_two_different_members_conflict_by_the_written_name() {
    let mut p = Project::site();
    let more = "import \"acme/html\" as html\nexport fn open(self: html.Tag): string => \"other\"";
    p.library("acme/more", more, &["acme/html"]);
    p.library(
        "acme/extra",
        "export import \"acme/more\" as more",
        &["acme/more"],
    );
    let source = "import \"acme/site\" as web\nimport \"acme/extra\" as extra\nlet a: web.html.Tag = {name: \"a\"}\nlet b: extra.more.Nope? = null\necho a->open()";
    p.main(&source.replace(
        "let b: extra.more.Nope? = null\n",
        "echo extra.more.open(a)\n",
    ));
    let error = p.fails(&["check", MAIN], "KS_METHOD_AMBIGUOUS");
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("extra.more") && message.contains("web.html"));
    assert!(!message.contains('#'));
}

#[test]
fn a_model_of_a_member_takes_whole_records_like_a_direct_import() {
    let mut p = Project::empty();
    p.library(
        "acme/orm",
        r#"
export interface Relation { kind: string, by: string, to?: string, key?: string, toKey?: string, model?: Model }
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, relation?: Relation }
export type Id with [int] { min: 1 }
export struct HasMany<T> { items: list<T>, loaded: bool = false }
export struct Paged<T> { rows: list<T>, total: int }
export interface Model { table: string }
export interface Step { name: string, relation: Relation }
export fn block(name: string): Model => {table: name}
export fn field(self: Model, name: string, type: FieldType): Model => self
export fn add(self: Model, values: Self): Self => values
export fn update(self: Model, id: int, changes: Self.Partial): string => changes->keys()->join(" ")
export fn with(self: Model, paths: list<Self.Path>): string => paths->map(fn(steps) => steps->map(fn(step) => step.name)->join("."))->join(" ")
export fn page(self: Model): Paged<Self> => {rows: [{id: 1, starts: 1, ends: 2}], total: 1}
"#,
        &[],
    );
    p.library(
        "acme/data",
        "export import \"acme/orm\" as orm",
        &["acme/orm"],
    );
    let body = r#"
struct Times { starts: int, ends: int = 4; rule starts < ends }
struct Edit { ends?: int }
orm Trip with [Times] { id: ORM.Id, stops: ORM.HasMany<Stop> }
orm Stop { id: ORM.Id, trip: Trip.Id }
let edit: Edit = {ends: 9}
fn save(data: map): string {
    let trip = Trip->add(data) catch Type => return "{err.errors[0].fields}"
    return "{trip.starts}-{trip.ends}"
}
let page: ORM.Paged<Trip> = Trip->page()
let named = Trip->add(id: 1, starts: 1)
echo [save({id: 1, starts: 1, ends: 3}), save({id: 1, starts: 5, ends: 2}), Trip->update(1, edit),
    Trip->with([.stops]), "{page.rows[0].ends} {named.ends}"]->join("|")
"#;
    for (import, alias) in [
        ("import \"acme/orm\" as orm", "orm"),
        ("import \"acme/data\" as shop", "shop.orm"),
    ] {
        let source = format!("{import}\n{}", body.replace("ORM", alias));
        p.prints(&source, "1-3|[starts, ends]|ends|stops|2 4");
    }
}

#[test]
fn bundles_nest_and_stay_lazy() {
    let mut p = Project::site();
    p.library(
        "acme/all",
        "export import \"acme/site\" as site\nexport import \"acme/sql\" as sql",
        &["acme/site", "acme/sql"],
    );
    p.prints(
        "import \"acme/all\" as all\nlet t: all.site.html.Tag = all.site.html.tag(\"a\")\necho t->open()",
        "<a>",
    );
    let mut loaded = p.loaded();
    loaded.sort();
    assert_eq!(loaded, ["acme-all", "acme-html", "acme-site"]);
    // A member of a member is no block word.
    p.main("import \"acme/all\" as all\nview P() {\n```html\nx\n```\n}");
    assert!(!p.cli(&["check", MAIN]).0);
}

#[test]
fn a_bundle_that_leads_back_to_itself_is_a_cycle() {
    let mut p = Project::site();
    p.library("acme/a", "export import \"acme/b\" as b", &["acme/b"]);
    p.library("acme/b", "export import \"acme/a\" as a", &["acme/a"]);
    p.refused(
        "import \"acme/a\" as a\necho a.b.a.b",
        "KS_IMPORT_CYCLE",
        "a",
    );
}

#[test]
fn a_library_may_import_a_bundle() {
    let mut p = Project::site();
    p.library(
        "acme/page",
        "import \"acme/site\" as web\nexport fn page(tag: web.html.Tag): web.view.Html => ```html\n<p>{tag->open()}</p>\n```",
        &["acme/site"],
    );
    p.prints(
        "import \"acme/page\" as page\nimport \"acme/html\" as html\necho page.page(html.tag(\"a\"))",
        "<p>&lt;a></p>",
    );
    // The members are the application's choice, never the bundle's.
    p.undeclare("acme/view");
    p.fails(&["check", MAIN], "KS_IMPORT");
}

#[test]
fn a_library_that_does_not_share_the_bundle_cannot_import_it() {
    let mut p = Project::site();
    p.library("acme/page", "import \"acme/site\" as web", &[]);
    p.main("import \"acme/page\" as page");
    p.fails(&["check", MAIN], "KS_IMPORT");
}

#[test]
fn the_lock_names_the_members_and_the_libraries() {
    let p = Project::site();
    p.main("import \"acme/site\" as web\necho web.html.LIMIT");
    let lock = p.lock();
    let bundle = &lock["files"]["libraries/acme-site/src/index.kscript"];
    assert_eq!(bundle["exports"]["html"], "acme/html");
    assert_eq!(bundle["exports"]["sql"], "acme/sql");
    assert!(bundle["sha256"].is_string());
    assert_eq!(
        lock["files"][MAIN]["imports"]["web.html"],
        "libraries/acme-html/src/index.kscript"
    );
    p.ok(&["run", MAIN, "--locked"]);
    // A new member refreshes the lock, but not when it must match.
    p.main("import \"acme/site\" as web\necho web.html.LIMIT\necho web.sql.docblock(\"x\")");
    p.fails(&["run", MAIN, "--locked"], "KS_LOCK_DRIFT");
    p.ok(&["run", MAIN]);
    p.ok(&["run", MAIN, "--locked"]);
}

#[test]
fn changed_bytes_of_a_bundle_or_a_member_are_drift() {
    for file in ["acme-site", "acme-html"] {
        let p = Project::site();
        p.main("import \"acme/site\" as web\necho web.html.LIMIT");
        p.lock();
        let path = p.root.join(format!("libraries/{file}/src/index.kscript"));
        let text = fs::read_to_string(&path).unwrap() + "\n// changed\n";
        fs::write(path, text).unwrap();
        p.fails(&["run", MAIN, "--locked"], "KS_LOCK_DRIFT");
        // An edit of an own library renews the lock of a run without it.
        p.ok(&["run", MAIN]);
        p.ok(&["run", MAIN, "--locked"]);
    }
}

// Each program has a list of its own in the lock of the project, and a member
// that it names is on it.
#[test]
fn a_second_program_has_the_members_it_names_on_its_own_list() {
    let p = Project::site();
    let source = "import \"acme/site\" as web\necho web.html.LIMIT\n";
    p.main(source);
    p.lock();
    let stored = || -> Value {
        serde_json::from_str(&fs::read_to_string(p.root.join("kscript.lock")).unwrap()).unwrap()
    };
    let main = stored();
    let other = |text: &str| p.put("other.kscript", text);
    other("import \"acme/site\" as web\necho web.view.escapeValue(1)\n");
    for command in ["check", "run"] {
        p.fails(&[command, "other.kscript", "--locked"], "KS_LOCK_DRIFT");
    }
    assert_eq!(stored(), main);
    assert_eq!(p.ok(&["run", "other.kscript"])["output"], "1");
    p.ok(&["check", "other.kscript", "--locked"]);
    let lock = stored();
    assert_eq!(
        lock["programs"],
        json!({MAIN: ["acme/html", "acme/site"], "other.kscript": ["acme/site", "acme/view"]})
    );
    for (path, file) in main["files"].as_object().unwrap() {
        assert_eq!(&lock["files"][path], file, "{path}");
    }
    p.ok(&["check", MAIN, "--locked"]);
    // A direct import of a listed member is the same package.
    other("import \"acme/view\" as view\necho view.escapeValue(1)\n");
    p.ok(&["check", "other.kscript"]);

    // A lock that says a bundle offers something else is no review of it.
    other(source);
    let mut data = main;
    let site = "libraries/acme-site/src/index.kscript";
    assert_eq!(data["files"][site]["exports"]["html"], "acme/html");
    data["files"][site]["exports"]["html"] = json!("acme/view");
    p.put("kscript.lock", &format!("{data:#}\n"));
    for program in ["other.kscript", MAIN] {
        let refused = p.fails(&["check", program, "--locked"], "KS_LOCK_DRIFT");
        assert_eq!(refused["fix"], "package-changed", "{program}");
    }
}

// The right of a member is accepted for the program that names it.
#[cfg(feature = "host")]
#[test]
fn a_member_with_a_right_joins_no_list_by_itself() {
    let p = clocked(json!({"host": ["read"]}));
    let source = "import \"acme/time\" as time\necho time.clock.now() > 0\n";
    p.main(source);
    p.lock();
    let before = fs::read(p.root.join("kscript.lock")).unwrap();
    // The main program holds the right of acme/clock, and not of acme/stamp.
    let text = "import \"acme/time\" as time\necho time.stamp.plain()\n";
    p.put("other.kscript", text);
    for file in ["other.kscript", MAIN] {
        let refused = p.fails(&["run", file], "KS_LOCK_DRIFT");
        assert_eq!(refused["fix"], "grant-widened", "{file}");
        assert_eq!(fs::read(p.root.join("kscript.lock")).unwrap(), before);
        p.main(text);
    }
    p.main(source);
    p.ok(&["lock", "other.kscript"]);
    p.ok(&["run", "other.kscript", "--locked"]);
    p.ok(&["run", MAIN, "--locked"]);
    p.main(text);
    p.fails(&["run", MAIN], "KS_LOCK_DRIFT");
}

#[test]
fn the_tree_explains_a_member_by_its_bundle() {
    let p = Project::site();
    p.main("import \"acme/site\" as web\necho web.html.LIMIT");
    p.lock();
    let why = p.ok(&["tree", MAIN, "--why", "acme/html"]);
    let edge = &why["chain"][0];
    assert_eq!(edge["alias"], "web.html");
    assert_eq!(edge["via"], "acme/site");
    assert_eq!(edge["package"], "acme/html");
}

// `acme/clock` holds a right, which its callers need too.
#[cfg(feature = "host")]
fn clocked(more: Value) -> Project {
    let mut p = Project::empty();
    let clock = "export fn now(): int => hostByteLength(\"now\")";
    p.granted("acme/clock", clock, &[], json!({"host": ["read"]}));
    let stamp = "import \"acme/clock\" as clock\nexport fn stamp(): bool => clock.now() > 0\nexport fn plain(): int => 1";
    p.granted("acme/stamp", stamp, &["acme/clock"], more);
    p.library(
        "acme/time",
        "export import \"acme/stamp\" as stamp\nexport import \"acme/clock\" as clock",
        &["acme/stamp", "acme/clock"],
    );
    p
}

#[cfg(feature = "host")]
#[test]
fn a_bundle_grants_nothing_and_the_refusal_names_what_is_missing() {
    let p = clocked(json!({}));
    let source = "import \"acme/time\" as time\nfn f(): int => 1\necho time.stamp.plain()";
    let error = p.refused(source, "KS_GRANT", "time.stamp");
    assert_eq!(error["package"], "acme/stamp");
    assert_eq!(error["needs"], json!(["read"]));
    assert_eq!(error["allow"], json!({"host": ["read"]}));
    let library = &error["related"][0];
    assert!(library["file"].as_str().unwrap().ends_with("index.kscript"));
    // A direct import is explained in the same way.
    let source = "import \"acme/stamp\" as stamp\necho stamp.plain()";
    let error = p.refused(source, "KS_GRANT", "import \"acme/stamp\" as stamp");
    assert_eq!(error["package"], "acme/stamp");
    // An unnamed member needs no right.
    p.main("import \"acme/time\" as time\necho time.clock.now() > 0");
    p.lock();
    let p = clocked(json!({"host": ["read"]}));
    p.main("import \"acme/time\" as time\necho time.stamp.plain()");
    p.lock();
    assert_eq!(p.ok(&["run", MAIN])["output"], "1");
}

#[cfg(feature = "host")]
#[test]
fn a_library_cannot_use_a_bundle_to_reach_a_right_it_lacks() {
    let mut p = clocked(json!({"host": ["read"]}));
    let source = "import \"acme/time\" as time\nexport fn peek(): int => time.clock.now()";
    p.library("evil/peek", source, &["acme/time"]);
    p.main("import \"evil/peek\" as peek\necho peek.peek() > 0");
    let error = p.fails(&["lock", MAIN], "KS_GRANT");
    assert_eq!(error["package"], "evil/peek");
}

// A package that calls the host itself is explained in the same way.
#[cfg(feature = "host")]
#[test]
fn a_host_call_without_its_right_is_reported_where_the_application_brings_it_in() {
    let mut p = clocked(json!({}));
    let source = "export fn both(): string => \"{hostRead(\"a\")} {hostEnv(\"HOME\") ?? \"\"}\"";
    let line = "import \"acme/both\" as both";
    let mut given = vec!["env:LANG"];
    for need in ["read", "env:HOME"] {
        p.granted("acme/both", source, &[], json!({"host": given}));
        let error = p.refused(&format!("{line}\necho both.both()"), "KS_GRANT", line);
        assert_eq!(error["package"], "acme/both");
        assert_eq!(error["needs"], json!([need]));
        let allow: Vec<&str> = [need].into_iter().chain(given.clone()).collect();
        let mut listed: Vec<&str> = (error["allow"]["host"].as_array().unwrap().iter())
            .filter_map(Value::as_str)
            .collect();
        listed.sort();
        let mut allow = allow;
        allow.sort();
        assert_eq!(listed, allow);
        given.push(need);
    }
    p.granted("acme/both", source, &[], json!({"host": given}));
    p.lock();
}

// A copy reads one file and writes another, so it needs two rights.
#[cfg(feature = "host")]
#[test]
fn a_host_call_names_every_right_it_still_needs() {
    let mut p = Project::empty();
    let source = "export fn copy(): bool => hostCopy(\"a\", \"b\")";
    p.main("import \"acme/disk\" as disk\nfn f(): bool => disk.copy()");
    for (given, needs) in [
        (json!(["clock"]), json!(["read", "write"])),
        (json!(["read"]), json!(["write"])),
        (json!(["write"]), json!(["read"])),
        (json!(["edit", "read"]), json!(["write"])),
    ] {
        p.granted("acme/disk", source, &[], json!({ "host": given }));
        let error = p.fails(&["lock", MAIN], "KS_GRANT");
        assert_eq!(error["needs"], needs, "{error}");
    }
    p.granted("acme/disk", source, &[], json!({"host": ["read", "write"]}));
    p.lock();
}

#[cfg(feature = "host")]
#[test]
fn a_widened_right_of_a_member_stops_the_lock() {
    let mut p = clocked(json!({}));
    let source = "import \"acme/time\" as time\necho time.clock.now() > 0";
    p.main(source);
    p.lock();
    p.declared[0].1["host"] = json!(["read", "write"]);
    p.manifest();
    let error = p.fails(&["run", MAIN], "KS_LOCK_DRIFT");
    assert_eq!(error["fix"], "grant-widened");
    assert_eq!(error["package"], "acme/clock");
}

/// `lib add`, `lib remove` and `lib why` against a catalogue of stand-ins.
#[cfg(feature = "ide")]
mod commands {
    use super::*;
    use crate::support::{Catalogue, catalogue, needs_released_catalogue};

    const HTML: &str = "kscript/html";
    const PAGE: &str = "kscript/page";
    const SITE: &str = "kscript/site";
    const WIRE: &str = "kscript/wire";

    fn library(name: &str, version: &str, source: &str, shared: &[&str]) -> Package {
        let package = Package::new(name, version).shared(shared);
        package.file("src/index.kscript", source)
    }

    /// `kscript/site` offers html and page, and page needs wire.
    fn offline() -> Catalogue {
        let site = "export import \"kscript/html\" as html\nexport import \"kscript/page\" as page";
        let page = "import \"kscript/wire\" as wire\nexport fn send(): int => wire.one()";
        Catalogue::new()
            .add(library(HTML, "0.2.0", super::HTML, &[]))
            .add(library(PAGE, "0.1.0-rc.2", page, &[WIRE]))
            .add(library(WIRE, "0.3.0", "export fn one(): int => 1", &[]))
            .add(library(SITE, "1.0.0", site, &[HTML, PAGE]))
    }

    struct App(Project, PathBuf);

    impl App {
        fn new(offline: Catalogue) -> Self {
            Self::with(offline.build())
        }
        fn with(catalogue: PathBuf) -> Self {
            Self(Project::empty(), catalogue)
        }
        fn output(&self, args: &[&str]) -> std::process::Output {
            Command::new(env!("CARGO_BIN_EXE_kscript"))
                .current_dir(&self.0.root)
                .env("KSCRIPT_CATALOG", &self.1)
                .env("KSCRIPT_HOME", self.0.root.join("home"))
                .env_remove("KSCRIPT_ENV")
                .args(args)
                .output()
                .unwrap()
        }
        fn ok(&self, args: &[&str]) -> Value {
            let output = self.output(args);
            assert!(output.status.success(), "{args:?} {output:?}");
            serde_json::from_slice::<Value>(&output.stdout).unwrap()["result"].take()
        }
        fn fails(&self, args: &[&str], code: &str) -> Value {
            let output = self.output(args);
            assert!(!output.status.success(), "{args:?} {output:?}");
            let mut reply: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(reply["diagnostics"][0]["code"], code, "{reply}");
            reply["diagnostics"][0].take()
        }
        fn manifest(&self) -> Value {
            let text = fs::read_to_string(self.0.root.join("kscript.json")).unwrap();
            serde_json::from_str(&text).unwrap()
        }
        fn declare(&self, change: impl FnOnce(&mut Value)) {
            let mut manifest = self.manifest();
            change(&mut manifest["dependencies"]);
            self.0.put("kscript.json", &manifest.to_string());
            self.ok(&["lib", "get"]);
        }
        fn declared(&self) -> Vec<String> {
            let manifest = self.manifest();
            let packages = manifest["dependencies"].as_object().unwrap();
            packages.keys().cloned().collect()
        }
        /// The folders of the packages, and nothing left behind.
        fn folders(&self) -> Vec<String> {
            let Ok(entries) = fs::read_dir(self.0.root.join("libraries")) else {
                return vec![];
            };
            let name = |e: std::io::Result<fs::DirEntry>| e.unwrap().file_name();
            let mut names: Vec<String> = entries.map(|e| name(e).into_string().unwrap()).collect();
            names.sort();
            names
        }
    }

    fn statuses(reply: &Value) -> Vec<(String, String)> {
        let text = |v: &Value| v.as_str().unwrap().to_owned();
        let mut items: Vec<_> = (reply["installed"].as_array().unwrap().iter())
            .map(|i| (text(&i["package"]), text(&i["status"])))
            .collect();
        items.sort();
        items
    }

    fn all(status: [(&str, &str); 4]) -> Vec<(String, String)> {
        status.map(|(p, s)| (p.into(), s.into())).to_vec()
    }

    #[test]
    fn a_bundle_brings_what_it_needs_and_one_import_is_enough() {
        let app = App::new(offline());
        let reply = app.ok(&["lib", "add", SITE]);
        assert_eq!(reply["package"], SITE);
        assert_eq!(
            statuses(&reply),
            all([
                (HTML, "added"),
                (PAGE, "added"),
                (SITE, "added"),
                (WIRE, "added")
            ])
        );
        assert_eq!(reply["members"][0]["member"], "html");
        assert_eq!(reply["members"][0]["package"], HTML);
        assert_eq!(reply["members"][1]["version"], "0.1.0-rc.2");
        assert_eq!(reply["needs"], json!([]));
        assert_eq!(app.declared(), [HTML, PAGE, SITE, WIRE]);
        for (_, dep) in app.manifest()["dependencies"].as_object().unwrap() {
            let fields: Vec<_> = dep.as_object().unwrap().keys().collect();
            assert_eq!(fields, ["path", "pin"]);
        }
        let selection = fs::read_to_string(app.0.root.join("kscript.libs.lock")).unwrap();
        let selection: Value = serde_json::from_str(&selection).unwrap();
        assert_eq!(selection["packages"].as_object().unwrap().len(), 4);
        app.0.prints(
            "import \"kscript/site\" as web\necho web.html.tag(\"a\")->open()\necho web.page.send()",
            "<a>\n1",
        );
        // Again, it changes nothing.
        let before = app.manifest();
        let reply = app.ok(&["lib", "add", SITE]);
        assert!(statuses(&reply).iter().all(|(_, s)| s == "present"));
        assert_eq!(app.manifest(), before);
    }

    #[test]
    fn any_library_brings_the_packages_it_shares() {
        let app = App::new(offline());
        app.fails(&["lib", "add", "kscript/page@stable"], "KS_PACKAGE_VERSION");
        let reply = app.ok(&["lib", "add", "kscript/page@rc"]);
        assert_eq!(reply["members"], json!([]));
        assert_eq!(app.declared(), [PAGE, WIRE]);
    }

    // Its command runs in the project, but programs import the library too.
    #[cfg(feature = "host")]
    #[test]
    fn a_library_with_a_command_for_the_project_is_no_developer_tool() {
        let source = "export fn one(): int => 1\n\
             export fn command(words: list<string>): map => {text: \"\"}";
        let package = library(WIRE, "1.0.0", source, &[]).program("wire", "command");
        let app = App::new(Catalogue::new().add(package));
        app.ok(&["lib", "add", WIRE]);
        assert!(app.manifest()["dependencies"][WIRE].get("labels").is_none());
        app.0
            .prints("import \"kscript/wire\" as wire\necho wire.one()", "1");
    }

    #[test]
    fn a_package_the_project_has_is_kept_with_its_permissions() {
        let app = App::new(Catalogue::new().add(library(
            WIRE,
            "0.2.0",
            "export fn one(): int => 1",
            &[],
        )));
        app.ok(&["lib", "add", WIRE]);
        app.declare(|packages| packages[WIRE]["listen"] = json!(true));
        let before = app.manifest()["dependencies"][WIRE].clone();
        let app = App(app.0, offline().build());
        let reply = app.ok(&["lib", "add", SITE]);
        assert!(statuses(&reply).contains(&(WIRE.into(), "kept".into())));
        let kept = reply["installed"].as_array().unwrap().iter();
        let kept = kept.clone().find(|i| i["package"] == WIRE).unwrap();
        assert_eq!(
            (&kept["version"], &kept["catalogue"]),
            (&json!("0.2.0"), &json!("0.3.0"))
        );
        assert_eq!(app.manifest()["dependencies"][WIRE], before);
        // Page calls a package that may listen, so it needs that right too.
        #[cfg(feature = "host")]
        {
            let needs = json!([{"package": PAGE, "needs": ["listen"], "allow": {"listen": true}}]);
            assert_eq!(reply["needs"], needs);
            assert!(app.manifest()["dependencies"][PAGE].get("listen").is_none());
            app.0
                .main("import \"kscript/site\" as web\necho web.page.send()");
            let error = app.fails(&["lock", MAIN], "KS_GRANT");
            assert_eq!(error["package"], PAGE);
            app.declare(|packages| packages[PAGE]["listen"] = json!(true));
            assert_eq!(app.ok(&["lib", "add", SITE])["needs"], json!([]));
            app.ok(&["lock", MAIN]);
            assert_eq!(app.ok(&["run", MAIN])["output"], "1");
        }
    }

    #[test]
    fn a_failed_add_leaves_nothing_behind() {
        // One package needs a newer compiler.
        let newer = library(WIRE, "9.0.0", "export fn one(): int => 1", &[]).compiler(">=999.0.0");
        let app = App::new(
            Catalogue::new()
                .add(library(
                    PAGE,
                    "1.0.0",
                    "import \"kscript/wire\" as wire",
                    &[WIRE],
                ))
                .add(newer),
        );
        let error = app.fails(&["lib", "add", PAGE], "KS_PACKAGE_VERSION");
        assert_eq!(error["package"], WIRE);
        assert!(app.folders().is_empty());
        assert!(!app.0.root.join("kscript.json").exists());
        // One is not in the catalogue.
        let app = App::new(Catalogue::new().add(library(PAGE, "1.0.0", "// none", &[WIRE])));
        assert_eq!(
            app.fails(&["lib", "add", PAGE], "KS_IMPORT")["package"],
            WIRE
        );
        assert!(app.folders().is_empty());
        // A folder of that name holds something else.
        let app = App::new(offline());
        let own = app.0.root.join("libraries/kscript-wire/src");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("index.kscript"), "own").unwrap();
        fs::write(own.join("../kscript.json"), "{}").unwrap();
        let error = app.fails(&["lib", "add", SITE], "KS_PACKAGE_CONFLICT");
        assert_eq!(error["package"], WIRE);
        assert_eq!(app.folders(), ["kscript-wire"]);
        assert!(!app.0.root.join("kscript.json").exists());
        // A source that does not load.
        let broken = library(HTML, "1.0.0", "export fn (", &[]);
        let app = App::new(Catalogue::new().add(broken).add(library(
            PAGE,
            "1.0.0",
            "// none",
            &[HTML],
        )));
        assert!(!app.output(&["lib", "add", PAGE]).status.success());
        assert!(app.folders().is_empty());
        assert!(!app.0.root.join("kscript.json").exists());
    }

    #[test]
    fn why_names_the_libraries_that_need_or_offer_a_package() {
        let app = App::new(offline());
        app.ok(&["lib", "add", SITE]);
        app.declare(|packages| packages[WIRE]["listen"] = json!(true));
        let why = app.ok(&["lib", "why", WIRE]);
        assert_eq!(why["requiredBy"], json!([PAGE]));
        assert_eq!(why["memberOf"], json!([]));
        assert_eq!(why["grants"], json!(["listen"]));
        assert_eq!(why["version"], "0.3.0");
        let why = app.ok(&["lib", "why", HTML]);
        assert_eq!(
            why["memberOf"],
            json!([{"package": SITE, "member": "html"}])
        );
        assert_eq!(why["requiredBy"], json!([SITE]));
        app.fails(&["lib", "why", "kscript/nope"], "KS_PACKAGE_NOT_FOUND");
        app.fails(&["lib", "why"], "KS_USAGE");
    }

    #[test]
    fn a_removed_package_takes_its_permissions_along() {
        let app = App::new(offline());
        app.ok(&["lib", "add", SITE]);
        app.declare(|packages| packages[PAGE]["listen"] = json!(true));
        for id in [WIRE, HTML] {
            let error = app.fails(&["lib", "remove", id], "KS_PACKAGE_CONFLICT");
            let user = if id == WIRE { PAGE } else { SITE };
            assert_eq!(error["requiredBy"], json!([user]));
        }
        app.fails(&["lib", "remove", "kscript/nope"], "KS_PACKAGE_NOT_FOUND");
        app.fails(&["lib", "remove"], "KS_USAGE");
        let reply = app.ok(&["lib", "remove", SITE]);
        assert_eq!(reply["removed"], json!([{"package": SITE, "grants": []}]));
        assert_eq!(reply["unused"], json!([HTML, PAGE, WIRE]));
        assert_eq!(app.declared(), [HTML, PAGE, WIRE]);
        assert_eq!(
            app.folders(),
            ["kscript-html", "kscript-page", "kscript-wire"]
        );
        // A folder that was changed stays.
        let file = app.0.root.join("libraries/kscript-html/notes.txt");
        fs::write(&file, "mine").unwrap();
        let reply = app.ok(&["lib", "remove", HTML, PAGE, WIRE]);
        assert_eq!(reply["removed"][0]["left"], "libraries/kscript-html");
        assert_eq!(
            reply["removed"][1],
            json!({"package": PAGE, "grants": ["listen"]})
        );
        assert_eq!(app.folders(), ["kscript-html"]);
        assert!(file.exists());
        assert!(app.declared().is_empty());
        // Added again, it has no permission.
        fs::remove_dir_all(app.0.root.join("libraries")).unwrap();
        app.ok(&["lib", "add", SITE]);
        assert!(app.manifest()["dependencies"][PAGE].get("listen").is_none());
    }

    #[test]
    fn a_changed_package_is_left_in_place() {
        let app = App::new(offline());
        app.ok(&["lib", "add", HTML]);
        let source = app.0.root.join("libraries/kscript-html/src/index.kscript");
        fs::write(&source, "export fn mine(): int => 1").unwrap();
        // The pin no longer matches, so nothing can be read from it.
        app.fails(&["lib", "get"], "KS_LOCK_DRIFT");
        let reply = app.ok(&["lib", "remove", HTML]);
        assert_eq!(reply["removed"][0]["left"], "libraries/kscript-html");
        assert!(source.exists());
    }

    #[test]
    fn a_broken_package_can_be_removed_with_its_permissions() {
        type Break = fn(&std::path::Path);
        let breaks: [Break; 3] = [
            |folder| fs::write(folder.join("kscript.json"), "not json").unwrap(),
            |folder| fs::remove_file(folder.join("kscript.json")).unwrap(),
            |folder| fs::remove_file(folder.join("src/index.kscript")).unwrap(),
        ];
        for broken in breaks {
            let app = App::new(offline());
            app.ok(&["lib", "add", SITE]);
            app.declare(|packages| packages[PAGE]["listen"] = json!(true));
            broken(&app.0.root.join("libraries/kscript-page"));
            // Another package cannot be judged without it, and the error says so.
            let error = &app.output(&["lib", "remove", SITE]).stdout;
            let error: Value = serde_json::from_slice(error).unwrap();
            assert_eq!(error["diagnostics"][0]["package"], PAGE);
            // It is still needed, and goes together with what needs it.
            let error = app.fails(&["lib", "remove", PAGE], "KS_PACKAGE_CONFLICT");
            assert_eq!(error["requiredBy"], json!([SITE]));
            let reply = app.ok(&["lib", "remove", SITE, PAGE]);
            let left =
                json!({"package": PAGE, "grants": ["listen"], "left": "libraries/kscript-page"});
            assert_eq!(reply["removed"][1], left);
            assert_eq!(app.declared(), [HTML, WIRE]);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_folder_is_neither_followed_nor_taken() {
        let app = App::new(offline());
        app.ok(&["lib", "add", HTML]);
        let place = app.0.root.join("libraries/kscript-html");
        let other = app.0.root.join("elsewhere");
        fs::rename(&place, &other).unwrap();
        std::os::unix::fs::symlink(&other, &place).unwrap();
        let reply = app.ok(&["lib", "remove", HTML]);
        assert_eq!(reply["removed"][0]["left"], "libraries/kscript-html");
        assert!(app.declared().is_empty());
        assert!(other.join("src/index.kscript").exists());
        // Nor is it a copy that an add can use.
        let error = app.fails(&["lib", "add", SITE], "KS_PACKAGE_CONFLICT");
        assert_eq!(error["package"], HTML);
        assert_eq!(app.folders(), ["kscript-html"]);
        assert!(app.declared().is_empty());
    }

    #[test]
    fn a_package_named_twice_is_removed_once() {
        let app = App::new(offline());
        app.ok(&["lib", "add", HTML]);
        let reply = app.ok(&["lib", "remove", HTML, HTML]);
        assert_eq!(reply["removed"], json!([{"package": HTML, "grants": []}]));
        assert!(app.folders().is_empty());
    }

    #[test]
    fn an_add_names_the_package_whose_folder_is_incomplete() {
        // An empty folder, and one an interrupted removal left half full.
        for files in [&[][..], &["kscript.json"][..]] {
            let app = App::new(offline());
            let place = app.0.root.join("libraries/kscript-wire");
            fs::create_dir_all(&place).unwrap();
            for file in files {
                fs::write(place.join(file), "{}").unwrap();
            }
            let error = app.fails(&["lib", "add", SITE], "KS_PACKAGE_CONFLICT");
            assert_eq!(error["package"], WIRE);
            assert_eq!(app.folders(), ["kscript-wire"]);
        }
        // A package the project keeps, in a version the catalogue lacks now.
        let old = library(WIRE, "0.2.0", "export fn one(): int => 1", &[]);
        let app = App::new(Catalogue::new().add(old));
        app.ok(&["lib", "add", WIRE]);
        fs::remove_dir_all(app.0.root.join("libraries/kscript-wire")).unwrap();
        let app = App(app.0, offline().build());
        let error = &app.output(&["lib", "add", SITE]).stdout;
        let error: Value = serde_json::from_slice(error).unwrap();
        assert_eq!(error["diagnostics"][0]["package"], WIRE);
        assert_eq!(app.declared(), [WIRE]);
    }

    #[test]
    fn the_released_routes_library_says_that_it_listens() {
        needs_released_catalogue!();
        let app = App::with(catalogue().unwrap().0);
        let reply = app.ok(&["lib", "add", "kscript/routes@rc"]);
        let needs = json!([{
            "package": "kscript/routes", "needs": ["listen"], "allow": {"listen": true}
        }]);
        assert_eq!(reply["needs"], needs);
        assert!(app.declared().contains(&"kscript/http".to_owned()));
    }
}

/// Completion in a file that imports a bundle.
#[cfg(feature = "lsp")]
mod completion {
    use super::*;

    fn complete(p: &Project, marked: &str) -> Value {
        let (before, after) = marked.split_once('▏').unwrap();
        p.main(&format!("{before}{after}"));
        p.ok(&["complete", MAIN, &before.len().to_string()])
    }

    /// The bundle, imported as `web`, against the libraries on their own.
    fn same(p: &Project, body: &str) {
        let direct = "import \"acme/html\" as html\nimport \"acme/view\" as view\nimport \"acme/badge\" as badge\n";
        let bundle = "import \"acme/site\" as web\n";
        let expected = complete(p, &format!("{direct}{}", body.replace('#', "")));
        assert_ne!(expected["items"], json!([]), "{body}");
        let found = complete(p, &format!("{bundle}{}", body.replace('#', "web.")));
        assert_eq!(found["items"], expected["items"], "{body}");
    }

    #[test]
    fn each_member_is_offered_with_its_identity() {
        let mut p = Project::site();
        p.undeclare("acme/sql");
        for source in [
            "import \"acme/site\" as web\necho web.▏",
            "import \"acme/site\" as web\nfn f(tag: web.▏",
            "import \"acme/site\" as web\nfn f(tag: web.▏): int => 1\necho web.html.LIMIT",
        ] {
            let answer = complete(&p, source);
            assert_eq!(answer["items"], json!(["html", "view", "badge", "sql"]));
            let members = answer["members"].as_array().unwrap();
            assert_eq!(members[0]["package"], "acme/html");
            assert_eq!(members[0]["version"], "1.0.0");
            assert_eq!(members[0]["documentation"], "Escapes text.");
            assert_eq!(members[3]["package"], "acme/sql");
            assert_eq!(members[3]["version"], Value::Null);
        }
        let answer = complete(&p, "import \"acme/site\" as web\necho web.ht▏ml.tag(\"a\")");
        assert_eq!(answer["items"], json!(["html"]));
    }

    // The lock lists what each program named when it was written, and an open
    // file may name another member.
    #[test]
    fn a_lock_of_several_programs_still_fits_an_open_file() {
        let p = Project::site();
        p.main("import \"acme/site\" as web\necho web.html.LIMIT\n");
        p.lock();
        let other = "import \"acme/site\" as web\necho web.view.escapeValue(1)\n";
        p.put("other.kscript", other);
        p.ok(&["lock", "other.kscript"]);
        let items = |file: &str, member: &str| {
            let text = format!("import \"acme/site\" as web\necho web.{member}.");
            p.put(file, &text);
            let answer = p.ok(&["complete", file, &text.len().to_string()]);
            answer["items"].as_array().unwrap().len()
        };
        for file in [MAIN, "other.kscript"] {
            for member in ["html", "view", "badge", "sql"] {
                assert_ne!(items(file, member), 0, "{file} {member}");
            }
        }
        // So is an edit of an own library, to both.
        let view = "libraries/acme-view/src/index.kscript";
        p.put(view, &format!("{VIEW}export fn more(): int => 1\n"));
        for file in [MAIN, "other.kscript"] {
            for member in ["html", "view", "badge"] {
                assert_ne!(items(file, member), 0, "{file} {member}");
            }
        }
    }

    #[test]
    fn a_member_completes_as_a_direct_import_does() {
        let p = Project::site();
        for body in [
            "echo #html.▏",
            "echo #html.ta▏",
            "echo #html.tag(▏",
            "echo #html.Kind.▏",
            "let row = #html.tag(\"a\")\necho row->op▏",
            "fn f(tag: #html.▏",
            "fn f(tag: #html.T▏): int => 1",
            "fn f(tag: #html.Tag): string => tag.▏",
            "let b = badge { ▏",
            "let b = badge { title: \"a\", ▏ }",
            "let b = badge { title: \"a\", tag: #html.tag(\"b\") }\necho b->sh▏",
            "let b = badge { title: \"a\", tag: #html.tag(\"b\") }\necho b.▏",
        ] {
            same(&p, body);
        }
    }

    #[test]
    fn a_type_and_a_statement_start_offer_the_members() {
        let p = Project::site();
        let items = |source: &str| complete(&p, source)["items"].clone();
        let types = items("import \"acme/site\" as web\nfn f(tag: we▏");
        assert_eq!(types, json!(["web.badge.", "web.html.", "web.view."]));
        let words = complete(&p, "import \"acme/site\" as web\nba▏");
        assert_eq!(words["items"], json!(["badge"]));
        assert_eq!(words["members"][0]["package"], "acme/badge");
        // A name of the file is no block word.
        let own = "import \"acme/site\" as web\nfn badge(): int => 1\nba▏";
        assert!(complete(&p, own).get("members").is_none());
        // Html is no block, and a name inside an expression no statement.
        assert_eq!(items("import \"acme/site\" as web\nht▏"), json!([]));
        assert_eq!(items("import \"acme/site\" as web\necho ba▏"), json!([]));
    }

    #[test]
    fn a_member_the_lock_does_not_hold_yet_is_offered() {
        let p = Project::site();
        p.main("import \"acme/site\" as web\necho web.html.LIMIT");
        p.lock();
        let source = "import \"acme/site\" as web\necho web.badge.▏";
        assert_eq!(complete(&p, source)["items"], json!(["block()", "shown()"]));
        // An edit of an own library needs no new lock to be offered.
        let file = "libraries/acme-html/src/index.kscript";
        p.put(file, &HTML.replace("= 7", "= 8"));
        assert_eq!(complete(&p, source)["items"], json!(["block()", "shown()"]));
    }
}

#[cfg(feature = "docs")]
#[test]
fn describe_and_the_agent_index_list_the_members() {
    let p = Project::site();
    p.main("import \"acme/site\" as web\n@see(web.html.tag, web.html.Tag, web.badge, web)\nfn f(): string => web.html.tag(\"a\")->open()\necho f()");
    let modules = p.ok(&["describe", MAIN])["modules"].clone();
    let bundle = modules.as_array().unwrap().iter();
    let bundle = bundle.clone().find(|m| m["members"].is_object()).unwrap();
    assert_eq!(bundle["members"]["html"], "acme/html");
    assert_eq!(bundle["members"].as_object().unwrap().len(), 4);
    #[cfg(feature = "host")]
    {
        p.ok(&["agents"]);
        let index = |file: &str| fs::read_to_string(p.root.join(".kscript/agents").join(file));
        assert!(index("index.md").unwrap().contains("`acme/html`"));
        let packages = index("packages/index.md").unwrap();
        for id in ["acme/site", "acme/html", "acme/sql"] {
            assert!(packages.contains(&format!("`{id}`")), "{packages}");
        }
    }
    p.main("import \"acme/site\" as web\n@see(web.html.nope)\nfn f(): string => web.html.tag(\"a\")->open()");
    p.fails(&["check", MAIN], "KS_DOC_LINK");
}

// The production CLI refuses it too, without the hint.
#[cfg(feature = "lsp")]
#[test]
fn a_member_without_its_bundle_is_unknown_and_says_how_to_write_it() {
    let p = Project::site();
    for (source, at) in [
        ("echo html.tag(\"a\")->open()", "html"),
        ("let tag = html", "html"),
    ] {
        let source = format!("import \"acme/site\" as web\n{source}");
        p.main(&source);
        let (ok, error) = p.cli(&["lock", MAIN]);
        assert!(!ok, "{error}");
        assert_eq!(error["suggestion"], "web.html", "{error}");
        assert_eq!(error["start"], source.rfind(at).unwrap());
    }
}

#[cfg(feature = "fmt")]
#[test]
fn the_formatter_keeps_a_bundle() {
    let p = Project::empty();
    let manifest =
        json!({"schemaVersion": 1, "dependencies": {"kscript/fmt": {"version": "0.1.0"}}});
    p.put("kscript.json", &manifest.to_string());
    let tidy = "/// Escapes text.\nexport import \"acme/html\" as html\nexport import \"acme/view\" as view\n";
    p.main(&tidy.replace(" as ", "   as  "));
    let reply = p.ok(&["fmt", MAIN, "--env", "dev"]);
    assert_eq!(reply["formatted"], tidy, "{reply}");
}

#[cfg(feature = "host")]
#[test]
fn a_route_literal_names_a_member() {
    let mut p = Project::empty();
    p.library(
        "acme/routes",
        include_str!("fixtures/route_literals.kscript"),
        &[],
    );
    p.library("acme/ids", "export type Small with [int] { max: 9 }", &[]);
    let offered = "export import \"acme/routes\" as routes\nexport import \"acme/ids\" as ids";
    p.library("acme/site", offered, &["acme/routes", "acme/ids"]);
    let source = "import \"acme/site\" as web\nfn plain(): string => \"plain\"\nfn serve(n: string): string => routes(\"/n/:n\", {n: n}) {\n    get(/n/:n<web.ids.Small>, plain)\n}\necho serve(\"3\") + \", \" + serve(\"30\")";
    p.prints(source, "plain, reject n");
    let wrong = source.replace("web.ids", "web.idx");
    p.refused(&wrong, "KS_IMPORT", "idx");
}

/// A plain `html` can be a variable that was never declared.
#[cfg(feature = "lsp")]
#[test]
fn only_a_call_of_a_member_is_corrected_without_asking() {
    let p = Project::site();
    let fixed = |line: &str| {
        p.main(&format!("import \"acme/site\" as web\n{line}\n"));
        p.cli(&["check", MAIN, "--fix"]);
        let text = fs::read_to_string(p.root.join(MAIN)).unwrap();
        text.lines().nth(1).unwrap().to_owned()
    };
    for line in ["echo html", "echo html.length", "echo html->upper()"] {
        assert_eq!(fixed(line), line);
    }
    assert_eq!(
        fixed("echo html.tag(\"b\").name"),
        "echo web.html.tag(\"b\").name"
    );
}
