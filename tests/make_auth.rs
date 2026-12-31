//! `kscript make auth`: the pages come from the installed library catalogue, so
//! a small one stands in for it here. `tests/make_auth.py` of kscript-libraries
//! uses the real pages, on the VM and as a built program.
#![cfg(all(feature = "host", feature = "ide"))]

use crate::support::{Catalogue, Package};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const ROUTES: &str = r#"export interface State { path: string }
export fn block(): State => {path: ""}
export fn get(self: State, path: string): State => {path: path}
export fn matches(self: State): bool => true
export fn context(self: State): string => self.path
export fn handle(self: State, value: string): string => value
export fn finish(self: State): string => ""
"#;
const PAGES: &str = r#"import "kscript/auth" as auth
import "kscript/routes" as routes
import "./auth-views.kscript" as pages
fn home(ctx: string): string => pages.home(auth.name())
// make:api
fn token(ctx: string): string => "token"
// make:end
routes {
    get("/", home)
    // make:api
    get("/token", token)
    // make:end
}
"#;

struct Work(PathBuf);
impl Work {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("make-auth-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("site")).unwrap();
        let work = Self(dir.canonicalize().unwrap());
        work.catalogue(PAGES);
        work
    }

    fn catalogue(&self, pages: &str) {
        let package = |id: &str, source: &str| {
            Package::new(id, "0.1.0-rc.1").file("src/index.kscript", source)
        };
        let auth = package("kscript/auth", "export fn name(): string => \"Ada\"\n");
        let mut data = Catalogue::new()
            .add(auth)
            .add(package("kscript/routes", ROUTES))
            .document();
        for kind in ["password", "passkeys"] {
            let mut file = |name: &str, text: &str| {
                data["files"][format!("_starter/auth/{kind}/{name}")] = json!(text);
            };
            file("auth.kscript", pages);
            file(
                "auth-views.kscript",
                "export fn home(name: string): string => name\n",
            );
            file("auth.test.kscript", "fn testNothing() { assert(true) }\n");
        }
        data["files"]["_starter/auth/passkeys/public/passkey.js"] = json!("// script\n");
        fs::write(self.0.join("catalogue.json"), data.to_string()).unwrap();
    }

    fn put(&self, name: &str, text: &str) {
        let path = self.0.join("site").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Every file of the project with its text.
    fn files(&self) -> BTreeMap<PathBuf, String> {
        let mut found = BTreeMap::new();
        let mut folders = vec![self.0.join("site")];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    found.insert(path.clone(), String::new());
                    folders.push(path);
                } else {
                    found.insert(path.clone(), fs::read_to_string(path).unwrap());
                }
            }
        }
        found
    }

    fn run(&self, args: &[&str]) -> Result<Value, Value> {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(self.0.join("site"))
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", self.0.join("home"))
            .env("KSCRIPT_CATALOG", self.0.join("catalogue.json"))
            .args(args)
            .output()
            .unwrap();
        let mut data: Value = serde_json::from_slice(&output.stdout).unwrap();
        match output.status.success() {
            true => Ok(data["result"].take()),
            false => Err(data["diagnostics"][0].take()),
        }
    }

    /// The command is refused with this code, and nothing in the project moved.
    fn refused(&self, args: &[&str], code: &str) -> Value {
        let before = self.files();
        let told = self.run(&[&["make", "auth"], args].concat()).unwrap_err();
        assert_eq!(told["code"], code, "{args:?} {told}");
        assert_eq!(self.files(), before, "{args:?}");
        told
    }

    fn manifest(&self) -> Value {
        serde_json::from_str(&fs::read_to_string(self.0.join("site/kscript.json")).unwrap())
            .unwrap()
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_folder_of_your_own_where_a_library_goes_is_kept() {
    let work = Work::new("kept");
    work.put("kscript.json", "{\"schemaVersion\": 1}\n");
    work.put("libraries/kscript-auth/notes.txt", "mine");
    let told = work.refused(&["--add"], "KS_CREATE");
    let file = told["file"].as_str().unwrap();
    assert!(file.ends_with("kscript-auth"), "{told}");
}

#[test]
fn an_empty_project_gets_pages_packages_and_a_program() {
    for (flags, api) in [
        (&["make", "auth", "--passkeys"][..], false),
        (&["make", "auth", "--api"], true),
    ] {
        let work = Work::new(if api { "api" } else { "passkeys" });
        work.put("kscript.json", "{\"schemaVersion\": 1}\n");
        let before = work.files();
        let mut planned = work.run(&[flags, &["--dry-run"]].concat()).unwrap();
        assert_eq!(work.files(), before);
        // Without a yes it gives no right and adds no package.
        work.refused(&flags[2..], "KS_MAKE");
        let made = work.run(&[flags, &["--add"]].concat()).unwrap();
        planned["dryRun"] = json!(false);
        assert_eq!(planned, made);
        let manifest = work.manifest();
        assert_eq!(manifest["dependencies"]["kscript/auth"]["service"], true);
        assert_eq!(manifest["dependencies"]["kscript/routes"]["listen"], true);
        assert_eq!(manifest["environments"]["local"]["default"], true);
        assert_eq!(
            manifest["http"]["contentSecurityPolicy"].is_array(),
            !api,
            "{manifest}"
        );
        let pages = fs::read_to_string(work.0.join("site/auth.kscript")).unwrap();
        assert_eq!(pages.contains("/token"), api);
        assert!(!pages.contains("make:"));
        assert_eq!(work.0.join("site/public/passkey.js").exists(), !api);
        // The files of the packages are those of the catalogue, so a lock holds.
        work.run(&["lock", "main.kscript"]).unwrap();
        work.run(&["check", "main.kscript", "--locked"]).unwrap();
        // A second run finds its own files.
        work.refused(&flags[2..], "KS_CREATE");
    }
}

#[test]
fn a_project_keeps_its_values_and_its_program() {
    let work = Work::new("mine");
    work.put(
        "kscript.json",
        r#"{"schemaVersion": 1, "main": "site.kscript", "http": {"referrerPolicy": ["origin"]},
            "environments": {"dev": {"default": true}}}"#,
    );
    work.put("site.kscript", "echo \"Hello\"\n");
    let made = work.run(&["make", "auth", "--add"]).unwrap();
    assert_eq!(made["change"].as_array().unwrap().len(), 1, "{made}");
    assert_eq!(made["connect"]["file"], "site.kscript");
    let manifest = work.manifest();
    assert_eq!(manifest["http"]["referrerPolicy"], json!(["origin"]));
    assert_eq!(
        manifest["environments"],
        json!({"dev": {"default": true}, "local": {}})
    );
    // The line it shows connects the pages.
    let line = made["connect"]["line"].as_str().unwrap();
    work.put("site.kscript", &format!("echo \"Hello\"\n{line}\n"));
    work.run(&["lock", "site.kscript"]).unwrap();
}

