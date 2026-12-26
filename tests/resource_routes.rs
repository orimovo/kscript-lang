//! Resource children: a library lists `export const resourceChildren` as
//! data, and `resource("/books", books)` becomes one child per action the
//! module exports. Nothing in the library runs at compile time.
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const ROUTES: &str = r#"
export const resourceChildren: string = "index get, store post, show get /:key, update put /:key, destroy delete /:key"
export interface State { method: string, path: string, want: string, route: string, values: map, prefix: string }
export fn block(want: string, values: map): State => {method: "", path: "", want: want, route: "", values: values, prefix: ""}
fn at(self: State, method: string, path: string): State => {method: method, path: self.prefix + path, want: self.want, route: method + " " + self.prefix + path, values: self.values, prefix: self.prefix}
export fn get(self: State, path: string): State => at(self, "GET", path)
export fn post(self: State, path: string): State => at(self, "POST", path)
export fn put(self: State, path: string): State => at(self, "PUT", path)
export fn delete(self: State, path: string): State => at(self, "DELETE", path)
export fn group(self: State, prefix: string): State => {method: "", path: "", want: self.want, route: "", values: self.values, prefix: prefix}
export fn leaveGroup(self: State): State => {method: "", path: "", want: self.want, route: "", values: self.values, prefix: ""}
export fn modifyTag(self: State, tag: string): State => {method: self.method, path: self.path, want: self.want, route: self.route + " #" + tag, values: self.values, prefix: self.prefix}
export fn matches(self: State): bool => self.method + " " + self.path == self.want
export fn context(self: State): string => self.route
export fn param(self: State, name: string): string? => name in self.values ? self.values[name] : null
export fn pathParam(self: State, name: string): string? => self.path->split("/")->contains(":" + name) ? param(self, name) : null
export fn guardCan(self: State, allowed: bool): State => self
export fn reject(self: State, name: string): string => "reject " + name
export fn handle(self: State, value: string): string => value
export fn finish(self: State): string => "miss"
"#;

const BOOKS: &str = r#"
export fn index(ctx: string): string => "index " + ctx
export fn show(ctx: string, book: int): string => "show {book} " + ctx
export fn destroy(ctx: string, book: int): string => "destroy {book}"
fn store(ctx: string): string => "private"
"#;

const MAIN: &str = r#"import "./routes.kscript" as routes
import "./books.kscript" as books
fn serve(want: string, values: map): string {
    return routes(want, values) {
        group("/admin") {
            resource("/books", books, key: "book")->tag("r")
        }
        resource("/", books)
        resource("/o", books, except: [destroy])
        resource("/p", books, only: [show])
    }
}
echo serve("GET /admin/books", {})
echo serve("GET /admin/books/:book", {book: "7"})
echo serve("DELETE /admin/books/:book", {book: "8"})
echo serve("POST /admin/books", {})
echo serve("PUT /admin/books/:book", {book: "7"})
echo serve("GET /", {})
echo serve("GET /:book", {book: "3"})
echo serve("GET /o", {})
echo serve("DELETE /o/:book", {book: "3"})
echo serve("GET /p", {})
echo serve("GET /p/:book", {book: "4"})"#;

// `store` is private and `update` is absent, so neither is routed. Without
// `key:` the key is the keyed handlers' parameter, `book`.
const EXPECTED: &str = "index GET /admin/books #r\nshow 7 GET /admin/books/:book #r\ndestroy 8\nmiss\nmiss\n\
index GET /\nshow 3 GET /:book\nindex GET /o\nmiss\nmiss\nshow 4 GET /p/:book";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-resource-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let p = Self(root);
        p.put("routes.kscript", ROUTES);
        p.put("books.kscript", BOOKS);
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
fn resources_expand_to_exported_actions_on_both_backends() {
    let p = Project::new("parity");
    p.put("main.test.kscript", MAIN);
    p.ok(&["lock", "main.test.kscript"]);
    let vm = p.ok(&["run", "main.test.kscript", "--locked"]);
    assert_eq!(vm["output"], EXPECTED);
    let exe = format!("resource{}", std::env::consts::EXE_SUFFIX);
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
fn resources_are_checked_at_compile_time() {
    let p = Project::new("invalid");
    let line = |child: &str| {
        format!(
            "import \"./routes.kscript\" as routes\nimport \"./books.kscript\" as books\nlet path = \"/b\"\necho routes(\"GET /\", {{}}) {{ {child} }}"
        )
    };
    p.reject(&line("resource(path, books)"), "KS_SIGNATURE", "path");
    // A guard taking the key cannot cover keyless actions such as `index`,
    // whose path has no `:book` segment. Guard those routes separately.
    let guarded = "import \"./routes.kscript\" as routes\nimport \"./books.kscript\" as books\nfn owns(ctx: string, book: int): bool => true\necho routes(\"GET /\", {}) { resource(\"/b\", books)->can(owns) }";
    p.reject(guarded, "KS_ROUTE_PARAM", "owns");
    p.reject(&line("resource(\"/b\", path)"), "KS_SIGNATURE", "path");
    p.reject(&line("resource(\"/b\")"), "KS_SIGNATURE", "resource");
    p.reject(
        &line("resource(\"/b\", books, key: \"a/b\")"),
        "KS_SIGNATURE",
        "key: \"a/b\"",
    );
    // A guard and a handler must read the same segment: a key that a keyed
    // handler does not declare could bind the handler from the query.
    p.reject(
        &line("resource(\"/b\", books, key: \"id\")"),
        "KS_SIGNATURE",
        "books",
    );
    p.reject(
        &line("resource(\"/b\", books, key: \"book\", key: \"book\")"),
        "KS_DUPLICATE",
        "key: \"book\"",
    );
    p.reject(
        &line("resource(\"/b\", books)->name(\"b\")"),
        "KS_SIGNATURE",
        "name(\"b\")",
    );
    // `only:` and `except:` name actions, and `only:` those the module has.
    for (list, wrong) in [
        ("only: [fly]", "fly"),
        ("except: [fly]", "fly"),
        ("only: [store]", "store"),
        ("only: \"show\"", "only: \"show\""),
        ("only: [show], except: [index]", "except: [index]"),
    ] {
        p.reject(
            &line(&format!("resource(\"/b\", books, {list})")),
            "KS_SIGNATURE",
            wrong,
        );
    }
    // A module without any resource action.
    p.put(
        "empty.kscript",
        "export fn other(ctx: string): string => ctx\n",
    );
    let empty = line("resource(\"/b\", empty)")
        .replace("as books", "as books\nimport \"./empty.kscript\" as empty");
    p.reject(&empty, "KS_SIGNATURE", "empty");
    // A malformed library table never routes.
    for table in [
        "index\tget",
        "show get /../:key",
        "show get :key",
        "show get /a b",
    ] {
        p.put(
            "routes.kscript",
            &ROUTES.replace("index get, store post", &format!("{table}, store post")),
        );
        p.reject(&line("resource(\"/b\", books)"), "KS_SIGNATURE", "resource");
    }
    // Without the table the name is an ordinary unknown child.
    p.put(
        "routes.kscript",
        &ROUTES.replace(
            "export const resourceChildren",
            "export const otherChildren",
        ),
    );
    let (status, data) = {
        p.put("main.test.kscript", &line("resource(\"/b\", books)"));
        p.run(&["check", "main.test.kscript"])
    };
    assert_eq!(status, Some(3), "{data}");
    assert_ne!(data["diagnostics"][0]["code"], "KS_SIGNATURE", "{data}");
}
