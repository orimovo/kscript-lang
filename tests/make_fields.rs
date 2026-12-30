//! `kscript make` with fields, and `kscript make route`. The files that import
//! real libraries are tried in kscript-libraries, by `tests/make_files.py`.
#![cfg(feature = "host")]
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
};

// Enough of a routes library to compile a program that lists route files.
const LIBRARY: &str = r#"export interface State { path: string }
export fn block(): State => {path: ""}
export fn group(self: State, prefix: string): State => self
export fn leaveGroup(self: State): State => self
export fn get(self: State, path: string): State => self
export fn post(self: State, path: string): State => self
export fn matches(self: State): bool => false
export fn param(self: State, name: string): string? => null
export fn reject(self: State, name: string): string => name
export fn pathParam(self: State, name: string): string? => null
export fn handle(self: State, value: string): string => value
export fn finish(self: State): string => "none"
"#;
const MAIN: &str = r#"import "kscript/routes" as routes

bootstrap {
    routes("routes/web.kscript")
}
"#;
const WEB: &str = r#"import "kscript/routes" as routes

fn home(): string => "home"

// The pages.
routes {
    get("/", home) // first
}
"#;

pub(crate) struct Work(pub(crate) PathBuf);

impl Work {
    pub(crate) fn new() -> Self {
        let work = Self::empty();
        work.put("kscript.json", r#"{"schemaVersion":1,"dependencies":{}}"#);
        work
    }

    fn empty() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ks-fields-{}-{id}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    /// A program with one route file.
    fn site() -> Self {
        let work = Self::new();
        work.put(
            "kscript.json",
            r#"{"schemaVersion":1,"main":"main.kscript","dependencies":{"kscript/routes":{"path":"library"}}}"#,
        );
        work.put(
            "library/kscript.json",
            r#"{"schemaVersion":1,"name":"kscript/routes","kind":"library","version":"0.0.1","exports":{".":"index.kscript"}}"#,
        );
        work.put("library/index.kscript", LIBRARY);
        work.put("main.kscript", MAIN);
        work.put("routes/web.kscript", WEB);
        work
    }

    pub(crate) fn put(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub(crate) fn read(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command.current_dir(&self.0).env_remove("KSCRIPT_ENV");
        command.args(args).arg("--json");
        command
    }

    pub(crate) fn call(&self, args: &[&str]) -> (bool, Value) {
        let out = self.command(args).output().unwrap();
        let data: Value = serde_json::from_slice(&out.stdout).unwrap();
        (out.status.success(), data)
    }

    pub(crate) fn make(&self, args: &[&str]) -> Value {
        let (done, data) = self.call(&[&["make"][..], args].concat());
        assert!(done, "{args:?} {data}");
        data["result"].clone()
    }

    /// Refuses the command, and leaves every file as it was.
    pub(crate) fn refuse(&self, args: &[&str]) -> Value {
        let before = self.files();
        let (done, data) = self.call(&[&["make"][..], args].concat());
        assert!(!done, "{args:?} {data}");
        assert_eq!(before, self.files(), "{args:?}");
        data["diagnostics"][0].clone()
    }

    pub(crate) fn files(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        fn walk(dir: &Path, found: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let link = fs::symlink_metadata(&path).unwrap().is_symlink();
                if path.is_dir() && !link {
                    found.insert(path.clone(), None);
                    walk(&path, found);
                } else {
                    found.insert(path.clone(), fs::read(&path).ok());
                }
            }
        }
        let mut found = BTreeMap::new();
        walk(&self.0, &mut found);
        found
    }

    /// The new files compile, and the formatter would not change them.
    pub(crate) fn check(&self, result: &Value) {
        for file in result["files"].as_array().unwrap() {
            let file = file.as_str().unwrap();
            let (done, data) = self.call(&["check", file]);
            assert!(done, "{file} {data}");
            if cfg!(feature = "fmt") {
                let (done, data) = self.call(&["fmt", file, "--env", "dev"]);
                assert!(done, "{file} {data}");
                assert_eq!(data["result"]["formatted"], self.read(file), "{file}");
            }
        }
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let routes = self.0.join("routes");
            if routes.is_dir() {
                let _ = fs::set_permissions(routes, fs::Permissions::from_mode(0o755));
            }
        }
        fs::remove_dir_all(&self.0).unwrap();
    }
}

