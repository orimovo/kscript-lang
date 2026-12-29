//! F17: an `bootstrap { … }` bootstrap lists route and policy files.
//! Route files keep their own `routes { … }` block; the compiler joins them
//! into one program block, and F12 route names span every file. The lowering
//! is part of the `host` builds, which can serve.
#![cfg(feature = "host")]

use crate::support;
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

// A routes library without a host: the request comes from `want.kscript`,
// which each case rewrites, and the result is echoed.
const LIB: &str = r#"import "./want.kscript" as request
export enum RouteName { unnamed }
export interface State { path: string, want: string, prefix: string, denied: int }
export fn block(): State => {path: "", want: request.want(), prefix: "", denied: 0}
export fn group(self: State, prefix: string): State => {path: "", want: self.want, prefix: self.prefix + prefix, denied: self.denied}
export fn leaveGroup(self: State): State => {path: "", want: self.want, prefix: "", denied: self.denied}
export fn get(self: State, path: string): State => {path: self.prefix + path, want: self.want, prefix: self.prefix, denied: self.denied}
export fn modifyName(self: State, name: RouteName): State => self
export fn matches(self: State): bool => self.path == self.want and self.denied == 0
export fn context(self: State): string => self.path
export fn guardUse(self: State, allowed: bool): State {
    if allowed or not matches(self) { return self }
    return {path: self.path, want: self.want, prefix: self.prefix, denied: 403}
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
export fn index(): map => {}
export fn url(name: RouteName): string => index()[name]->split("\n")->join("")
"#;

const WEB: &str = r#"import "../lib.kscript" as routes
fn home(ctx: string): string => "home " + ctx
routes {
    get("/", home)->name(home)
}
"#;

const API: &str = r#"import "../lib.kscript" as routes
fn books(ctx: string): string => "books " + ctx
routes {
    get("/books", books)->name(apiBooks)
    get("/other", books)->name(apiOther)
}
"#;

const APP: &str = r#"import "./lib.kscript" as routes
fn apiAuth(ctx: string): bool => ctx->endsWith("books")
bootstrap {
    routes("routes/web.kscript")
    routes("routes/api.kscript", prefix: "/api", use: apiAuth)
    policies("app/policies.kscript")
}
echo routes.url(apiBooks) + " " + routes.url(home)
"#;

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-app-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("routes")).unwrap();
        fs::create_dir_all(root.join("app")).unwrap();
        let p = Self(root);
        p.put("lib.kscript", LIB);
        p.put("routes/web.kscript", WEB);
        p.put("routes/api.kscript", API);
        p.put("app/policies.kscript", "export const level: int = 1\n");
        p.put("main.kscript", APP);
        p.want("/");
        p
    }

    fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
    }

    fn want(&self, path: &str) {
        self.put(
            "want.kscript",
            &format!("export fn want(): string => \"{path}\"\n"),
        );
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

    fn output(&self, args: &[&str]) -> Value {
        let (code, data) = self.run(args);
        assert_eq!(code, Some(0), "{data}");
        data["result"]["output"].clone()
    }

    // The first diagnostic has this code, in this file, covering `offending`.
    fn reject(&self, source: &str, code: &str, offending: &str) {
        self.put("main.kscript", source);
        let (status, data) = self.run(&["check", "main.kscript"]);
        assert_eq!(status, Some(1), "{data}");
        let d = &data["diagnostics"][0];
        assert_eq!(d["code"], code, "{data}");
        assert!(
            d["file"].as_str().unwrap().ends_with("main.kscript"),
            "{data}"
        );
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
fn route_files_join_one_program_block_on_both_backends() {
    let p = Project::new("join");
    let names = "/api/books /";
    for (path, expected) in [
        ("/", "home /"),
        ("/api/books", "books /api/books"),
        ("/books", "miss"),
        ("/nope", "miss"),
    ] {
        p.want(path);
        assert_eq!(
            p.output(&["run", "main.kscript"]),
            format!("{expected}\n{names}"),
            "{path}"
        );
    }
    // The file's group guard comes from the entry and denies its routes.
    p.put(
        "main.kscript",
        &APP.replace("ctx->endsWith(\"books\")", "false"),
    );
    p.want("/api/books");
    assert_eq!(
        p.output(&["run", "main.kscript"]),
        format!("denied 403\n{names}")
    );
    // With no file argument, `main.kscript` is the entry (developer CLI).
    if cfg!(feature = "host") {
        assert_eq!(p.output(&["run"]), format!("denied 403\n{names}"));
    }
    let exe = format!("server{}", std::env::consts::EXE_SUFFIX);
    let (code, data) = p.run(&["build", "main.kscript", "--out", &exe]);
    assert_eq!(code, Some(0), "{data}");
    let out = Command::new(p.0.join(&exe))
        .current_dir(&p.0)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, format!("denied 403\n{names}\n").as_bytes());
    // Listed files are the application's own, so the lock does not pin them.
    let (code, data) = p.run(&["lock", "main.kscript"]);
    assert_eq!(code, Some(0), "{data}");
    let lock = fs::read_to_string(p.0.join("kscript.lock")).unwrap();
    for file in [
        "routes/web.kscript",
        "routes/api.kscript",
        "app/policies.kscript",
    ] {
        assert!(!lock.contains(file), "{file}: {lock}");
    }
}

#[test]
fn a_mistake_in_a_routes_file_is_shown_there() {
    let p = Project::new("place");
    let source = API.replace("get(\"/other\", books)", "get(\"/other\", missing)");
    p.put("routes/api.kscript", &source);
    let (status, data) = p.run(&["check", "main.kscript"]);
    assert_eq!(status, Some(1), "{data}");
    let d = &data["diagnostics"][0];
    let file = d["file"].as_str().unwrap().replace('\\', "/");
    assert!(file.ends_with("routes/api.kscript"), "{data}");
    assert_eq!(d["start"], source.find("missing").unwrap(), "{data}");
    assert_eq!(d["span"]["line"], 5, "{data}");
}

#[test]
fn app_listings_are_checked() {
    let p = Project::new("invalid");
    let app =
        |body: &str| format!("fn apiAuth(ctx: string): bool => false\nbootstrap {{\n{body}\n}}\n");
    let web = "    routes(\"routes/web.kscript\")";
    // A file listed twice, even spelled differently.
    p.reject(
        &app(&format!("{web}\n    routes(\"./routes/web.kscript\")")),
        "KS_DUPLICATE_IMPORT",
        "routes(\"./routes/web.kscript\")",
    );
    // Paths stay inside the project: no parent, absolute, missing or computed path.
    for listed in ["../outside.kscript", "/etc/passwd", "routes/none.kscript"] {
        let listing = format!("routes(\"{listed}\")");
        p.reject(&app(&format!("    {listing}")), "KS_IMPORT_PATH", &listing);
    }
    p.reject(
        &format!(
            "let file = \"routes/web.kscript\"\n{}",
            app("    routes(file)")
        ),
        "KS_BOOTSTRAP",
        "routes(file)",
    );
    for listing in [
        "models(\"routes/web.kscript\")",
        "environments(\"routes/web.kscript\")",
    ] {
        p.reject(&app(&format!("    {listing}")), "KS_BOOTSTRAP", listing);
    }
    p.reject(
        &format!("{}{}", app(web), app(web)),
        "KS_BOOTSTRAP",
        &format!("bootstrap {{\n{web}\n}}"),
    );
    p.reject(
        &format!(
            "fn f() {{\n    {}}}\n",
            app(web).replace("fn apiAuth(ctx: string): bool => false\n", "")
        ),
        "KS_IMPORT",
        "bootstrap",
    );
    let open = "    routes(\"routes/open.kscript\")";
    // Route names are program-wide: a duplicate across files fails.
    p.put("routes/open.kscript", &WEB.replace("\"/\"", "\"/other\""));
    let (_, data) = {
        p.put("main.kscript", &app(&format!("{web}\n{open}")));
        p.run(&["check", "main.kscript"])
    };
    assert_eq!(data["diagnostics"][0]["code"], "KS_DUPLICATE", "{data}");
    // A routes file is not an ordinary module: importing it is refused.
    p.put(
        "main.kscript",
        "import \"./routes/web.kscript\" as web\necho 1\n",
    );
    let (_, data) = p.run(&["check", "main.kscript"]);
    assert_eq!(data["diagnostics"][0]["code"], "KS_MODULE_BODY", "{data}");
    // Test modules stay out of applications, as for imports.
    p.put("routes/web.test.kscript", WEB);
    let listing = "routes(\"routes/web.test.kscript\")";
    p.reject(&app(&format!("    {listing}")), "KS_TEST_ONLY", listing);
    // A nested block never reuses the top-level listing by position.
    p.put(
        "main.kscript",
        &format!("{}fn later(): bool {{\n    return bootstrap {{\n        routes(\"none.kscript\")\n    }}\n}}\n", app(web)),
    );
    let (_, data) = p.run(&["check", "main.kscript"]);
    assert_eq!(data["diagnostics"][0]["code"], "KS_IMPORT", "{data}");
    // One block per routes file.
    p.put("routes/two.kscript", &format!("{WEB}routes {{\n}}\n"));
    p.put("main.kscript", &app("    routes(\"routes/two.kscript\")"));
    let (_, data) = p.run(&["check", "main.kscript"]);
    assert_eq!(data["diagnostics"][0]["code"], "KS_MODULE_BODY", "{data}");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("web.kscript", p.0.join("routes/link.kscript")).unwrap();
        let listing = "routes(\"routes/link.kscript\")";
        p.reject(&app(&format!("    {listing}")), "KS_IMPORT_PATH", listing);
    }
}

