#![cfg(feature = "host")]
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Work(PathBuf);
impl Work {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "ks-make-{}-{:?}-{:?}",
            std::process::id(),
            std::thread::current().id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        fs::write(
            root.join("kscript.json"),
            r#"{"schemaVersion":1,"dependencies":{}}"#,
        )
        .unwrap();
        Self(root)
    }
    fn call(&self, dir: &Path, args: &[&str], success: bool) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(dir)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .arg("--json")
            .output()
            .unwrap();
        let data: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(out.status.success(), success, "{args:?} {data}");
        if success {
            data["result"].clone()
        } else {
            data["diagnostics"][0].clone()
        }
    }
    fn make(&self, args: &[&str], success: bool) -> Value {
        self.call(&self.0, &[&["make"][..], args].concat(), success)
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
#[test]
fn every_template_can_be_generated_and_checked() {
    let project = Work::new();
    let list = project.make(&["--list"], true);
    let templates = list["templates"].as_array().unwrap();
    assert_eq!(templates.len(), 38);
    for spec in templates {
        let kind = spec["type"].as_str().unwrap();
        let result = project.make(&[kind, "BlogPost"], true);
        let file = result["files"][0].as_str().unwrap();
        assert_eq!(
            file,
            spec["path"]
                .as_str()
                .unwrap()
                .replace("{{file}}", "blog-post")
        );
        // These templates require explicit dependencies. Check their
        // runnable forms in tests/projects.rs with the installed catalogue.
        if matches!(
            kind,
            "route"
                | "env"
                | "job"
                | "migration"
                | "schedule"
                | "seeder"
                | "window"
                | "component"
                | "page"
                | "layout"
                | "view"
                | "partial"
                | "model"
                | "mail"
                | "document"
                | "markdown"
        ) {
            let source = fs::read_to_string(project.0.join(file)).unwrap();
            assert!(source.contains(match kind {
                "component" => "export component BlogPost {",
                "page" | "layout" | "view" | "partial" => "export view BlogPost(",
                "route" => r#"get(path: "/blog-post") => "Hello BlogPost""#,
                "schedule" => r#"schedule.run(words, ["#,
                "migration" => r#"export migration blogPost {"#,
                "seeder" => r#"export seeder blogPost {"#,
                "job" => "export job BlogPost(queues: [BlogPostJobs]) {",
                "model" => "export orm BlogPost(exposed) {",
                "mail" => "export mail BlogPost(",
                "document" => r#"document.article(title: "BlogPost")"#,
                "markdown" => "title: BlogPost\nlayout: default",
                "window" => r#"ui.window("BlogPost", 0, view"#,
                _ => r#"name: "blog-post""#,
            }));
            // A .md file is no program.
            if kind != "markdown" {
                // It lacks its libraries here, but it must still be KScript.
                let refused = project.call(&project.0, &["check", file], false);
                assert_ne!(refused["code"], "KS_SYNTAX", "{kind} {refused}");
            }
        } else {
            project.call(&project.0, &["check", file], true);
        }
    }
}
/// The templates that write a model's fields, as text that parses.
#[cfg(feature = "fmt")]
#[test]
fn templates_with_the_fields_of_a_model_parse() {
    // A model names libraries of the catalogue.
    if crate::support::catalogue().is_none() {
        return;
    }
    let project = Work::new();
    let fields = ["title:string", "pages:int"];
    let made = [
        &["model", "Book"][..],
        &["component", "Card", "--model", "Book", "--add"],
        &["component", "Edit", "--model", "Book", "--form"],
        &["view", "Shelf", fields[0], fields[1]],
        &["component", "Tally", fields[0], fields[1]],
    ];
    for (number, args) in made.into_iter().enumerate() {
        // The model brings its libraries with it.
        let args = match number {
            0 => [args, &fields[..], &["--add"]].concat(),
            _ => args.to_vec(),
        };
        for file in project.make(&args, true)["files"].as_array().unwrap() {
            let file = file.as_str().unwrap();
            if file.ends_with(".kscript") {
                let text = fs::read_to_string(project.0.join(file)).unwrap();
                // `fmt` reads the file alone, without its imports.
                let said = project.call(&project.0, &["fmt", file, "--check"], true);
                assert!(!text.is_empty(), "{said}");
            }
        }
    }
}

#[test]
fn custom_source_never_controls_paths_or_runs_at_generation() {
    let project = Work::new();
    project.make(&["templates", "component"], true);
    let template = project.0.join("_templates/component.kscript");
    fs::write(
        &template,
        "// {{Name}} {{name}} {{file}}\nthrow Template 'Unexpected evaluation'",
    )
    .unwrap();
    let args = ["component", "InvoiceCard", "--dry-run"];
    let preview = project.make(&args, true);
    let path = "_components/invoice-card.kscript";
    assert_eq!(
        preview["preview"][path],
        "// InvoiceCard invoiceCard invoice-card\nthrow Template 'Unexpected evaluation'"
    );
    assert!(!project.0.join("_components").exists());
    project.call(
        template.parent().unwrap(),
        &["make", "component", "InvoiceCard"],
        true,
    );
    project.make(&["component", "Another,InvoiceCard"], false);
    assert!(!project.0.join("_components/another.kscript").exists());
    assert_eq!(
        fs::read_to_string(project.0.join(path)).unwrap(),
        preview["preview"][path]
    );
    for name in [
        "",
        "Bad/../Path",
        "../escape",
        "1Bad",
        "bad\nname",
        "A,a",
        "CON",
        "lpt1",
    ] {
        project.make(&["model", name], false);
    }
    project.make(&["model", "Invoice", "--env", "prod"], false);
    project.make(&["unknown", "Invoice"], false);
    project.make(&["env", &"A".repeat(64)], false);
    project.make(&["model", "Customer,Invoice"], true);
    assert!(project.0.join("models/invoice.kscript").exists());
    assert!(project.0.join("models/customer.kscript").exists());
}
/// With the settings library, `make config` writes a settings block. The names
/// go into a file to share, and no value does.
#[test]
fn settings_of_a_project_come_with_their_names() {
    let project = Work::new();
    let plain = project.make(&["config", "Shop", "--dry-run"], true);
    assert_eq!(plain["files"], serde_json::json!(["config/shop.kscript"]));
    let digest = "a".repeat(64);
    let pin = serde_json::json!({"version":"0.1.0","manifestSha256":digest,"sourceSha256":digest});
    let manifest = serde_json::json!({"schemaVersion":1,"dependencies":{
        "kscript/settings":{"path":"libraries/kscript-settings","pin":pin}}});
    fs::write(project.0.join("kscript.json"), manifest.to_string()).unwrap();
    project.make(&["config", "Shop"], true);
    let read = |file: &str| fs::read_to_string(project.0.join(file)).unwrap();
    let source = read("config/shop.kscript");
    assert!(source.contains("settings Shop {") && source.contains("hidden string"));
    let names = read(".env.example");
    assert!(names.lines().all(|line| line.ends_with('=')), "{names}");
    // A list that somebody keeps is left alone.
    fs::write(project.0.join(".env.example"), "OWN=\n").unwrap();
    project.make(&["config", "Other"], true);
    assert_eq!(read(".env.example"), "OWN=\n");
    // A new project keeps the files with values out of its repository.
    project.make(&["app", "demo"], true);
    let ignored = read("demo/.gitignore");
    let rules: Vec<_> = ignored.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(rules, [".env*", "!.env.example", ".secrets/", ".kscript/"]);
}
#[test]
#[cfg(unix)]
fn refuses_symlinked_templates_and_destinations() {
    use std::os::unix::fs::symlink;
    let project = Work::new();
    let other = Work::new();
    symlink(&other.0, project.0.join("database")).unwrap();
    project.make(&["migration", "One"], false);
    assert!(!other.0.join("migrations").exists());
    symlink(&other.0, project.0.join("_templates")).unwrap();
    project.make(&["templates"], false);
    project.make(&["model", "Invoice"], false);
    assert!(!project.0.join("models").exists());
}

#[test]
fn reject_options_currency_prefixes_and_broken_projects_before_writing() {
    let project = Work::new();
    for name in ["API2", "iOS7", "API2User"] {
        project.make(&["model", name], false);
    }
    project.make(&["project", "--api"], false);
    project.call(&project.0, &["make", "app", "--web", "--help"], false);
    assert!(!project.0.join("--api").exists());
    assert!(!project.0.join("--help").exists());
    fs::write(project.0.join("kscript.json"), "{").unwrap();
    project.make(&["script", "New"], false);
    assert!(!project.0.join("scripts").exists());
}

#[cfg(unix)]
#[test]
fn refuse_linked_directories_before_writes() {
    use std::os::unix::fs::symlink;
    let project = Work::new();
    let other = Work::new();
    fs::write(other.0.join("main.kscript"), "echo 1").unwrap();
    symlink(&other.0, project.0.join("alias")).unwrap();
    project.call(&project.0, &["check", "alias/"], false);
    project.call(&project.0, &["make", "app", "alias/demo"], false);
    project.make(&["lib", "acme/demo", "alias/demo"], false);
    assert!(!other.0.join("demo").exists());
}

// APFS rejects this byte sequence before the CLI can observe it.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn refuse_non_text_roots_before_writes() {
    use std::os::unix::ffi::OsStrExt;
    let project = Work::new();
    let path = project
        .0
        .join(std::ffi::OsStr::from_bytes(b"non-utf8-\xff"));
    fs::create_dir(&path).unwrap();
    fs::copy(project.0.join("kscript.json"), path.join("kscript.json")).unwrap();
    project.call(&path, &["make", "script", "Atomic"], false);
    assert!(!path.join("scripts").exists());
}