/// `kscript db seed` imports every seeder, so a model's must be a block when
/// the database library of the catalogue runs blocks.
#[test]
fn a_model_gets_the_seeder_that_the_database_library_runs() {
    crate::support::needs_released_catalogue!();
    let (_, catalogue) = crate::support::catalogue().unwrap();
    let manifest = catalogue["files"]["kscript-database/kscript.json"].as_str();
    let blocks = manifest.is_some_and(|m| m.contains("database/seeders"));
    let outer = Work::empty();
    outer.make(&["app", "shop", "--api"]);
    let work = Work(outer.0.join("shop"));
    let made = work.make(&["model", "Book", "title:string", "--all", "--add"]);
    let seeder = work.read("database/seeders/books.kscript");
    assert_eq!(seeder.contains("export seeder books"), blocks);
    let next = made["next"].as_array().unwrap().iter();
    let seeds = next.filter(|line| line.as_str().unwrap().contains("db seed books"));
    assert_eq!(seeds.count(), usize::from(blocks), "{made}");
    // The database command now imports the seeder that is there.
    work.make(&["model", "Pen", "name:string", "--all", "--add"]);
}

#[test]
fn each_word_becomes_a_field() {
    let work = Work::new();
    let mut tried = 0;
    for (args, lines) in [
        (
            &[
                "type",
                "Address",
                "street:string",
                "city?:string",
                "floors:int = 3",
            ][..],
            &["street: string", "city?: string", "floors: int = 3"][..],
        ),
        (
            &["request", "NewBook", "title:string", "pages:int?"],
            &["title: string", "pages: int?"],
        ),
        (&["event", "BookLent", "book_id:int"], &["book_id: int"]),
        (
            &["error", "CardRefused", "reason:string"],
            &["reason: string"],
        ),
        (
            &["error", "Lost", "reason:string", "--status", "404"],
            &["reason: string"],
        ),
        (
            &["config", "Shop", "perPage:int = 20", "names:list<string>"],
            &["perPage: int = 20", "names: list<string>"],
        ),
        (
            &["enum", "Size", "--values", "small,big_one"],
            &["small,", "big_one"],
        ),
        (
            &["module", "Prices", "--functions", "subtotal,total"],
            &["export fn subtotal(", "export fn total("],
        ),
        (
            &["extension", "Shouts", "--functions", "shout"],
            &["export fn shout(self: string"],
        ),
        (
            &["controller", "Pens", "--functions", "index,ink"],
            &["export fn index(", "export fn ink("],
        ),
        // A type of the project gets its import.
        (
            &[
                "type",
                "Parcel",
                "size:Size",
                "to:Address?",
                "all:list<Address>",
            ],
            &["{ Size }", "{ Address }", "size: Size", "to: Address?"],
        ),
        (
            &[
                "type",
                "Secret",
                "key:hidden string",
                "uses:private set int = 0",
                "last:private int = 0",
            ],
            &[
                "key: hidden string",
                "uses: private set int = 0",
                "last: private int = 0",
            ],
        ),
    ] {
        let result = work.make(args);
        let source = work.read(result["files"][0].as_str().unwrap());
        for line in lines {
            assert!(source.contains(line), "{args:?} {line}\n{source}");
        }
        work.check(&result);
        tried += 1;
    }
    assert_eq!(tried, 12);
}