#[test]
fn the_editor_completes_app_children_and_every_files_route_names() {
    let p = Project::new("editor");
    let complete = |source: &str| {
        p.put("edit.kscript", source);
        let (code, data) = p.run(&["complete", "edit.kscript", &source.len().to_string()]);
        assert_eq!(code, Some(0), "{data}");
        data["result"]["items"].clone()
    };
    assert_eq!(
        complete("bootstrap {\n    "),
        serde_json::json!(["routes()", "policies()"])
    );
    // Not inside a function, where an app block is an error.
    assert_eq!(
        complete("fn f() {\n    bootstrap {\n        "),
        serde_json::json!([])
    );
    let names = complete(&APP.replace(
        "echo routes.url(apiBooks) + \" \" + routes.url(home)\n",
        "echo routes.url(",
    ));
    for name in ["home", "apiBooks"] {
        assert!(
            names.as_array().unwrap().iter().any(|n| n == name),
            "{name}: {names}"
        );
    }
}

// Every file of the application, listed or imported, may call a delegated
// library like the entry. Package files are covered in app_file_grants.rs.
#[test]
fn application_files_share_the_entrys_grants() {
    let p = Project::new("grants");
    let net = p.0.join("net");
    fs::create_dir_all(net.join("src")).unwrap();
    fs::write(
        net.join("kscript.json"),
        r#"{"schemaVersion":1,"kind":"library","name":"acme/net","version":"1.0.0","exports":{".":"src/index.kscript"}}"#,
    )
    .unwrap();
    fs::write(
        net.join("src/index.kscript"),
        "export fn ping(): string => \"net\"\n",
    )
    .unwrap();
    p.put(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/net":{"path":"net","service":true}}}"#,
    );
    p.put(
        "routes/web.kscript",
        &WEB.replace(
            "import \"../lib.kscript\" as routes\n",
            "import \"../lib.kscript\" as routes\nimport \"acme/net\" as net\n",
        )
        .replace("\"home \" + ctx", "net.ping() + \" \" + ctx"),
    );
    let app = "bootstrap {\n    routes(\"routes/web.kscript\")\n}\n";
    p.put("main.kscript", app);
    // The project delegates the service, so it runs with a lock only.
    p.output(&["lock", "main.kscript"]);
    assert_eq!(p.output(&["run", "main.kscript"]), "net /");
    p.put(
        "routes/helper.kscript",
        "import \"acme/net\" as net\nexport fn name(): string => net.ping()\n",
    );
    p.put(
        "routes/web.kscript",
        &WEB.replace(
            "import \"../lib.kscript\" as routes\n",
            "import \"../lib.kscript\" as routes\nimport \"./helper.kscript\" as helper\n",
        )
        .replace("\"home \" + ctx", "helper.name() + \" \" + ctx"),
    );
    assert_eq!(p.output(&["run", "main.kscript"]), "net /");
}