#[test]
fn generated_guard_and_middleware_deny_missing_and_foreign_subjects() {
    let project = Work::new();
    project.make(&["guard", "Owner"], true);
    project.make(&["middleware", "Access"], true);
    fs::write(
        project.0.join("main.test.kscript"),
        r#"
import "./guards/owner.kscript" as owner
import "./middleware/access.kscript" as access

assert(not owner.permits(null, "first"))
assert(not owner.permits("", ""))
assert(not owner.permits("01", "1"))
assert(not owner.permits("second", "first"))
assert(access.checkAccess(owner.permits("first", "first"), 403).allowed)
assert(not access.checkAccess(owner.permits(null, "first"), 403).allowed)
"#,
    )
    .unwrap();
    project.call(&project.0, &["run", "main.test.kscript"], true);
}

#[test]
fn project_commands_are_discoverable_and_reject_invalid_options() {
    let work = Work::new();
    assert_eq!(
        work.make(&["--list"], true)["projects"],
        serde_json::json!(["app", "lib"])
    );
    work.make(&["app", "--help"], true);
    work.make(&["lib", "--help"], true);
    work.call(&work.0, &["new", "--app", "old"], false);
    work.make(&["app", "bad", "--api", "--web"], false);
    work.make(&["lib", "unqualified", "bad"], false);
    assert!(!work.0.join("old").exists() && !work.0.join("bad").exists());
    work.make(&["lib", "acme/pricing", "pricing"], true);
    assert!(work.0.join("pricing/src/index.kscript").is_file());
    work.make(&["lib", "acme/pricing", "pricing"], false);
}