#[test]
fn a_wrong_word_is_named_and_nothing_is_written() {
    let work = Work::new();
    work.make(&["enum", "Size", "--values", "small,big"]);
    work.put("types/twin.kscript", "export enum Twin { a }\n");
    work.put("enums/twin.kscript", "export enum Twin { a }\n");
    for (args, word) in [
        (&["type", "Card", "title"][..], "title"),
        (&["type", "Card", "title:"], "title:"),
        (&["type", "Card", ":string"], ":string"),
        (&["type", "Card", "a:int", "a:string"], "a:string"),
        (&["type", "Card", "a:int b:int"], "a:int b:int"),
        (&["type", "Card", "a:int\nb:int"], "a:int\nb:int"),
        (&["type", "Card", "a:int } fn x() {"], "a:int } fn x() {"),
        (&["type", "Card", "a:int = "], "a:int = "),
        (&["type", "Card", "a:Nothing"], "Nothing"),
        (&["type", "Card", "a:text"], "a:text"),
        (&["model", "Card", "perPage:int"], "perPage:int"),
        (&["model", "Card", "Title:string"], "Title:string"),
        (&["type", "Card", "--unknown"], "--unknown"),
        (&["type", "Card", "a:int", "--al"], "--al"),
        (&["enum", "Kind", "--values", "a,a"], "a"),
        (&["enum", "Kind", "--values", "a,B"], "B"),
        (&["enum", "Kind", "--values", ""], "--values"),
        (&["enum", "Kind", "--values"], "--values"),
        (&["enum", "Kind", "small"], "small"),
        (&["error", "Lost", "--status", "200"], "200"),
        (&["error", "Lost", "--status", "405"], "405"),
        (&["error", "Lost", "--status", "99999"], "99999"),
        (&["controller", "Books", "--model", "Book"], "Book"),
        (&["route", "books", "--to", "books.index"], "books"),
    ] {
        let e = work.refuse(args);
        assert_eq!(e["code"], "KS_MAKE", "{args:?}");
        assert_eq!(e["word"], word, "{args:?} {e}");
    }
    let e = work.refuse(&["type", "Card", "a:Twin"]);
    assert_eq!(e["files"].as_array().unwrap().len(), 2, "{e}");
    // Without a terminal nothing asks, and nothing waits.
    let e = work.refuse(&["model"]);
    assert_eq!(e["code"], "KS_MAKE");
    let e = work.refuse(&["type", "Size2", "a:int", "--unknown"]);
    assert_eq!(e["flags"], serde_json::json!(["--sample", "--dry-run"]));
}

#[test]
fn the_number_of_fields_has_a_limit() {
    let work = Work::new();
    let fields: Vec<_> = (0..65).map(|i| format!("f{i}:int")).collect();
    let mut args = vec!["type", "Wide"];
    args.extend(fields.iter().map(String::as_str));
    assert_eq!(work.refuse(&args)["code"], "KS_MAKE");
    args.pop();
    let result = work.make(&args);
    work.check(&result);
}

#[test]
fn a_dry_run_shows_the_files_and_writes_none() {
    let work = Work::site();
    let before = work.files();
    for args in [
        &["type", "--dry-run", "Card", "a:int"][..],
        &["type", "Card", "a:int", "--dry-run"],
        &["route", "/pens", "--dry-run", "--to", "pens.index"],
    ] {
        let result = work.make(args);
        assert_eq!(result["dryRun"], true);
        let file = result["files"][0].as_str().unwrap();
        assert!(result["preview"][file].is_string(), "{result}");
        assert_eq!(before, work.files());
    }
}

#[test]
fn an_existing_file_or_a_link_is_never_written() {
    let work = Work::new();
    work.put("types/card.kscript", "mine");
    assert_eq!(work.refuse(&["type", "Card", "a:int"])["code"], "KS_CREATE");
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let other = Work::new();
        other.put("there.kscript", "theirs");
        symlink(
            other.0.join("there.kscript"),
            work.0.join("types/a.kscript"),
        )
        .unwrap();
        symlink(other.0.join("gone"), work.0.join("types/b.kscript")).unwrap();
        symlink(&other.0, work.0.join("events")).unwrap();
        for args in [
            ["type", "A", "a:int"],
            ["type", "B", "a:int"],
            ["event", "C", "a:int"],
        ] {
            work.refuse(&args);
        }
        assert_eq!(other.read("there.kscript"), "theirs");
        assert!(!other.0.join("c.kscript").exists());
    }
}

#[test]
fn the_template_of_a_project_takes_the_fields() {
    let work = Work::new();
    work.put(
        "_templates/type.kscript",
        "// ours\nexport struct {{Name}} {\n    kept: bool\n    {{fields}}\n}\n",
    );
    let result = work.make(&["type", "Card", "a:int", "b:string"]);
    assert_eq!(
        work.read(result["files"][0].as_str().unwrap()),
        "// ours\nexport struct Card {\n    kept: bool\n    a: int\n    b: string\n}\n"
    );
    work.put(
        "_templates/type.kscript",
        "export struct {{Name}} { a: int }\n",
    );
    assert_eq!(work.refuse(&["type", "Other", "a:int"])["code"], "KS_MAKE");
    work.make(&["type", "Other"]);
}