#[test]
fn a_policies_file_cannot_borrow_a_routes_files_rights_or_take_guards() {
    let p = Project::new("borrow");
    let net = p.0.join("net");
    fs::create_dir_all(net.join("src")).unwrap();
    fs::write(
        net.join("kscript.json"),
        r#"{"schemaVersion":1,"kind":"library","name":"acme/net","version":"1.0.0","exports":{".":"src/index.kscript"}}"#,
    )
    .unwrap();
    fs::write(
        net.join("src/index.kscript"),
        "export fn ping(): string => \"net\"\n",
    )
    .unwrap();
    p.put(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/net":{"path":"net","service":true}}}"#,
    );
    p.put(
        "routes/web.kscript",
        &WEB.replace(
            "import \"../lib.kscript\" as routes\n",
            "import \"../lib.kscript\" as routes\nimport \"acme/net\" as net\n",
        )
        .replace(
            "fn home",
            "export fn pinged(): string => net.ping()\nfn home",
        ),
    );
    p.put(
        "app/policies.kscript",
        "import \"../routes/web.kscript\" as web\nexport fn through(): string => web.pinged()\n",
    );
    p.put(
        "main.kscript",
        "bootstrap {\n    routes(\"routes/web.kscript\")\n    policies(\"app/policies.kscript\")\n}\n",
    );
    let (_, data) = p.run(&["check", "main.kscript"]);
    assert_eq!(data["diagnostics"][0]["code"], "KS_BOOTSTRAP", "{data}");
    // A guard label on a policies listing guards nothing, so it is refused.
    p.put(
        "app/policies.kscript",
        "export fn allowed(): bool => true\n",
    );
    p.put(
        "main.kscript",
        "bootstrap {\n    routes(\"routes/web.kscript\")\n    policies(\"app/policies.kscript\", use: allowed)\n}\n",
    );
    let (_, data) = p.run(&["check", "main.kscript"]);
    assert_eq!(data["diagnostics"][0]["code"], "KS_BOOTSTRAP", "{data}");
}