#[test]
fn nothing_is_made_when_something_is_wrong() {
    let work = Work::new("refused");
    assert_eq!(
        work.run(&["make", "auth"]).unwrap_err()["code"],
        "KS_PROJECT"
    );
    work.put("kscript.json", "{\"schemaVersion\": 1}\n");
    for flags in [&["--force"][..], &["--api", "--api"], &["Shop"]] {
        work.refused(flags, "KS_USAGE");
    }
    for name in ["auth.kscript", "auth.test.kscript", "public/passkey.js"] {
        work.put(name, "mine");
        work.refused(&["--passkeys"], "KS_CREATE");
        work.refused(&["--passkeys", "--dry-run"], "KS_CREATE");
        fs::remove_file(work.0.join("site").join(name)).unwrap();
    }
    // A program that is not there yet cannot have the name of a page.
    for name in ["auth.kscript", "auth-views.kscript", "Auth.Test.kscript"] {
        let manifest = json!({"schemaVersion": 1, "main": name});
        work.put("kscript.json", &manifest.to_string());
        work.refused(&[], "KS_CREATE");
        work.refused(&["--dry-run"], "KS_CREATE");
    }
    work.put("kscript.json", "{\"schemaVersion\": 1}\n");
    // Pages that do not compile, here as with an old copy of a package.
    work.catalogue(&PAGES.replace("auth.name()", "auth.gone()"));
    work.refused(&["--add"], "KS_CALL");
    let data = fs::read_to_string(work.0.join("catalogue.json")).unwrap();
    let old = data.replace("_starter/auth/", "_starter/other/");
    fs::write(work.0.join("catalogue.json"), old).unwrap();
    work.refused(&[], "KS_CATALOG");
}

#[cfg(unix)]
#[test]
fn a_link_is_never_followed() {
    use std::os::unix::fs::symlink;
    let work = Work::new("links");
    work.put("kscript.json", "{\"schemaVersion\": 1}\n");
    let outside = work.0.join("outside");
    fs::create_dir(&outside).unwrap();
    for name in ["public", "libraries", "auth.kscript", "main.kscript"] {
        let link = work.0.join("site").join(name);
        symlink(&outside, &link).unwrap();
        let told = work.run(&["make", "auth", "--passkeys", "--add"]);
        if name == "main.kscript" {
            // A link is a program of the person's own: it stays, unread.
            assert!(told.unwrap()["connect"]["line"].is_string());
        } else {
            assert_eq!(told.unwrap_err()["code"], "KS_CREATE", "{name}");
            fs::remove_file(link).unwrap();
        }
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "{name}");
    }
}

// Advice that leads back to the same message is none, so it is followed here.
#[test]
fn the_commands_named_after_a_change_of_kscript_json_end_well() {
    let work = Work::new("changed");
    work.put("kscript.json", "{\"schemaVersion\": 1}\n");
    work.run(&["make", "auth", "--add"]).unwrap();
    work.run(&["lib", "get"]).unwrap();
    work.run(&["lock"]).unwrap();
    let mut manifest = work.manifest();
    manifest["http"]["origin"] = json!("https://shop.example");
    work.put("kscript.json", &manifest.to_string());
    let told = work.run(&["lock"]).unwrap_err();
    assert_eq!(told["code"], "KS_LOCK_DRIFT", "{told}");
    let help = told["help"].as_str().unwrap();
    let named: Vec<Vec<&str>> = help
        .split("kscript ")
        .skip(1)
        .map(|command| {
            let command = command.split(',').next().unwrap();
            command.split_whitespace().collect()
        })
        .collect();
    assert_eq!(named, [vec!["lib", "get"], vec!["lock"]], "{help}");
    for command in named {
        work.run(&command).unwrap();
    }
    work.run(&["check", "main.kscript", "--locked"]).unwrap();
}
