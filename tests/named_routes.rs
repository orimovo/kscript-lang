//! F12: a program index of named children, read without running the library.
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const ROUTES: &str = r#"
export enum RouteName { unnamed }
export interface State { prefix: string, path: string, want: string }
export fn block(want: string): State => {prefix: "", path: "", want: want}
export fn group(self: State, prefix: string): State => {prefix: prefix, path: "", want: self.want}
export fn leaveGroup(self: State): State => {prefix: "", path: "", want: self.want}
export fn get(self: State, path: string): State => {prefix: self.prefix, path: self.prefix + path, want: self.want}
export fn modifyName(self: State, name: RouteName): State => self
export fn matches(self: State): bool => self.path == self.want
export fn handle(self: State, value: string): string => value
export fn finish(self: State): string => "miss"
export fn index(): map => {}
export fn url(name: RouteName, values?: map): string {
    var path = ""
    for part in index()[name]->split("\n") { path = path + part }
    for key, value in values ?? {} { path = path->replace(":" + key, "{value}") }
    return path
}
export interface Ctx { base: string }
export fn ctx(): Ctx => {base: ""}
export fn redirect(self: Ctx, name: RouteName, status: int = 303, values?: map): string => "{status} " + url(name, values)
"#;

// Imported by the entry, so it cannot see the entry's routes block by import.
const LINKS: &str = r#"import "./routes.kscript" as routes
export fn book(id: int): string => routes.url(bookPage, id: id)
"#;

const MAIN: &str = r#"import "./routes.kscript" as routes
import "./links.kscript" as links
fn show(): string => "book"
fn serve(path: string): string {
    return routes(path) {
        get("/books/:id", show)->name(bookPage)
        group("/admin") {
            get("/books", show)->name(adminBooks)
        }
    }
}
echo serve("/admin/books")
echo links.book(7)
echo routes.url(adminBooks)
echo routes.url(bookPage, values: {id: 9})
echo routes.ctx()->redirect(bookPage, id: 5)
echo routes.ctx()->redirect(adminBooks, status: 302)
echo routes.index()->keys()->join(",")
"#;

struct Project(PathBuf);