// A project whose packages are the reviewed kscript/http and a kscript/routes
// that has no more than these cases need.
impl Project {
    fn package(&self, folder: &str, name: &str, index: &str, dependencies: Value) {
        let src = self.0.join(folder).join("src");
        fs::create_dir_all(&src).unwrap();
        let manifest = serde_json::json!({
            "schemaVersion": 1, "kind": "library", "name": name, "version": "1.0.0",
            "exports": {".": "src/index.kscript"}, "dependencies": dependencies,
        });
        self.put(&format!("{folder}/kscript.json"), &manifest.to_string());
        self.put(&format!("{folder}/src/index.kscript"), index);
        self.put(
            &format!("{folder}/src/want.kscript"),
            "export fn want(): string => \"/\"\n",
        );
    }

    fn with_files(name: &str) -> Option<Self> {
        let (_, catalogue) = support::catalogue().filter(|_| support::released())?;
        let p = Self::new(name);
        fs::create_dir_all(p.0.join("http/src")).unwrap();
        for (path, text) in catalogue["files"].as_object().unwrap() {
            let file = path.strip_prefix("kscript-http/");
            if let Some(file) = file.filter(|f| *f == "kscript.json" || f.starts_with("src/")) {
                p.put(&format!("http/{file}"), text.as_str().unwrap());
            }
        }
        let http = serde_json::json!({"kscript/http": {"shared": true}});
        p.package(
            "routes-lib",
            "kscript/routes",
            &files_library(),
            http.clone(),
        );
        p.package("twin", "acme/routes", &files_library(), http.clone());
        p.package("shelf", "acme/shelf", SHELF, http.clone());
        p.package("names", "acme/names", NAMES, serde_json::json!({}));
        let folders = [
            ("kscript/http", "http"),
            ("kscript/routes", "routes-lib"),
            ("acme/routes", "twin"),
            ("acme/shelf", "shelf"),
            ("acme/names", "names"),
        ];
        let folders = folders.map(|(name, path)| {
            let mut package = serde_json::json!({"path": path});
            if name != "acme/names" {
                package["listen"] = true.into();
            }
            (name.to_owned(), package)
        });
        let dependencies: serde_json::Map<String, Value> = folders.into_iter().collect();
        let manifest = serde_json::json!({"schemaVersion": 1, "dependencies": dependencies});
        p.put("kscript.json", &manifest.to_string());
        Some(p)
    }

    /// The last line of the program.
    fn last(&self) -> String {
        self.run(&["lock", "main.kscript"]);
        let output = self.output(&["run", "main.kscript"]);
        output.as_str().unwrap().lines().last().unwrap().to_owned()
    }
}

fn files_library() -> String {
    format!(
        "{LIB}import \"kscript/http\" as web\n\
         export interface Files {{ prefix: string }}\n\
         export fn files(rest: string): Files => {{prefix: rest}}\n\
         export fn sent(asked: web.Request): bool => web.serveFile(asked)\n\
         export fn handleFiles(value: Files): string => value.prefix\n\
         export fn autoFiles(): bool => false\n"
    )
}

/// Sends files behind a check of its own, under the names of the libraries.
const SHELF: &str = "import \"kscript/http\" as http\n\
    export fn serveFile(request: http.Request): bool => http.serveFile(request, \"/private/\")\n\
    export fn sendPrivate(request: http.Request): bool => serveFile(request)\n\
    export fn files(): bool => true\n\
    export fn autoFiles(): bool => false\n";