#[test]
fn a_route_is_added_and_every_other_byte_stays() {
    for text in [WEB.to_owned(), WEB.replace('\n', "\r\n")] {
        let work = Work::site();
        work.put("routes/web.kscript", &text);
        let end = if text.contains('\r') { "\r\n" } else { "\n" };
        let result = work.make(&["route", "/pens", "--to", "pens.index"]);
        assert_eq!(result["changed"][0]["routes"], 1);
        let first = format!("import \"kscript/routes\" as routes{end}");
        let expected = text
            .replacen(
                &first,
                &format!("{first}import \"../controllers/pens.kscript\" as pens{end}"),
                1,
            )
            .replace(
                &format!("// first{end}"),
                &format!("// first{end}    get(\"/pens\", pens.index){end}"),
            );
        assert_eq!(work.read("routes/web.kscript"), expected);
        // The second one uses the import that is there.
        work.make(&[
            "route",
            "/pens/:pen",
            "--to",
            "pens.show",
            "--method",
            "post",
        ]);
        let expected = expected.replace(
            &format!("pens.index){end}"),
            &format!("pens.index){end}    post(\"/pens/:pen\", pens.show){end}"),
        );
        assert_eq!(work.read("routes/web.kscript"), expected);
        assert!(
            work.read("controllers/pens.kscript")
                .contains("fn show(pen: string)")
        );
        let (done, data) = work.call(&["check", "main.kscript"]);
        assert!(done, "{data}");
    }
}

#[test]
fn an_api_route_gets_its_file_and_its_line_in_the_program() {
    let work = Work::site();
    let result = work.make(&["route", "/pens", "--to", "pens.index", "--api"]);
    let file = "routes/api.kscript";
    assert!(result["files"].as_array().unwrap().contains(&file.into()));
    assert_eq!(result["changed"][0]["file"], "main.kscript");
    let line = &result["changed"][0]["lines"][0];
    assert_eq!(line["line"], 5);
    assert_eq!(
        work.read("main.kscript"),
        MAIN.replace(
            "web.kscript\")\n",
            "web.kscript\")\n    routes(\"routes/api.kscript\", prefix: \"/api\")\n"
        )
    );
    // The prefix counts where routes are compared.
    let e = work.refuse(&["route", "/api/pens", "--to", "pens.other"]);
    assert_eq!(
        (e["path"].as_str(), e["line"].as_u64()),
        (Some("/api/pens"), Some(5))
    );
}

#[test]
fn a_route_that_could_never_answer_is_refused() {
    let work = Work::site();
    work.make(&["route", "/pens/:pen", "--to", "pens.show"]);
    for path in ["/", "/pens/:other", "/pens/new"] {
        let e = work.refuse(&["route", path, "--to", "pens.other"]);
        assert_eq!(e["code"], "KS_MAKE", "{path}");
        assert!(e["line"].is_u64(), "{path} {e}");
    }
    work.make(&[
        "route",
        "/pens/new",
        "--to",
        "pens.other",
        "--method",
        "post",
    ]);
    work.make(&["route", "/pens/:pen/ink", "--to", "pens.ink"]);
    for path in [
        "/a b",
        "//a",
        "/a//b",
        "/..",
        "/a?b",
        "/a#b",
        "/:",
        "/:1",
        "/:a/:a",
        "/:a<",
        "/:a<int",
        "/:a*/b",
        "/\"",
        "/a\\b",
        "/é",
        "/a\n",
        "/:a<int>/:b",
        "/{a}",
    ] {
        let e = work.refuse(&["route", path, "--to", "pens.other"]);
        assert_eq!(e["word"], path);
    }
    for args in [
        &["route", "/x", "--to", "pens"][..],
        &["route", "/x", "--to", "../pens.show"],
        &["route", "/x", "--to", "pens.show()"],
        &["route", "/x", "--to", "pens.a", "--view", "About"],
        &["route", "/x", "--to", "pens.a", "--method", "trace"],
        &["route", "/x", "--view", "About"],
        &["route", "/x", "--resource", "gone"],
        &["route", "/x", "--to", "pens.a", "--name", "a)"],
    ] {
        assert_eq!(work.refuse(args)["code"], "KS_MAKE", "{args:?}");
    }
}