#[test]
fn a_choice_that_does_not_exist_writes_nothing() {
    let work = Work::new();
    for args in [
        &["--api", "--database", "oracle"][..],
        &["--api", "--database"],
        &["--api", "--deploy", "heroku"],
        &["--api", "--port", "0"],
        &["--api", "--port", "65536"],
        &["--api", "--port", "-1"],
        &["--api", "--auth", "--no-auth"],
        &["--api", "--database", "none", "--auth"],
        &["--cache"],
        &["--web", "--port", "8123"],
        &["--api", "--fullstack"],
        &["--api", "--api"],
        &["other", "--api"],
    ] {
        let found = work.make(&[&["app", "shop"], args].concat(), false);
        assert_eq!(found["code"], "KS_MAKE", "{args:?}");
        assert!(!work.0.join("shop").exists(), "{args:?}");
    }
    let found = work.make(&["app", "shop", "--api", "--deploy", "heroku"], false);
    let targets = serde_json::json!(["server", "fly", "kubernetes", "systemd"]);
    assert_eq!(found["values"], targets);
}

/// Without the address of the site every page of sign-in answers 500, so the
/// health answer of a project with pages must not say 200 then. The reason is
/// for the log: the answer of a thrown failure says nothing.
#[cfg(feature = "ide")]
#[test]
fn the_health_answer_of_a_site_with_sign_in_fails_without_its_address() {
    crate::support::needs_released_catalogue!();
    let work = Work::new();
    for (kind, asks) in [("--fullstack", true), ("--api", false)] {
        work.make(&["app", &kind[2..], kind], true);
        let route = work.0.join(&kind[2..]).join("routes/api.kscript");
        let route = fs::read_to_string(route).unwrap();
        assert_eq!(route.contains("if request.site == null"), asks, "{route}");
        assert_eq!(route.contains("throw NoSiteAddress"), asks, "{route}");
    }
}