/// The same names, and nothing is ever sent.
const NAMES: &str = "export fn serveFile(): bool => true\n\
    export fn files(): bool => true\n\
    export fn autoFiles(): bool => false\n";

// kscript/routes answers a path without a route with a file of the public
// folder only while `autoFiles()` is true.
#[test]
fn a_program_that_names_a_files_route_gets_no_automatic_files() {
    let Some(p) = Project::with_files("auto-files") else {
        return;
    };
    let import = "import \"kscript/routes\" as routes\n";
    let web = "import \"kscript/http\" as web\n";
    let shown = |source: &str| {
        p.put(
            "main.kscript",
            &format!("{source}echo routes.autoFiles()\n"),
        );
        p.last()
    };
    // The library's own mentions do not count.
    assert_eq!(shown(import), "true");
    for named in [
        "fn shelf(): routes.Files => routes.files(\"a\")\n",
        "fn shelf() => routes.files(\"a\")\n",
        "fn shelf(): routes.Files => {prefix: \"a\"}\n",
        "fn shelf(all: list<routes.Files>): int => all.length\n",
        "interface Shelf { held: routes.Files? }\n",
        "fn send(): string => routes.handleFiles({prefix: \"a\"})\n",
    ] {
        assert_eq!(shown(&format!("{import}{named}")), "false", "{named}");
    }
    for sends in [
        "fn send(request: web.Request): bool => web.serveFile(request)\n",
        "fn send(all: list<web.Request>): list => all->map(fn(one) => web.serveFile(one))\n",
        // Whatever the function that does it is called.
        "export fn serveFile(request: web.Request): bool => web.serveFile(request)\n",
    ] {
        assert_eq!(shown(&format!("{import}{web}{sends}")), "false", "{sends}");
    }
    // A listed name counts, used or not.
    let listed = "import \"kscript/routes\" as routes { files }\n";
    assert_eq!(shown(listed), "false");
    // A listed route file keeps its own name for the library, while its routes
    // move into the entry.
    p.put(
        "routes/web.kscript",
        &WEB.replace("../lib.kscript", "kscript/routes"),
    );
    let api = API.replace("../lib.kscript", "kscript/routes");
    let api = api
        .replace(" as routes", " as assets")
        .replace("\nroutes {", "\nassets {");
    p.put("routes/api.kscript", &api);
    let app = APP.replace("./lib.kscript", "kscript/routes");
    p.put("main.kscript", &format!("{app}echo routes.autoFiles()\n"));
    assert_eq!(p.last(), "true");
    p.put(
        "routes/api.kscript",
        &format!("{api}fn shelf(): assets.Files => assets.files(\"a\")\n"),
    );
    assert_eq!(p.last(), "false");
}

// The finished program decides, and never a name that anybody can give.
#[test]
fn a_module_that_sends_files_ends_automatic_files_whatever_it_exports() {
    let Some(p) = Project::with_files("auto-modules") else {
        return;
    };
    p.put("shelf.kscript", SHELF);
    p.put("names.kscript", NAMES);
    let shown = |import: &str, code: &str| {
        let head = "import \"kscript/routes\" as routes\n";
        let source = format!("{head}{import}\n{code}\necho routes.autoFiles()\n");
        p.put("main.kscript", &source);
        p.last()
    };
    for from in ["./shelf.kscript", "acme/shelf"] {
        let whole = format!("import \"{from}\" as shelf");
        let listed = format!("import \"{from}\" {{ sendPrivate }}");
        for import in [whole, listed] {
            assert_eq!(shown(&import, ""), "false", "{import}");
        }
    }
    for from in ["./names.kscript", "acme/names"] {
        let import = format!("import \"{from}\" as names");
        let code = "echo names.serveFile() and names.files()";
        assert_eq!(shown(&import, code), "true", "{from}");
    }
}

#[test]
fn only_the_routes_library_of_the_application_may_send_files_by_itself() {
    let Some(p) = Project::with_files("auto-twins") else {
        return;
    };
    p.put("twin.kscript", &files_library());
    let asked = |from: &str| {
        let source = format!("import \"{from}\" as routes\necho routes.autoFiles()\n");
        p.put("main.kscript", &source);
        p.last()
    };
    assert_eq!(asked("kscript/routes"), "true");
    for twin in ["./twin.kscript", "acme/routes"] {
        assert_eq!(asked(twin), "false", "{twin}");
    }
}