#[test]
fn a_file_that_cannot_be_changed_says_which_lines_go_where() {
    let work = Work::site();
    let two = format!("{WEB}\nroutes {{\n    get(\"/b\", home)\n}}\n");
    for (text, code) in [
        (two.as_str(), "KS_MAKE"),
        ("import \"kscript/routes\" as routes\n", "KS_MAKE"),
        ("import \"kscript/routes\" as routes\nroutes {", "KS_SYNTAX"),
    ] {
        work.put("routes/web.kscript", text);
        let e = work.refuse(&["route", "/pens", "--to", "pens.index"]);
        assert_eq!(e["code"], code, "{e}");
        // The import and the route, where no one block can take them.
        let lines = e["lines"].as_array().map_or(0, Vec::len);
        assert_eq!(lines, if code == "KS_MAKE" { 2 } else { 0 }, "{e}");
    }
    // The import shares its line with a statement.
    work.put(
        "routes/web.kscript",
        &WEB.replace("as routes\n\nfn home", "as routes; fn home"),
    );
    let e = work.refuse(&["route", "/pens", "--to", "pens.index"]);
    if e["code"] == "KS_MAKE" {
        assert_eq!(e["lines"][0]["after"], 1, "{e}");
        assert_eq!(e["lines"][1]["block"], 4, "{e}");
    }
    #[cfg(unix)]
    {
        let real = work.0.join("real.kscript");
        fs::write(&real, WEB).unwrap();
        let link = work.0.join("routes/web.kscript");
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        work.refuse(&["route", "/pens", "--to", "pens.index"]);
    }
}