#[cfg(feature = "ide")]
#[test]
fn a_deployment_is_one_new_file_with_names_only() {
    crate::support::needs_released_catalogue!();
    let work = Work::new();
    let args = [
        "app",
        "shop",
        "--api",
        "--database",
        "none",
        "--port",
        "8123",
    ];
    work.make(&args, true);
    let root = work.0.join("shop");
    let read = |file: &str| fs::read_to_string(root.join(file)).unwrap();
    let make = |args: &[&str], ok: bool| work.call(&root, &[&["make"], args].concat(), ok);
    // A library is a question, and there is nobody to answer it.
    assert_eq!(make(&["deploy"], false)["code"], "KS_MAKE");
    assert!(!root.join("environments").exists());
    let file = "environments/production.kscript";
    for (target, word) in [
        ("server", "ssh"),
        ("fly", "FLY_API_TOKEN"),
        ("kubernetes", "KUBECONFIG"),
        ("systemd", "ssh"),
    ] {
        let shown = make(&["deploy", "--to", target, "--add", "--dry-run"], true);
        assert!(!root.join(file).exists());
        let made = make(&["deploy", "--to", target, "--add"], true);
        assert_eq!(made["files"], shown["files"]);
        let source = read(file);
        assert!(
            source.contains("8123") && !source.contains("{{"),
            "{source}"
        );
        work.call(&root, &["deploy", "--lock"], true);
        let plan = work.call(&root, &["deploy", "--env", "production", "--plan"], true);
        assert!(plan.to_string().contains(word), "{plan}");
        // The second one finds a file and leaves it.
        make(&["deploy", "--to", "server", "--add"], false);
        assert_eq!(read(file), source);
        fs::remove_file(root.join(file)).unwrap();
    }
    // Also in a folder below: the pattern of Docker without ** is the root.
    assert!(read(".dockerignore").lines().any(|line| line == "**/.env*"));
    for args in [
        &["deploy", "--to", "heroku"][..],
        &["deploy", "shop"],
        &["docker", "--to", "fly"],
    ] {
        assert_eq!(make(args, false)["code"], "KS_MAKE", "{args:?}");
    }
}

#[test]
fn a_new_project_appears_whole_or_not_at_all() {
    crate::support::needs_released_catalogue!();
    let work = Work::new();
    // What a command that was killed left, and a folder that only looks so.
    for (folder, file) in [(".kscript-new-1", ".held"), (".kscript-new-2", "mine")] {
        fs::create_dir(work.0.join(folder)).unwrap();
        fs::write(work.0.join(folder).join(file), "").unwrap();
    }
    let root = work.0.join("shop");
    let mut run = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&work.0)
        .env_remove("KSCRIPT_ENV")
        .args(["make", "app", "shop", "--api", "--database", "none"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    while !root.exists() && run.try_wait().unwrap().is_none() {}
    // The moment that the folder has its name, before the command ends.
    let first = files(&root);
    assert!(run.wait().unwrap().success());
    assert!(!first.is_empty());
    assert_eq!(first, files(&root));
    let mut left: Vec<_> = fs::read_dir(&work.0).unwrap().flatten().collect();
    left.retain(|e| e.file_name().to_string_lossy().starts_with(".kscript-new-"));
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].file_name(), ".kscript-new-2");
    // A file that is there stays the only one.
    fs::create_dir(work.0.join("own")).unwrap();
    fs::write(work.0.join("own/mine"), "mine").unwrap();
    work.make(&["app", "own", "--api", "--database", "none"], false);
    assert_eq!(files(&work.0.join("own")).len(), 1);
}