impl Project {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-named-routes-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.put("routes.kscript", ROUTES);
        p.put("links.kscript", LINKS);
        p
    }
    fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
    }
    fn invoke(&self, args: &[&str]) -> (Option<i32>, Value, Vec<u8>) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        let data = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), data, output.stdout)
    }
    fn reject(&self, main: &str, code: &str, (line, offending): (&str, &str), file: &str) {
        self.put("main.kscript", main);
        let (status, data, _) = self.invoke(&["check", "main.kscript"]);
        assert_eq!(status, Some(1), "{data}");
        let d = &data["diagnostics"][0];
        assert_eq!(d["code"], code, "{data}");
        assert!(d["file"].as_str().unwrap().ends_with(file), "{data}");
        let source = fs::read_to_string(self.0.join(file)).unwrap();
        let start = source.find(line).unwrap() + line.find(offending).unwrap();
        assert_eq!(d["start"], start, "{data}");
        assert_eq!(d["end"], start + offending.len(), "{data}");
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const EXPECTED: &str =
    "book\n/books/7\n/admin/books\n/books/9\n303 /books/5\n302 /admin/books\nbookPage,adminBooks";

#[test]
fn named_children_build_urls_across_modules_on_both_backends() {
    let p = Project::new("run");
    p.put("main.kscript", MAIN);
    let (status, data, _) = p.invoke(&["lock", "main.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    let (status, data, _) = p.invoke(&["run", "main.kscript", "--locked"]);
    assert_eq!(status, Some(0), "{data}");
    assert_eq!(data["result"]["output"], EXPECTED);
    let exe = format!("app{}", std::env::consts::EXE_SUFFIX);
    let mode = if cfg!(feature = "fast-build") {
        "--fast"
    } else {
        "--native"
    };
    let (status, data, _) = p.invoke(&["build", "main.kscript", "--out", &exe, mode, "--locked"]);
    assert_eq!(status, Some(0), "{data}");
    let output = Command::new(p.0.join(&exe))
        .current_dir(&p.0)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, format!("{EXPECTED}\n").as_bytes());
}

#[test]
fn route_names_are_checked_at_compile_time() {
    let p = Project::new("reject");
    let named = |line: &str| MAIN.replace("echo routes.url(adminBooks)", line);
    // Unknown word, in the entry and in a module the entry imports.
    let line = "echo routes.url(bookPages, id: 1)";
    p.reject(&named(line), "KS_NAME", (line, "bookPages"), "main.kscript");
    p.put("links.kscript", &LINKS.replace("bookPage", "missing"));
    p.reject(MAIN, "KS_NAME", ("url(missing", "missing"), "links.kscript");
    p.put("links.kscript", LINKS);
    // A path parameter must be supplied, by label or in a literal map.
    for line in [
        "echo routes.url(bookPage)",
        "echo routes.url(bookPage, page: 2)",
        "echo routes.url(bookPage, values: {})",
    ] {
        p.reject(
            &named(line),
            "KS_ROUTE_PARAM",
            (line, "bookPage"),
            "main.kscript",
        );
    }
    // The same rules hold for a `self` method that takes the name second.
    for line in [
        "echo routes.ctx()->redirect(bookPage)",
        "echo routes.ctx()->redirect(bookPage, status: 302, page: 2)",
    ] {
        p.reject(
            &named(line),
            "KS_ROUTE_PARAM",
            (line, "bookPage"),
            "main.kscript",
        );
    }
    let line = "echo routes.ctx()->redirect(bookPages, id: 1)";
    p.reject(&named(line), "KS_NAME", (line, "bookPages"), "main.kscript");
    let line = "echo routes.url(bookPage, values: {}, id: 1)";
    p.reject(&named(line), "KS_ARGUMENT", (line, "id: 1"), "main.kscript");
    let duplicate = MAIN.replace("->name(adminBooks)", "->name(bookPage)");
    p.reject(
        &duplicate,
        "KS_DUPLICATE",
        ("show)->name(bookPage)\n        }", "bookPage"),
        "main.kscript",
    );
    let computed = MAIN.replace("get(\"/books\", show)", "get(path, show)");
    p.reject(
        &computed,
        "KS_ROUTE_NAME",
        ("name(adminBooks", "adminBooks"),
        "main.kscript",
    );
    let group = MAIN.replace("group(\"/admin\")", "group(path)");
    p.reject(
        &group,
        "KS_ROUTE_NAME",
        ("name(adminBooks", "adminBooks"),
        "main.kscript",
    );
}

#[test]
fn route_names_complete_offline_in_the_entry() {
    let p = Project::new("complete");
    let main = MAIN.replace("echo routes.url(adminBooks)", "echo routes.url()");
    p.put("main.kscript", &main);
    let at = main.find("url()").unwrap() + 4;
    let (_, data, raw) = p.invoke(&["complete", "main.kscript", &at.to_string()]);
    let items = data["result"]["items"]
        .as_array()
        .unwrap_or_else(|| panic!("{}", String::from_utf8_lossy(&raw)));
    assert!(items.contains(&"bookPage".into()), "{data}");
    assert!(items.contains(&"adminBooks".into()), "{data}");
    assert!(!items.contains(&"unnamed".into()), "{data}");
    // The method form completes the same words after its receiver.
    let main = MAIN.replace(
        "echo routes.url(adminBooks)",
        "fn go(c: routes.Ctx): string => c->redirect()",
    );
    p.put("main.kscript", &main);
    let at = main.find("redirect()").unwrap() + 9;
    let (_, data, _) = p.invoke(&["complete", "main.kscript", &at.to_string()]);
    let items = data["result"]["items"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(items.contains(&"bookPage".into()), "{data}");
}

#[test]
fn too_many_names_fail_early_with_a_span() {
    let p = Project::new("limit");
    let names: String = (0..300)
        .map(|n| format!("get(\"/p{n}\", show)->name(n{n})\n"))
        .collect();
    let main = format!(
        "import \"./routes.kscript\" as routes\nfn show(): string => \"x\"\nroutes(\"/\") {{\n{names}}}\n"
    );
    let line = "->name(n256)";
    p.reject(&main, "KS_MODULE_LIMIT", (line, "n256"), "main.kscript");
}

#[test]
fn a_wildcard_route_name_takes_its_parameter() {
    let p = Project::new("wildcard");
    let main = MAIN.replace(
        "get(\"/books/:id\", show)->name(bookPage)",
        "get(\"/books/:id*\", show)->name(bookPage)",
    );
    p.put("main.kscript", &main);
    let (status, data, _) = p.invoke(&["check", "main.kscript"]);
    assert_eq!(status, Some(0), "{data}");
}

/// A library with `tableJson` gets every route with the types of its handler,
/// and `kscript routes` lists the same.
#[test]
fn a_program_lists_its_routes_with_types() {
    let p = Project::new("table");
    p.put(
        "routes.kscript",
        &format!(
            "{}\nexport fn tableJson(): string => \"[]\"\n\
             export fn table(): list => tableJson()->parseJson() ?? []\n",
            ROUTES.replace(
                "handle(self: State, value: string): string => value",
                "handle(self: State, value: any): string => \"ok\""
            )
        ),
    );
    p.put(
        "main.kscript",
        r#"import "./routes.kscript" as routes
struct Book { title: string, pages?: int, key: hidden string }
fn show(id: int = 0, page: int = 1): Book => {title: "a", key: "k"}
fn serve(path: string): string {
    return routes(path) {
        group("/shop") {
            get("/:id", show)->name(bookPage)
        }
    }
}
echo routes.table()->toJson()
"#,
    );
    let (status, data, _) = p.invoke(&["run", "main.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    let rows: Value = serde_json::from_str(data["result"]["output"].as_str().unwrap()).unwrap();
    let row = &rows[0];
    assert_eq!(row["method"], "GET", "{rows}");
    assert_eq!(row["path"], "/shop/:id", "{rows}");
    assert_eq!(row["name"], "bookPage", "{rows}");
    assert_eq!(row["handler"], "show", "{rows}");
    assert_eq!(row["params"][0]["schema"]["type"], "integer", "{rows}");
    assert_eq!(row["params"][1]["name"], "page", "{rows}");
    assert_eq!(row["params"][1]["required"], false, "{rows}");
    let properties = &row["response"]["schema"]["properties"];
    assert_eq!(properties["title"]["type"], "string", "{rows}");
    assert!(properties["key"].is_null(), "{rows}");
    #[cfg(feature = "ide")]
    {
        let (status, data, _) = p.invoke(&["routes", "main.kscript"]);
        assert_eq!(status, Some(0), "{data}");
        assert_eq!(
            data["result"]["lines"][0],
            "GET /shop/:id  show  name bookPage"
        );
    }
}

#[test]
fn a_schema_writes_the_bounds_of_floats_and_lists() {
    let p = Project::new("bounds");
    p.put(
        "routes.kscript",
        &format!(
            "{}\nexport fn tableJson(): string => \"[]\"\n\
             export fn table(): list => tableJson()->parseJson() ?? []\n",
            ROUTES.replace(
                "handle(self: State, value: string): string => value",
                "handle(self: State, value: any): string => \"ok\""
            )
        ),
    );
    p.put(
        "main.kscript",
        r#"import "./routes.kscript" as routes
type Ratio with [float] { min: -0.5, max: 1.5 }
type Lines with [list<string>] { min: 1, max: 5 }
type Price with [money] { min: GBP0.01 }
const most = 4
type Short with [string] { max: most }
struct Book { ratio: Ratio, lines: Lines, price: Price, short: Short }
fn show(id: int = 0): Book => {ratio: 1.0, lines: ["a"], price: GBP1.00, short: "a"}
fn serve(path: string): string {
    return routes(path) {
        get("/:id", show)->name(bookPage)
    }
}
echo routes.table()->toJson()
"#,
    );
    let (status, data, _) = p.invoke(&["run", "main.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    let rows: Value = serde_json::from_str(data["result"]["output"].as_str().unwrap()).unwrap();
    let properties = &rows[0]["response"]["schema"]["properties"];
    let ratio = &properties["ratio"];
    assert_eq!(ratio["type"], "number", "{rows}");
    assert_eq!(ratio["minimum"], -0.5, "{rows}");
    assert_eq!(ratio["maximum"], 1.5, "{rows}");
    let lines = &properties["lines"];
    assert_eq!(lines["minItems"], 1, "{rows}");
    assert_eq!(lines["maxItems"], 5, "{rows}");
    // A bound that a rule names is written as its value.
    assert_eq!(properties["short"]["maxLength"], 4, "{rows}");
    // JSON Schema has no keyword for a bound of money, so none is written.
    assert_eq!(properties["price"], serde_json::json!({}), "{rows}");
}

/// A type that holds itself many times is named once, so the table stays small.
#[cfg(feature = "ide")]
#[test]
fn a_type_that_holds_itself_stays_small() {
    let p = Project::new("recursive");
    p.put(
        "routes.kscript",
        &format!(
            "{}\nexport fn tableJson(): string => \"[]\"\n",
            ROUTES.replace(
                "value: string): string => value",
                "value: any): string => \"ok\""
            )
        ),
    );
    p.put(
        "main.kscript",
        r#"import "./routes.kscript" as routes
struct Node { a: list<Node>, b: list<Node>, c: list<Node>, d: list<Node>, e: list<Node>, f: list<Node> }
fn show(): list<Node> => []
fn serve(path: string): string {
    return routes(path) {
        get("/nodes", show)->name(nodes)
    }
}
"#,
    );
    let (status, data, raw) = p.invoke(&["routes", "main.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    assert!(raw.len() < 4000, "{}", raw.len());
}