#[test]
fn a_program_that_is_broken_already_shows_its_own_error() {
    let work = Work::site();
    work.put("main.kscript", &format!("{MAIN}\nlet a: int = \"x\"\n"));
    let e = work.refuse(&["route", "/pens", "--to", "pens.index"]);
    assert_ne!(e["code"], "KS_MAKE");
    assert_eq!(
        Path::new(e["file"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        work.0.join("main.kscript").canonicalize().unwrap()
    );
}

#[cfg(unix)]
#[test]
fn a_write_that_fails_takes_back_the_others() {
    use std::os::unix::fs::PermissionsExt;
    let work = Work::site();
    let folder = work.0.join("routes");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(folder.join("probe"), "").is_ok() {
        // Root may write everywhere.
        fs::remove_file(folder.join("probe")).unwrap();
        return;
    }
    let (done, data) = work.call(&["make", "route", "/pens", "--to", "pens.index"]);
    assert!(!done, "{data}");
    assert!(!work.0.join("controllers/pens.kscript").exists());
    assert_eq!(work.read("routes/web.kscript"), WEB);
}

#[test]
fn a_package_beside_the_application_keeps_its_names() {
    let work = Work::site();
    let source = format!("{LIBRARY}export struct Address {{ street: string }}\n");
    work.put("library/index.kscript", &source);
    let e = work.refuse(&["type", "House", "place:Address"]);
    assert_eq!(e["word"], "Address", "{e}");
    work.make(&["type", "Address", "city:string"]);
    let result = work.make(&["type", "House", "place:Address"]);
    work.check(&result);
}

/// The folders of copies in `temp`.
fn copies(temp: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(temp).unwrap();
    entries.map(|entry| entry.unwrap().path()).collect()
}

/// `kscript make` with this folder for temporary files.
fn making(work: &Work, temp: &Path, args: &[&str]) -> Command {
    let mut command = work.command(&[&["make"][..], args].concat());
    for name in ["TMPDIR", "TMP", "TEMP"] {
        command.env(name, temp);
    }
    command.stdout(Stdio::null());
    command
}

const ROUTE: [&str; 4] = ["route", "/pens", "--to", "pens.index"];

#[test]
fn a_copy_of_the_project_holds_no_other_files() {
    let work = Work::site();
    let temp = Work::empty();
    let others = [
        "secrets.json",
        "notes/prod.env",
        "id_rsa",
        "kscript-services.json",
    ];
    for file in others {
        work.put(file, "hush");
    }
    let mut child = making(&work, &temp.0, &ROUTE).spawn().unwrap();
    let mut seen = BTreeSet::new();
    let done = loop {
        for copy in copies(&temp.0) {
            for dir in ["", "notes", "routes"] {
                let entries = fs::read_dir(copy.join(dir)).into_iter().flatten();
                seen.extend(entries.flatten().map(|e| e.file_name()));
            }
        }
        if let Some(done) = child.try_wait().unwrap() {
            break done;
        }
    };
    assert!(done.success());
    assert!(seen.contains(OsStr::new("web.kscript")), "{seen:?}");
    for file in others {
        let name = Path::new(file).file_name().unwrap();
        assert!(!seen.contains(name), "{file}");
    }
    assert!(copies(&temp.0).is_empty());
}

#[test]
fn a_copy_that_a_killed_command_left_is_removed_by_the_next() {
    let work = Work::site();
    let temp = Work::empty();
    temp.put("kscript-make-1-0/.held", "");
    temp.put("kscript-make-1-0/main.kscript", "");
    // Not a copy, or not known to be one.
    temp.put("kscript-make-2-0/main.kscript", "");
    temp.put("notes/.held", "");
    // A command that still runs holds its file.
    let held = fs::File::open(temp.0.join("kscript-make-1-0/.held")).unwrap();
    held.try_lock().unwrap();
    let run = |name: &str| {
        let args = ["type", name, "a:int"];
        let done = making(&work, &temp.0, &args).status().unwrap();
        assert!(done.success());
    };
    run("Cup");
    assert_eq!(copies(&temp.0).len(), 3);
    drop(held);
    run("Pen");
    assert_eq!(copies(&temp.0).len(), 2);
    assert!(!temp.0.join("kscript-make-1-0").exists());
}

#[cfg(all(unix, feature = "ide"))]
#[test]
fn a_command_that_is_stopped_leaves_no_copy() {
    let work = Work::site();
    let temp = Work::empty();
    let before = work.files();
    let mut child = making(&work, &temp.0, &ROUTE).spawn().unwrap();
    while !copies(&temp.0).iter().any(|c| c.join(".held").exists()) {
        assert!(child.try_wait().unwrap().is_none(), "it ended too early");
    }
    let id = child.id().to_string();
    assert!(
        Command::new("kill")
            .args(["-INT", &id])
            .status()
            .unwrap()
            .success()
    );
    let done = child.wait().unwrap();
    assert!(copies(&temp.0).is_empty());
    // All of it or nothing, whenever the signal came.
    assert_eq!(before == work.files(), !done.success());
}

/// Starts `make` as a terminal does, waits for `when`, and ends it and what it
/// started as Ctrl-C does there.
#[cfg(all(unix, feature = "ide"))]
fn stop_when(mut command: Command, when: impl Fn() -> bool) -> std::process::ExitStatus {
    use std::os::unix::process::CommandExt;
    let mut child = command.process_group(0).spawn().unwrap();
    while !when() {
        assert!(child.try_wait().unwrap().is_none(), "it ended too early");
    }
    let group = format!("-{}", child.id());
    let signal = |name: &str| {
        Command::new("kill")
            .args([name, "--", &group])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    assert!(signal("-INT"));
    let done = child.wait().unwrap();
    while signal("-0") {
        std::thread::yield_now();
    }
    done
}

/// A new application is built in a temporary copy first, for seconds.
#[cfg(all(unix, feature = "ide"))]
#[test]
fn a_new_application_that_is_stopped_while_it_is_built_leaves_nothing() {
    let work = Work::new();
    let temp = Work::empty();
    let before = work.files();
    // Its first files are written, and nearly all of the work is still to come.
    let done = stop_when(making(&work, &temp.0, &["app", "shop", "--api"]), || {
        let written = |copy: &PathBuf| copy.join("main.kscript").exists();
        copies(&temp.0).iter().any(written)
    });
    assert_eq!(done.code(), Some(130));
    assert_eq!(work.files(), before);
    assert!(copies(&temp.0).is_empty());
}

/// A folder that is there gets the files one by one.
#[cfg(all(unix, feature = "ide"))]
#[test]
fn a_stop_while_the_files_are_placed_waits_for_all_of_them() {
    let work = Work::new();
    let temp = Work::empty();
    work.put("skeleton/kscript.json", r#"{"schemaVersion":1}"#);
    for number in 0..1900 {
        work.put(&format!("skeleton/notes/{number:04}.txt"), "note");
    }
    fs::create_dir(work.0.join("new")).unwrap();
    let args = ["app", "new", "--template", "skeleton"];
    let done = stop_when(making(&work, &temp.0, &args), || {
        work.0.join("new/kscript.json").exists()
    });
    assert!(done.success(), "{done:?}");
    assert_eq!(
        fs::read_dir(work.0.join("new/notes")).unwrap().count(),
        1900
    );
}

#[test]
fn temporary_files_inside_the_project_are_not_copied_too() {
    let work = Work::site();
    let temp = work.0.join("tmp");
    fs::create_dir(&temp).unwrap();
    assert!(making(&work, &temp, &ROUTE).status().unwrap().success());
    assert!(copies(&temp).is_empty());
}

/// The commands of the guide that need no library, as they are printed there.
#[test]
fn the_commands_of_the_guide_run() {
    let guide = include_str!("../docs/scaffolding.md").replace("\r\n", "\n");
    let part = guide.split("## Write the fields in the command").nth(1);
    let block = part.unwrap().split("```").nth(1).unwrap();
    let work = Work::new();
    let mut tried = 0;
    for line in block.lines().filter(|l| l.starts_with("kscript make ")) {
        let words = line.split('"').enumerate().flat_map(|(i, text)| {
            let quoted = i % 2 == 1;
            text.split(move |c| !quoted && c == ' ')
        });
        let words: Vec<_> = words.filter(|w| !w.is_empty()).skip(2).collect();
        let result = work.make(&words);
        work.check(&result);
        tried += 1;
    }
    assert_eq!(tried, 7);
    let shown = part.unwrap().split("```kscript\n").nth(1).unwrap();
    assert_eq!(
        shown.split("```").next().unwrap(),
        work.read("types/address.kscript")
    );
}

#[test]
fn names_take_folders_and_a_project_can_move_its_own() {
    let work = Work::new();
    let made = work.make(&["script", "blog/Nightly"]);
    assert_eq!(
        made["files"],
        serde_json::json!(["scripts/blog/nightly.kscript"])
    );
    let made = work.make(&["type", "admin/User", "name:string", "--dir", "app/kinds"]);
    assert_eq!(
        made["files"],
        serde_json::json!(["app/kinds/admin/user.kscript"])
    );
    work.put(
        "kscript.json",
        r#"{"schemaVersion":1,"paths":{"scripts":"tools"}}"#,
    );
    let made = work.make(&["script", "Weekly"]);
    assert_eq!(made["files"], serde_json::json!(["tools/weekly.kscript"]));
    // A file that is there stays, unless --force says otherwise.
    work.put("tools/weekly.kscript", "echo 1\n");
    work.refuse(&["script", "Weekly"]);
    work.make(&["script", "Weekly", "--force"]);
    assert_ne!(work.read("tools/weekly.kscript"), "echo 1\n");
    work.put("types/book.kscript", "export struct Book { a: int }\n");
    work.refuse(&["type", "Book", "title:string"]);
    work.make(&["type", "Book", "title:string", "--force"]);
    assert!(work.read("types/book.kscript").contains("title: string"));
    work.refuse(&["script", "../x"]);
    work.refuse(&["script", "x", "--dir", "../up"]);
    let (done, help) = work.call(&["help", "make", "model"]);
    assert!(done, "{help}");
    let help = help["result"]["help"].as_str().unwrap();
    assert!(help.contains("Writes models/NAME.kscript"), "{help}");
}

#[test]
fn a_project_adds_its_own_kinds_and_flags_fill_the_samples() {
    let work = Work::new();
    work.put(
        "_templates/report.kscript",
        "// make: reports/{{file}}.kscript\nlet {{name}} = \"{{Name}} by {{who}}\"\necho {{name}}\n",
    );
    let listed = work.make(&["--list"]);
    let last = listed["templates"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["type"], "report", "{listed}");
    work.refuse(&["report", "Weekly"]);
    let made = work.make(&["report", "Weekly", "--who", "Ann"]);
    assert_eq!(made["files"], serde_json::json!(["reports/weekly.kscript"]));
    work.check(&made);
    work.put(
        "_templates/bad.kscript",
        "// make: ../{{file}}.kscript\necho 1\n",
    );
    work.refuse(&["bad", "Out"]);
    let made = work.make(&[
        "markdown", "News", "--title", "The news", "--layout", "page",
    ]);
    assert_eq!(made["files"], serde_json::json!(["markdown/news.md"]));
    assert!(
        work.read("markdown/news.md")
            .starts_with("---\ntitle: The news\nlayout: page\n")
    );
    work.make(&[
        "mail",
        "Welcome",
        "--subject",
        "Hello",
        "--vars",
        "name,day",
    ]);
    let mail = work.read("views/mail/welcome.kscript");
    assert!(
        mail.contains("subject: 'Hello'") && mail.contains("    day: string"),
        "{mail}"
    );
    work.refuse(&["mail", "Other", "--subject", "a'b"]);
    let made = work.make(&["const", "Limits", "size:int = 10"]);
    work.check(&made);
    let made = work.make(&["native", "Code", "--min", "2", "--max", "8"]);
    work.check(&made);
    let made = work.make(&[
        "error",
        "Gone",
        "--status",
        "404",
        "--message",
        "It is gone",
    ]);
    work.check(&made);
}

#[test]
fn a_path_alone_says_who_answers_it() {
    let work = Work::site();
    for (args, line) in [
        (&["route", "/pens"][..], "get(\"/pens\", pens.index)"),
        (&["route", "/pens/:pen"], "get(\"/pens/:pen\", pens.show)"),
        (
            &["route", "/pens/:pen/cap"],
            "get(\"/pens/:pen/cap\", pens.cap)",
        ),
        (
            &["route", "/pens", "--method", "post"],
            "post(\"/pens\", pens.store)",
        ),
    ] {
        work.make(args);
        assert!(
            work.read("routes/web.kscript").contains(line),
            "{args:?} {}",
            work.read("routes/web.kscript")
        );
    }
}

#[test]
fn a_template_keeps_what_its_gitattributes_say() {
    let work = Work::new();
    work.put("skeleton/kscript.json", r#"{"schemaVersion":1}"#);
    work.put(
        "skeleton/.gitattributes",
        "libraries/** -text\n*.txt eol=crlf\n",
    );
    work.make(&["app", "my-shop", "--template", "skeleton"]);
    let project = work.0.join("my-shop");
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&project)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", &project)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    git(&["init", "-q"]);
    let said = git(&[
        "check-attr",
        "text",
        "eol",
        "--",
        "libraries/a.kscript",
        "a.txt",
        "main.kscript",
    ]);
    for line in [
        "libraries/a.kscript: text: unset",
        "a.txt: eol: crlf",
        "main.kscript: eol: lf",
    ] {
        assert!(said.contains(line), "{line}: {said}");
    }
}

#[test]
fn a_project_is_copied_from_a_template_folder_with_its_name_filled_in() {
    let work = Work::new();
    work.put("skeleton/kscript.json", r#"{"schemaVersion":1}"#);
    work.put("skeleton/{{file}}.kscript", "echo \"{{Name}}\"\n");
    work.put("skeleton/.env", "SECRET=1\n");
    work.put("skeleton/.gitignore", ".env\n");
    let made = work.make(&["app", "my-shop", "--template", "skeleton"]);
    assert_eq!(
        made["files"],
        serde_json::json!([
            ".gitattributes",
            ".gitignore",
            "kscript.json",
            "my-shop.kscript"
        ])
    );
    assert_eq!(work.read("my-shop/my-shop.kscript"), "echo \"MyShop\"\n");
    assert!(!work.0.join("my-shop/.env").exists());
    work.refuse(&["app", "skeleton/inner", "--template", "skeleton"]);
    work.refuse(&["app", "other", "--template", "nowhere"]);
}

/// A strict policy leaves out the signed-in user that acts, so the pages of
/// sign-in need no ability of another model. Its own routes stay refused.
#[test]
fn a_strict_model_covers_its_routes_and_not_the_sign_in_pages() {
    crate::support::needs_released_catalogue!();
    let outer = Work::empty();
    outer.make(&["app", "shop", "--api"]);
    let work = Work(outer.0.join("shop"));
    work.make(&["model", "Book", "title:string", "--all", "--add"]);
    let lock = || {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&work.0)
            .args(["lock", "main.kscript", "--json"])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    // `auth.kscript` has routes that take the user and no book.
    let found = lock();
    assert!(!found.contains("KS_POLICY"), "{found}");
    let routes = work.read("routes/api.kscript");
    for takes in ["book: Book", "user: auth.User, book: Book"] {
        let peek = format!(
            "fn peek({takes}): string => \"seen\"\n\nroutes {{\n    get(\"/peek/:book\", peek)\n"
        );
        let text = format!(
            "import \"../models/book.kscript\" {{ Book }}\n{}",
            routes.replacen("routes {\n", &peek, 1)
        );
        std::fs::write(work.0.join("routes/api.kscript"), text).unwrap();
        let found = lock();
        assert!(found.contains("KS_POLICY"), "{takes}: {found}");
    }
}