fn files(root: &Path) -> Vec<PathBuf> {
    let mut found = vec![];
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        match entry.path().is_dir() {
            true => found.extend(files(&entry.path())),
            false => found.push(entry.path()),
        }
    }
    found.sort();
    found
}

#[cfg(unix)]
#[test]
fn the_name_of_a_folder_is_one_word_of_the_next_command() {
    crate::support::needs_released_catalogue!();
    let work = Work::new();
    for name in ["a;touch own", "a'b $(touch own)", "a\n# own"] {
        let made = work.make(&["app", name, "--api", "--database", "none"], true);
        let step = made["next"][0].as_str().unwrap();
        let shell = Command::new("sh")
            .current_dir(&work.0)
            .args(["-c", &format!("{step} && ls kscript.json")])
            .output()
            .unwrap();
        assert!(shell.status.success(), "{shell:?}");
        assert!(!work.0.join("own").exists());
        let readme = fs::read_to_string(work.0.join(name).join("README.md")).unwrap();
        assert!(!readme.lines().any(|line| line == "# own"));
    }
}

#[test]
fn a_plain_seeder_says_which_library_it_needs() {
    let work = Work::new();
    let made = work.make(&["seeder", "books"], true);
    assert_eq!(made["missing"], serde_json::json!(["kscript/database"]));
}

/// The generated files run in tests/desktop_make.py of kscript-libraries, with
/// the real packages. This is what a project gets.
#[test]
fn windows_components_and_apps_are_generated() {
    let work = Work::new();
    let made = work.make(&["window", "Notes"], true);
    assert_eq!(made["missing"], serde_json::json!(["kscript/desktop"]));
    let made = work.make(&["component", "NoteCard", "--for", "window"], true);
    assert_eq!(made["files"][0], "_components/note-card.kscript");
    assert_eq!(made["missing"].as_array().unwrap().len(), 2);
    let source = fs::read_to_string(work.0.join("_components/note-card.kscript")).unwrap();
    assert!(source.contains("component NoteCard {") && source.contains("look ui =>"));
    let page = work.make(&["component", "Page", "--for", "page"], true);
    assert_eq!(page["missing"].as_array().unwrap().len(), 3);
    for (place, look) in [("terminal", "look terminal"), ("document", "look document")] {
        let name = format!("Card{place}");
        let made = work.make(&["component", &name, "--for", place], true);
        let file = made["files"][0].as_str().unwrap();
        assert!(
            fs::read_to_string(work.0.join(file))
                .unwrap()
                .contains(look)
        );
    }
    work.make(&["component", "Other", "--for", "watch"], false);
    work.make(&["model", "Other", "--for", "window"], false);
    // A template of the project is used here too.
    work.make(&["templates", "component-window"], true);
    fs::write(
        work.0.join("_templates/component-window.kscript"),
        "// {{name}}",
    )
    .unwrap();
    let args = ["component", "Mine", "--for", "window", "--dry-run"];
    let preview = work.make(&args, true);
    assert_eq!(preview["preview"]["_components/mine.kscript"], "// mine");
}

#[test]
fn a_desktop_app_starts_with_its_name() {
    let work = Work::new();
    let library = |source: &str| {
        let text = fs::read_to_string(crate::support::Catalogue::new().build()).unwrap();
        let mut data: Value = serde_json::from_str(&text).unwrap();
        data["files"]["kscript-desktop/kscript.json"] = serde_json::json!({
            "schemaVersion": 1, "name": "kscript/desktop", "kind": "library",
            "version": "1.0.0", "exports": {".": "src/index.kscript"},
        })
        .to_string()
        .into();
        data["files"]["kscript-desktop/src/index.kscript"] = source.into();
        fs::write(work.0.join("kscript-libraries-v1.json"), data.to_string()).unwrap();
    };
    let make = |dir: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&work.0)
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_CATALOG", work.0.join("kscript-libraries-v1.json"))
            .args(["make", "app", dir, "--desktop", "--json"])
            .output()
            .unwrap();
        (
            out.status.success(),
            serde_json::from_slice::<Value>(&out.stdout).unwrap(),
        )
    };
    // The windows came later than the package.
    library("export fn alert(text: string): string => text\n");
    let (made, report) = make("my-notes");
    assert!(!made && report["diagnostics"][0]["code"] == "KS_CATALOG");
    assert!(!work.0.join("my-notes").exists());
    library(
        "export struct Element { kind: string = \"\" }

export fn menu(title: string, items: list<Element>): Element => Element()
export fn item(label: string, onClick: fn(): any, keys: string = \"\", disabled: bool = false): Element => Element()
export fn text(value: string, size: int = 0, align: string = \"\"): Element => Element()
export fn button(label: string, onClick: fn(): any, primary: bool = false): Element => Element()
export fn column(children: list<Element>): Element => Element()
export fn window(title: string, state: any, view: function, width: int = 0, height: int = 0): any => state
",
    );
    let (made, report) = make("my-notes");
    assert!(made, "{report}");
    // A folder that holds something of your own is left as it is.
    let notes = work.0.join("mine/libraries/kscript-desktop/notes.txt");
    fs::create_dir_all(notes.parent().unwrap()).unwrap();
    fs::write(&notes, "mine").unwrap();
    let (made, report) = make("mine");
    assert!(!made && report["diagnostics"][0]["code"] == "KS_CREATE");
    assert_eq!(fs::read_to_string(&notes).unwrap(), "mine");
    assert!(!work.0.join("mine/kscript.json").exists());
    assert_eq!(fs::read_dir(notes.parent().unwrap()).unwrap().count(), 1);
    let manifest = fs::read_to_string(work.0.join("my-notes/kscript.json")).unwrap();
    let manifest: Value = serde_json::from_str(&manifest).unwrap();
    assert_eq!(manifest["app"]["name"], "My notes");
    assert_eq!(manifest["app"]["id"], "app.kscript.my-notes");
    let source = fs::read_to_string(work.0.join("my-notes/main.kscript")).unwrap();
    assert!(source.contains("\"My notes\""));
    // A name that no app may have.
    let (made, _) = make("2024");
    assert!(made);
    let manifest = fs::read_to_string(work.0.join("2024/kscript.json")).unwrap();
    assert!(manifest.contains("app.kscript.counter"));
}

#[test]
fn a_new_repository_takes_a_project_in_place() {
    let work = Work::new();
    let repo = work.0.join("repo");
    fs::create_dir_all(repo.join(".git")).unwrap();
    work.call(&repo, &["make", "app", "."], true);
    assert!(repo.join("main.kscript").is_file());
    let make = fs::read_to_string(repo.join("Makefile")).unwrap();
    let targets: Vec<_> = make.lines().filter_map(|l| l.strip_suffix(':')).collect();
    assert_eq!(targets, ["check", "test", "start"]);
    let advice = fs::read_to_string(repo.join(".vscode/extensions.json")).unwrap();
    let advice: Value = serde_json::from_str(&advice).unwrap();
    assert_eq!(advice["recommendations"][0], "orimovo.kscript-ide");
    // Work that is there already stays as it was.
    let used = work.0.join("used");
    fs::create_dir_all(used.join(".git")).unwrap();
    fs::write(used.join("notes.txt"), "mine").unwrap();
    let refused = work.call(&used, &["make", "app", "."], false);
    assert_eq!(refused["code"], "KS_CREATE", "{refused}");
    assert!(!used.join("main.kscript").exists());
}

#[test]
fn a_name_without_a_namespace_says_what_a_name_is() {
    let work = Work::new();
    fs::write(
        work.0.join("kscript.json"),
        r#"{"schemaVersion":1,"name":"shop"}"#,
    )
    .unwrap();
    fs::write(work.0.join("main.kscript"), "echo 1\n").unwrap();
    let found = work.call(&work.0, &["check", "main.kscript"], false);
    assert_eq!(found["code"], "KS_MANIFEST", "{found}");
    assert_eq!(found["key"], "/name", "{found}");
    assert!(found["help"].as_str().unwrap().contains("acme/shop"));
}
