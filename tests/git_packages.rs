//! `lib add`, `update`, `remove` and `repo` with packages from git. The
//! repositories are on this computer, behind a stand-in for `ssh`, so the
//! installed git runs as it would against a server.
#![cfg(all(unix, feature = "host", feature = "ide"))]
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct World(PathBuf);

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn put(path: PathBuf, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn git(folder: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(folder)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", folder)
        .args(["-c", "user.name=Ada", "-c", "user.email=ada@example.com"])
        .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?} {out:?}");
}

/// A manifest of a package. `needs` is its `dependencies`.
fn manifest(name: &str, version: &str, needs: Value) -> String {
    json!({"schemaVersion":1,"name":name,"kind":"library","version":version,
        "exports":{".":"src/index.kscript"},"dependencies":needs})
    .to_string()
}

impl World {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ks-git-{}-{next}", std::process::id());
        let world = Self(std::env::temp_dir().canonicalize().unwrap().join(name));
        put(world.0.join("app/kscript.json"), r#"{"schemaVersion":1}"#);
        fs::create_dir_all(world.0.join("home")).unwrap();
        put(
            world.0.join("ssh"),
            "[ \"$1\" = -G ] && exit 0\necho \"$*\" >> \"$0.log\"\nfor last; do :; done\neval \"exec $last\"\n",
        );
        world
    }

    fn url(&self, repository: &str) -> String {
        format!("ssh://git@example.test{}/{repository}", self.0.display())
    }

    /// Writes the files of a repository, commits them and tags the commit.
    fn publish(&self, repository: &str, files: &[(&str, &str)], tags: &[&str]) {
        let folder = self.0.join(repository);
        if !folder.exists() {
            fs::create_dir_all(&folder).unwrap();
            git(&folder, &["init", "--quiet"]);
        }
        for (file, text) in files {
            put(folder.join(file), text);
        }
        git(&folder, &["add", "-A"]);
        git(&folder, &["commit", "--quiet", "--allow-empty", "-m", "c"]);
        for tag in tags {
            git(&folder, &["tag", "-f", tag]);
        }
    }

    /// One version of a package, in `dir` of its repository.
    fn release(&self, repository: &str, dir: &str, name: &str, version: &str, needs: Value) {
        let at = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        let tag = format!("{at}v{version}");
        let source = format!("export fn made(): string => \"{name} {version}\"\n");
        self.publish(
            repository,
            &[
                (
                    &format!("{at}kscript.json"),
                    &manifest(name, version, needs),
                ),
                (&format!("{at}src/index.kscript"), &source),
            ],
            &[&tag],
        );
    }

    fn needs(&self, name: &str, repository: &str, range: &str) -> Value {
        json!({ name: {"shared": true, "git": self.url(repository), "version": range} })
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command
            .current_dir(self.0.join("app"))
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", self.0.join("home"))
            .env("HOME", self.0.join("home"))
            .env(
                "GIT_SSH_COMMAND",
                format!("sh {}", self.0.join("ssh").display()),
            )
            .args(args)
            .arg("--json");
        command
    }

    fn reply(&self, args: &[&str]) -> Value {
        let out = self.command(args).output().unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{args:?} {out:?}"))
    }

    fn ok(&self, args: &[&str]) -> Value {
        let mut reply = self.reply(args);
        assert_eq!(reply["diagnostics"], Value::Null, "{args:?} {reply}");
        reply["result"].take()
    }

    /// The first diagnostic of a command that changes nothing.
    fn refused(&self, args: &[&str], code: &str) -> Value {
        let before = self.state();
        let mut reply = self.reply(args);
        assert_eq!(reply["diagnostics"][0]["code"], code, "{args:?} {reply}");
        assert_eq!(self.state(), before, "{args:?}");
        reply["diagnostics"][0].take()
    }

    /// Every file of the project with its text.
    fn state(&self) -> Vec<(PathBuf, String)> {
        fn walk(dir: &Path, found: &mut Vec<(PathBuf, String)>) {
            for item in fs::read_dir(dir).unwrap() {
                let path = item.unwrap().path();
                match path.is_dir() {
                    true => walk(&path, found),
                    false => found.push((path.clone(), fs::read_to_string(&path).unwrap())),
                }
            }
        }
        let mut found = vec![];
        walk(&self.0.join("app"), &mut found);
        found.sort();
        found
    }

    fn manifest(&self) -> Value {
        let text = fs::read_to_string(self.0.join("app/kscript.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn line(&self, name: &str) -> Value {
        self.manifest()["dependencies"][name].clone()
    }

    fn prints(&self, name: &str, expected: &str) {
        let program = format!("import \"{name}\" as it\necho it.made()\n");
        put(self.0.join("app/main.kscript"), &program);
        self.ok(&["lock", "main.kscript"]);
        assert_eq!(self.ok(&["run", "main.kscript"])["output"], expected);
    }
}

#[test]
fn an_address_without_a_version_takes_the_newest_stable_tag() {
    let world = World::new();
    for version in ["1.0.0", "1.1.0", "2.0.0-rc.1"] {
        world.release("slugs", "", "acme/slugs", version, json!({}));
    }
    world.publish("slugs", &[("LICENSE", "Yours to use\n")], &["v1.2.0-none"]);
    let url = world.url("slugs");
    let reply = world.ok(&["lib", "add", &url]);
    assert_eq!(reply["version"], "1.1.0", "{reply}");
    let line = world.line("acme/slugs");
    assert_eq!(line["git"], url.as_str());
    let fields: Vec<_> = line.as_object().unwrap().keys().collect();
    assert_eq!(fields, ["commit", "git", "sha256", "version"]);
    world.prints("acme/slugs", "acme/slugs 1.1.0");

    // A version, a series and a candidate that is named.
    for (version, expected) in [("1.0.0", "1.0.0"), ("v2.0.0-rc.1", "2.0.0-rc.1")] {
        let spec = format!("{url}@{version}");
        assert_eq!(world.ok(&["lib", "add", &spec])["version"], expected);
    }
    for missing in ["@3", "@main", "@v9.9.9"] {
        world.refused(
            &["lib", "add", &format!("{url}{missing}")],
            "KS_PACKAGE_VERSION",
        );
    }
}

#[test]
fn a_repository_with_several_packages_names_each_by_its_folder() {
    let world = World::new();
    world.release("tools", "slugs", "acme/slugs", "1.0.0", json!({}));
    world.release("tools", "text", "acme/text", "1.0.0", json!({}));
    world.release("tools", "text", "acme/text", "1.2.0", json!({}));
    let url = world.url("tools");
    let error = world.refused(&["lib", "add", &url], "KS_PACKAGE_VERSION");
    assert_eq!(error["packages"], json!(["slugs", "text"]));
    let added = world.ok(&["lib", "add", &format!("{url}#text")]);
    assert_eq!(added["version"], "1.2.0");
    assert_eq!(world.line("acme/text")["dir"], "text");
    let added = world.ok(&["lib", "add", &format!("{url}@slugs/v1.0.0")]);
    assert_eq!(added["package"], "acme/slugs");
    world.prints("acme/slugs", "acme/slugs 1.0.0");
}

#[test]
fn what_a_package_needs_comes_with_it_or_nothing_does() {
    let world = World::new();
    world.release("core", "", "acme/core", "1.0.0", json!({}));
    world.release("core", "", "acme/core", "1.5.0", json!({}));
    world.release("core", "", "acme/core", "2.0.0", json!({}));
    let core = world.needs("acme/core", "core", "^1.0.0");
    world.release("text", "", "acme/text", "1.0.0", core);
    let text = world.needs("acme/text", "text", "^1.0.0");
    world.release("page", "", "acme/page", "1.0.0", text);
    let reply = world.ok(&["lib", "add", &world.url("page")]);
    let installed: Vec<_> = reply["installed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| (item["package"].clone(), item["version"].clone()))
        .collect();
    let expected = [
        ("acme/core", "1.5.0"),
        ("acme/page", "1.0.0"),
        ("acme/text", "1.0.0"),
    ]
    .map(|(a, b)| (json!(a), json!(b)));
    assert_eq!(installed, expected);
    world.prints("acme/page", "acme/page 1.0.0");

    // A range that the version of the project does not meet.
    let newer = world.needs("acme/core", "core", "^2.0.0");
    world.release("report", "", "acme/report", "1.0.0", newer);
    let error = world.refused(&["lib", "add", &world.url("report")], "KS_PACKAGE_CONFLICT");
    assert_eq!(error["package"], "acme/core");
    assert_eq!(error["chain"], json!(["acme/report"]));
}

#[test]
fn a_graph_that_does_not_fit_changes_nothing() {
    let world = World::new();
    world.release("core", "", "acme/core", "1.0.0", json!({}));
    world.release("core", "", "acme/core", "2.0.0", json!({}));
    let add =
        |repository: &str, code: &str| world.refused(&["lib", "add", &world.url(repository)], code);

    // Two that ask for versions that no one version meets.
    let old = world.needs("acme/core", "core", "^1.0.0");
    world.release("old", "", "acme/old", "1.0.0", old);
    let mut both = world.needs("acme/core", "core", "^2.0.0");
    both["acme/old"] = world.needs("acme/old", "old", "^1")["acme/old"].clone();
    world.release("both", "", "acme/both", "1.0.0", both);
    let error = add("both", "KS_PACKAGE_VERSION");
    assert_eq!(error["ranges"].as_array().unwrap().len(), 2, "{error}");

    // Each needs the other.
    world.release("a", "", "acme/a", "1.0.0", world.needs("acme/b", "b", "^1"));
    world.release("b", "", "acme/b", "1.0.0", world.needs("acme/a", "a", "^1"));
    let error = add("a", "KS_IMPORT_CYCLE");
    assert_eq!(error["chain"], json!(["acme/a", "acme/b", "acme/a"]));

    // One name from two places.
    world.release("copy", "", "acme/core", "1.0.0", json!({}));
    let mut two = world.needs("acme/core", "copy", "^1");
    two["acme/old"] = world.needs("acme/old", "old", "^1")["acme/old"].clone();
    world.release("two", "", "acme/two", "1.0.0", two);
    add("two", "KS_PACKAGE_CONFLICT");

    // Ours stay ours.
    world.release("ours", "", "kscript/extra", "1.0.0", json!({}));
    add("ours", "KS_PACKAGE_VERSION");

    // One that needs a newer KScript, also below the one that was asked for.
    let mut later: Value =
        serde_json::from_str(&manifest("acme/later", "1.0.0", json!({}))).unwrap();
    later["kscript"] = json!(">=999.0.0");
    world.publish(
        "later",
        &[
            ("kscript.json", &later.to_string()),
            ("src/index.kscript", "export fn made(): int => 1\n"),
        ],
        &["v1.0.0"],
    );
    let top = world.needs("acme/later", "later", "^1");
    world.release("top", "", "acme/top", "1.0.0", top);
    let error = add("top", "KS_PACKAGE_VERSION");
    assert_eq!(error["required"], ">=999.0.0");

    // One that does not compile.
    world.publish(
        "broken",
        &[
            ("kscript.json", &manifest("acme/broken", "1.0.0", json!({}))),
            ("src/index.kscript", "export fn made(): int => \"no\"\n"),
        ],
        &["v1.0.0"],
    );
    add("broken", "KS_TYPE");
    assert!(!world.0.join("app/libraries").exists());
}

#[test]
fn a_listed_repository_is_reached_by_the_names_of_its_packages() {
    let world = World::new();
    world.release("tools", "slugs", "acme/slugs", "1.0.0", json!({}));
    world.release("tools", "text", "acme/text", "1.0.0", json!({}));
    let tools = world.url("tools");
    // Without a list, the address is needed.
    world.refused(&["lib", "add", "acme/slugs"], "KS_PACKAGE_VERSION");
    world.ok(&["lib", "repo", "add", &tools]);
    assert_eq!(world.manifest()["repositories"], json!([tools]));
    assert_eq!(
        world.ok(&["lib", "repo", "list"])["repositories"],
        json!([tools])
    );
    // A list that comes with a project names no server.
    let error = world.refused(&["lib", "add", "acme/slugs"], "KS_GRANT");
    let allow = format!("kscript lib repo add {tools} --global");
    assert!(error["help"].as_str().unwrap().ends_with(&allow), "{error}");
    world.ok(&["lib", "repo", "add", &tools, "--global"]);
    let added = world.ok(&["lib", "add", "acme/slugs"]);
    assert_eq!(added["git"], tools.as_str());
    world.prints("acme/slugs", "acme/slugs 1.0.0");

    // A repository of this computer counts too, and two with one name do not.
    world.release("other", "", "acme/text", "3.0.0", json!({}));
    world.ok(&["lib", "repo", "add", &world.url("other"), "--global"]);
    let error = world.refused(&["lib", "add", "acme/text"], "KS_PACKAGE_CONFLICT");
    assert_eq!(error["addresses"].as_array().unwrap().len(), 2, "{error}");
    world.ok(&["lib", "repo", "remove", &world.url("other"), "--global"]);
    assert_eq!(world.ok(&["lib", "add", "acme/text"])["version"], "1.0.0");

    // One that cannot be read stops the search.
    world.ok(&["lib", "remove", "acme/text"]);
    world.release("gone", "", "acme/gone", "1.0.0", json!({}));
    world.ok(&["lib", "repo", "add", &world.url("gone")]);
    fs::remove_dir_all(world.0.join("gone")).unwrap();
    world.refused(&["lib", "add", "acme/text"], "KS_PACKAGE_VERSION");
    world.ok(&["lib", "repo", "remove", &world.url("gone")]);
    world.refused(
        &["lib", "repo", "remove", &world.url("gone")],
        "KS_PACKAGE_VERSION",
    );
    world.ok(&["lib", "repo", "remove", &tools]);
    assert!(world.manifest().get("repositories").is_none());
}

#[test]
fn an_update_moves_a_line_without_rights_and_restores_a_folder() {
    let world = World::new();
    world.release("slugs", "", "acme/slugs", "1.0.0", json!({}));
    let url = world.url("slugs");
    world.ok(&["lib", "add", &url]);
    let first = world.line("acme/slugs");
    assert_eq!(world.ok(&["lib", "why", "acme/slugs"])["version"], "1.0.0");

    // The server was remembered when the address was typed. Without the list,
    // the address of a line is not one that you named.
    world.ok(&["lib", "repo", "remove", &url, "--global"]);
    let error = world.refused(&["lib", "update"], "KS_GRANT");
    assert_eq!(error["package"], "acme/slugs");
    world.ok(&["lib", "repo", "add", &url, "--global"]);

    // The folder went: the pinned commit comes back, not a newer one.
    world.release("slugs", "", "acme/slugs", "1.1.0", json!({}));
    fs::remove_dir_all(world.0.join("app/libraries")).unwrap();
    let reply = world.ok(&["lib", "update"]);
    assert_eq!(reply["added"][0]["version"], "1.0.0", "{reply}");
    assert_eq!(world.line("acme/slugs"), first);

    let dry = world.ok(&["lib", "update", "--dry-run"]);
    assert_eq!(dry["updated"][0]["to"], "1.1.0", "{dry}");
    assert_eq!(world.line("acme/slugs"), first);
    let reply = world.ok(&["lib", "update"]);
    assert_eq!(reply["updated"][0]["to"], "1.1.0", "{reply}");
    world.prints("acme/slugs", "acme/slugs 1.1.0");

    // A line with a right stays, and a changed folder too.
    world.release("slugs", "", "acme/slugs", "1.2.0", json!({}));
    let mut data = world.manifest();
    data["dependencies"]["acme/slugs"]["host"] = json!(["env:KEY"]);
    put(world.0.join("app/kscript.json"), &data.to_string());
    world.ok(&["lib", "get"]);
    let reply = world.ok(&["lib", "update"]);
    assert_eq!(reply["kept"][0]["reason"], "right", "{reply}");
    world.refused(&["lib", "update", "acme/slugs"], "KS_PACKAGE_CONFLICT");
    world.refused(&["lib", "add", &url], "KS_PACKAGE_CONFLICT");

    world.ok(&["lib", "remove", "acme/slugs"]);
    assert!(!world.0.join("app/libraries/acme.slugs").exists());
}

#[test]
fn a_clone_without_libraries_gets_the_locked_commit_from_a_server_it_accepted() {
    let world = World::new();
    world.release("slugs", "", "acme/slugs", "1.0.0", json!({}));
    let url = world.url("slugs");
    world.ok(&["lib", "add", &url]);
    let manifest = world.0.join("app/kscript.json");
    let text = fs::read_to_string(&manifest).unwrap();
    let text = text.replacen('{', "{\n  \"commitLibraries\": false,", 1);
    fs::write(&manifest, &text).unwrap();
    let folder = world.0.join("app/libraries/acme.slugs");
    // A newer version appears, which a restore does not take.
    world.release("slugs", "", "acme/slugs", "2.0.0", json!({}));
    fs::remove_dir_all(&folder).unwrap();
    world.ok(&["lib", "get"]);
    let source = fs::read_to_string(folder.join("src/index.kscript")).unwrap();
    assert!(source.contains("acme/slugs 1.0.0"), "{source}");
    assert_eq!(fs::read_to_string(&manifest).unwrap(), text);
    let ignored = fs::read_to_string(world.0.join("app/libraries/.gitignore")).unwrap();
    assert!(ignored.contains("/acme.slugs/"), "{ignored}");

    // Another computer, which never accepted this server.
    fs::remove_dir_all(&folder).unwrap();
    fs::remove_dir_all(world.0.join("home")).unwrap();
    fs::create_dir_all(world.0.join("home")).unwrap();
    let log = world.0.join("ssh.log");
    fs::remove_file(&log).unwrap();
    let out = world.command(&["lib", "get"]).output().unwrap();
    assert!(!out.status.success(), "{out:?}");
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(reply["diagnostics"][0]["code"], "KS_GRANT", "{reply}");
    assert!(!log.exists(), "the server was contacted");
    assert!(!folder.exists());
}

#[test]
fn a_tag_that_moved_and_a_link_in_a_package_are_refused() {
    let world = World::new();
    world.release("slugs", "", "acme/slugs", "1.0.0", json!({}));
    let url = world.url("slugs");
    world.ok(&["lib", "add", &url]);
    world.publish(
        "slugs",
        &[(
            "src/index.kscript",
            "export fn made(): string => \"other\"\n",
        )],
        &["v1.0.0"],
    );
    world.refused(&["lib", "add", &url], "KS_LOCK_DRIFT");

    let linked = world.0.join("linked");
    world.release("linked", "", "acme/linked", "1.0.0", json!({}));
    fs::remove_file(linked.join("src/index.kscript")).unwrap();
    std::os::unix::fs::symlink("/etc/hostname", linked.join("src/index.kscript")).unwrap();
    world.publish("linked", &[], &["v1.0.0"]);
    let error = world.refused(&["lib", "add", &world.url("linked")], "KS_PACKAGE_VERSION");
    assert_eq!(error["file"], "src/index.kscript");

    // Only https and ssh reach git, and no password is taken.
    for address in [
        format!("file://{}", linked.display()),
        "https://token@example.test/acme/slugs".to_owned(),
    ] {
        let error = world.refused(&["lib", "add", &address], "KS_USAGE");
        assert!(!error.to_string().contains("token"), "{error}");
    }
}

#[test]
fn a_project_that_another_command_changes_is_left_alone() {
    let world = World::new();
    world.release("slugs", "", "acme/slugs", "1.0.0", json!({}));
    let work = world.0.join("app/libraries/.change");
    fs::create_dir_all(&work).unwrap();
    let held = fs::File::create(work.join("lock")).unwrap();
    held.lock().unwrap();
    world.refused(&["lib", "add", &world.url("slugs")], "KS_PACKAGE_CONFLICT");
}

#[test]
fn ssh_asks_nothing_and_lends_nothing_also_with_a_command_of_your_own() {
    let world = World::new();
    world.release("slugs", "", "acme/slugs", "1.0.0", json!({}));
    let told = || {
        let log = world.0.join("ssh.log");
        let said = fs::read_to_string(&log).unwrap();
        fs::remove_file(log).unwrap();
        for option in [
            "BatchMode=yes",
            "ForwardAgent=no",
            "ClearAllForwardings=yes",
        ] {
            assert!(said.contains(option), "{said}");
        }
        assert!(said.lines().all(|line| line.contains(" -a ")), "{said}");
    };
    world.ok(&["lib", "add", &world.url("slugs")]);
    told();
    world.ok(&["lib", "repo", "add", &world.url("slugs"), "--global"]);
    fs::remove_file(world.0.join("ssh.log")).unwrap();
    // The same from a setting of git, without the variable.
    let command = format!("sh {} -A", world.0.join("ssh").display());
    put(
        world.0.join("home/.gitconfig"),
        &format!("[core]\n\tsshCommand = {command}\n"),
    );
    let out = world
        .command(&["lib", "update"])
        .env_remove("GIT_SSH_COMMAND")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    told();
}

/// A dependency on another server is refused before anything goes there.
#[test]
fn a_package_cannot_send_you_to_a_server_you_did_not_name() {
    let world = World::new();
    world.release("core", "", "acme/core", "1.0.0", json!({}));
    let other = world.url("core").replace("example.test", "other.test");
    let needs = json!({"acme/core": {"shared": true, "git": other, "version": "^1"}});
    world.release("top", "", "acme/top", "1.0.0", needs);
    let error = world.refused(&["lib", "add", &world.url("top")], "KS_GRANT");
    assert_eq!(error["package"], "acme/top");
    let allow = format!("kscript lib repo add {other} --global");
    assert!(error["help"].as_str().unwrap().ends_with(&allow), "{error}");
    let log = fs::read_to_string(world.0.join("ssh.log")).unwrap();
    assert!(!log.contains("other.test"), "{log}");
    world.ok(&["lib", "repo", "add", &other, "--global"]);
    world.ok(&["lib", "add", &world.url("top")]);
    world.prints("acme/top", "acme/top 1.0.0");
}

/// Two servers over https, each in front of git's own, which ask for a
/// sign-in under `/need/` and send `/redir/` to the other one. Every request
/// is logged with what it brought.
const SERVERS: &str = r#"
import http.server, os, ssl, subprocess, sys, threading
cert, key, root, log = sys.argv[1:]

def serve(name, others):
    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def answer(self, status, headers, body=b""):
            self.send_response(status)
            for field, value in headers:
                self.send_header(field, value)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def handle_git(self):
            auth = self.headers.get("Authorization", "")
            mark = self.headers.get("X-Global", "")
            with open(log, "a") as out:
                out.write(f"{name} {self.path} auth={auth} mark={mark}\n")
            size = int(self.headers.get("Content-Length") or 0)
            body = self.rfile.read(size)
            if self.path.startswith("/redir/"):
                to = others[0] + self.path[len("/redir"):]
                return self.answer(302, [("Location", to)])
            path = self.path
            if path.startswith("/need/"):
                if not auth:
                    return self.answer(401, [("WWW-Authenticate", 'Basic realm="x"')])
                path = path[len("/need"):]
            path, _, query = path.partition("?")
            env = dict(os.environ, GIT_PROJECT_ROOT=root, GIT_HTTP_EXPORT_ALL="1",
                       PATH_INFO=path, QUERY_STRING=query, REQUEST_METHOD=self.command,
                       CONTENT_TYPE=self.headers.get("Content-Type", ""),
                       CONTENT_LENGTH=str(size),
                       HTTP_CONTENT_ENCODING=self.headers.get("Content-Encoding", ""),
                       GIT_PROTOCOL=self.headers.get("Git-Protocol", ""),
                       GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="safe.directory",
                       GIT_CONFIG_VALUE_0="*")
            reply = subprocess.run(["git", "http-backend"], input=body, env=env,
                                   stdout=subprocess.PIPE).stdout
            head, _, rest = reply.partition(b"\r\n\r\n")
            status, headers = 200, []
            for line in head.decode().split("\r\n"):
                field, _, value = line.partition(": ")
                if field == "Status":
                    status = int(value.split()[0])
                else:
                    headers.append((field, value))
            self.answer(status, headers, rest)

        do_GET = handle_git
        do_POST = handle_git

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(cert, key)
    server.socket = context.wrap_socket(server.socket, server_side=True)
    threading.Thread(target=server.serve_forever).start()
    return server.server_address[1]

other = f"https://localhost:{serve('OTHER', [])}"
named = f"https://127.0.0.1:{serve('NAMED', [other])}"
print(named, other, flush=True)
"#;

struct Servers {
    child: std::process::Child,
    named: String,
    other: String,
}

impl Drop for Servers {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The servers over the repositories of `world`, and a person with a sign-in
/// that git would give to anybody who asks.
fn servers(world: &World) -> Servers {
    use std::io::BufRead;
    let at = |file: &str| world.0.join(file).display().to_string();
    let made = Command::new("openssl")
        .args([
            "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2",
        ])
        .args(["-subj", "/CN=localhost"])
        .args(["-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1"])
        .args(["-keyout", &at("key.pem"), "-out", &at("cert.pem")])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    put(
        world.0.join("home/.gitconfig"),
        "[credential]\n\thelper =\n\thelper = \"!f() { echo username=u; echo password=made-up; }; f\"\n\
         [http]\n\textraHeader = X-Global: made-up\n",
    );
    put(world.0.join("servers.py"), SERVERS);
    let mut child = Command::new("python3")
        .args(["-I", &at("servers.py"), &at("cert.pem"), &at("key.pem")])
        .args([world.0.display().to_string(), at("requests.log")])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let mut words = line.split_whitespace().map(str::to_owned);
    let (named, other) = (words.next().unwrap(), words.next().unwrap());
    Servers {
        child,
        named,
        other,
    }
}

impl World {
    fn https(&self, args: &[&str]) -> Value {
        let out = self
            .command(args)
            .env("GIT_SSL_CAINFO", self.0.join("cert.pem"))
            .env_remove("HTTPS_PROXY")
            .env_remove("https_proxy")
            .env("NO_PROXY", "*")
            .env("no_proxy", "*")
            .output()
            .unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{args:?} {out:?}"))
    }

    fn requests(&self) -> String {
        fs::read_to_string(self.0.join("requests.log")).unwrap()
    }

    /// A refusal that changes nothing and asks the other server nothing.
    fn untouched(&self, args: &[&str], code: &str) {
        let before = self.state();
        let reply = self.https(args);
        assert_eq!(reply["diagnostics"][0]["code"], code, "{args:?} {reply}");
        assert_eq!(self.state(), before, "{args:?}");
        let log = self.requests();
        assert!(!log.contains("OTHER "), "{args:?} {log}");
    }
}

#[test]
fn a_server_that_you_did_not_name_hears_nothing() {
    let world = World::new();
    let servers = servers(&world);
    let (named, other) = (&servers.named, &servers.other);
    let needs = || {
        let at = format!("{other}/need/base");
        json!({"acme/base": {"shared": true, "git": at, "version": "^1"}})
    };
    world.release("base", "", "acme/base", "1.0.0", json!({}));
    world.release("top", "", "acme/top", "1.0.0", needs());
    world.release("later", "", "acme/later", "1.0.0", json!({}));
    world.release("bob", "", "bob/base", "1.0.0", json!({}));

    // The control: the sign-in goes to the server that was named.
    let later = format!("{named}/need/later");
    let reply = world.https(&["lib", "add", &later]);
    assert_eq!(reply["diagnostics"], Value::Null, "{reply}");
    let log = world.requests();
    assert!(
        log.contains("NAMED /need/later") && log.contains("auth=Basic"),
        "{log}"
    );

    // A dependency, of a new package and of a newer version.
    world.untouched(&["lib", "add", &format!("{named}/top")], "KS_GRANT");
    world.release("later", "", "acme/later", "1.1.0", needs());
    let reply = world.https(&["lib", "repo", "add", &later, "--global"]);
    assert_eq!(reply["diagnostics"], Value::Null, "{reply}");
    world.untouched(&["lib", "update"], "KS_GRANT");

    // A repository that the project lists.
    let mut data = world.manifest();
    data["repositories"] = json!([format!("{other}/need/bob")]);
    put(world.0.join("app/kscript.json"), &data.to_string());
    assert_eq!(world.https(&["lib", "get"])["diagnostics"], Value::Null);
    world.untouched(&["lib", "add", "bob/base"], "KS_GRANT");

    // A redirect, also when a setting of your own would follow it.
    let redirected = format!("{named}/redir/need/base");
    let mut settings = fs::read_to_string(world.0.join("home/.gitconfig")).unwrap();
    settings += &format!("[http \"{redirected}\"]\n\tfollowRedirects = true\n");
    put(world.0.join("home/.gitconfig"), &settings);
    world.untouched(&["lib", "add", &redirected], "KS_PACKAGE_VERSION");
    let log = world.requests();
    assert!(log.contains("NAMED /redir/need/base"), "{log}");
}

#[cfg(unix)]
#[test]
fn an_interrupted_command_leaves_no_git_and_no_folder() {
    let world = World::new();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let url = format!("https://127.0.0.1:{port}/acme/slugs");
    let temp = world.0.join("temp");
    fs::create_dir_all(&temp).unwrap();
    let mut child = world
        .command(&["lib", "add", &url])
        .env("TMPDIR", &temp)
        .env_remove("HTTPS_PROXY")
        .env_remove("https_proxy")
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    // git is connected, and waits for an answer that never comes.
    let connection = server.accept().unwrap();
    let stopped = Command::new("/bin/kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(stopped.success());
    assert_eq!(child.wait().unwrap().code(), Some(130));
    drop(connection);
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(fs::read_dir(&temp).unwrap().count(), 0);
    let running = Command::new("/bin/ps")
        .args(["-eo", "stat=,args="])
        .output()
        .unwrap();
    let running = String::from_utf8_lossy(&running.stdout);
    let left = running
        .lines()
        .filter(|line| line.contains(&url) && line.contains("git") && !line.starts_with('Z'));
    assert_eq!(left.count(), 0, "{running}");
}

/// github.com needs no naming: for a line without `git`, one that says it, and
/// what a package needs.
#[test]
fn github_is_asked_without_being_named_and_nobody_like_it() {
    let world = World::new();
    world.release("slugs", "", "acme/slugs", "1.0.0", json!({}));
    // What git would be asked over ssh, answered from this computer.
    let at = |host: &str| format!("ssh://git@{host}{}/slugs", world.0.display());
    let needs = |url: String| json!({"acme/slugs": {"shared": true, "git": url, "version": "^1"}});
    world.release("top", "", "acme/top", "1.0.0", needs(at("github.com")));
    world.release(
        "near",
        "",
        "acme/near",
        "1.0.0",
        needs(at("www.github.com")),
    );
    let error = world.refused(&["lib", "add", &world.url("near")], "KS_GRANT");
    assert_eq!(error["package"], "acme/near");
    world.ok(&["lib", "add", &world.url("top")]);
    // The line on github.com comes back, and moves, without a list.
    fs::remove_dir_all(world.0.join("app/libraries/acme.slugs")).unwrap();
    let reply = world.ok(&["lib", "update", "acme/slugs"]);
    assert_eq!(reply["added"][0]["package"], "acme/slugs", "{reply}");
    world.release("slugs", "", "acme/slugs", "1.1.0", json!({}));
    let reply = world.ok(&["lib", "update", "acme/slugs"]);
    assert_eq!(reply["updated"][0]["to"], "1.1.0", "{reply}");
    let log = fs::read_to_string(world.0.join("ssh.log")).unwrap();
    assert!(
        log.contains("git@github.com") && !log.contains("www."),
        "{log}"
    );
}

/// Runs a command with a terminal of its own and types at each question. On
/// a failure it says what the terminal showed.
const TYPING: &str = r#"
import os, pty, select, sys, time
pid, fd = pty.fork()
if pid == 0:
    os.execv(sys.argv[1], sys.argv[1:])
end, seen, asked = time.time() + 60, b"", 0
while time.time() < end:
    if select.select([fd], [], [], 1)[0]:
        try:
            more = os.read(fd, 4096)
        except OSError:
            break
        if not more:
            break
        seen += more
    if seen.count(b"Word: ") > asked:
        os.write(fd, b"typed\n")
        asked += 1
else:
    os.kill(pid, 9)
code = os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1])
if code:
    sys.stderr.write(repr(seen))
sys.exit(code)
"#;

/// A sign-in helper of your own that asks on the terminal still does.
#[cfg(unix)]
#[test]
fn a_helper_that_asks_on_the_terminal_is_answered() {
    let world = World::new();
    let servers = servers(&world);
    world.release("base", "", "acme/base", "1.0.0", json!({}));
    put(
        world.0.join("helper"),
        "#!/bin/sh\n[ \"$1\" = get ] || exit 0\nprintf 'Word: ' > /dev/tty\n\
         read word < /dev/tty\necho username=u\necho password=\"$word\"\n",
    );
    put(
        world.0.join("home/.gitconfig"),
        &format!(
            // The empty one drops the helpers of the machine, such as the
            // keychain that git has on macOS. git asks each of them to keep
            // what was typed, and that one waits without a real home.
            "[credential]\n\thelper =\n\thelper = \"!sh {}\"\n",
            world.0.join("helper").display()
        ),
    );
    put(world.0.join("typing.py"), TYPING);
    let url = format!("{}/need/base", servers.named);
    let began = std::time::Instant::now();
    let out = Command::new("python3")
        .current_dir(world.0.join("app"))
        .args(["-I", &world.0.join("typing.py").display().to_string()])
        .args([env!("CARGO_BIN_EXE_kscript"), "lib", "add", &url, "--json"])
        .env("KSCRIPT_HOME", world.0.join("home"))
        .env("HOME", world.0.join("home"))
        .env("GIT_SSL_CAINFO", world.0.join("cert.pem"))
        .env("NO_PROXY", "*")
        .env("no_proxy", "*")
        .env_remove("HTTPS_PROXY")
        .env_remove("https_proxy")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?} {}", world.requests());
    assert!(began.elapsed() < std::time::Duration::from_secs(60));
    assert!(world.requests().contains("auth=Basic"));
}

#[test]
fn an_address_that_you_type_is_remembered_once_the_add_succeeds() {
    let world = World::new();
    let listed = || world.ok(&["lib", "repo", "list", "--global"])["repositories"].clone();
    world.release("core", "", "acme/core", "1.0.0", json!({}));
    let other = world.url("core").replace("example.test", "other.test");
    let needs = json!({"acme/core": {"shared": true, "git": other, "version": "^1"}});
    world.release("top", "", "acme/top", "1.0.0", needs);
    let top = world.url("top");
    // Refused and failed commands leave the list as it is.
    world.refused(&["lib", "add", &top], "KS_GRANT");
    world.refused(
        &["lib", "add", &format!("{top}@9.0.0")],
        "KS_PACKAGE_VERSION",
    );
    assert_eq!(listed(), json!([]));
    // Only the typed one: not what a package needed or a project lists.
    world.release("plain", "", "acme/plain", "1.0.0", json!({}));
    let plain = world.url("plain");
    world.ok(&["lib", "repo", "add", &world.url("core")]);
    let reply = world.ok(&["lib", "add", &format!("{plain}@1.0.0")]);
    assert_eq!(reply["remembered"], plain.as_str(), "{reply}");
    assert_eq!(listed(), json!([plain]));
    // Its server is allowed now: a later command needs nothing and says nothing.
    world.release("plain", "", "acme/plain", "1.1.0", json!({}));
    let reply = world.ok(&["lib", "update", "acme/plain"]);
    assert_eq!(reply["updated"][0]["to"], "1.1.0", "{reply}");
    assert!(
        world
            .ok(&["lib", "add", &plain])
            .get("remembered")
            .is_none()
    );
    assert_eq!(listed(), json!([plain]));
    // A person reads it on one line.
    world.ok(&["lib", "repo", "remove", &plain, "--global"]);
    // Only a terminal gets the readable form.
    let out = Command::new("python3")
        .current_dir(world.0.join("app"))
        .args(["-I", "-c", "import pty, sys; pty.spawn(sys.argv[1:])"])
        .args([env!("CARGO_BIN_EXE_kscript"), "lib", "add", &plain])
        .env("KSCRIPT_HOME", world.0.join("home"))
        .env("HOME", world.0.join("home"))
        .env(
            "GIT_SSH_COMMAND",
            format!("sh {}", world.0.join("ssh").display()),
        )
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    let line = format!("kscript lib repo remove {plain} --global");
    assert!(said.lines().any(|l| l.ends_with(&line)), "{said} {out:?}");
}

/// The package is in the project when the list is written, so a list that
/// cannot be written is told, and the add has succeeded.
#[test]
fn a_list_that_cannot_be_written_leaves_the_add_done() {
    let world = World::new();
    world.release("slugs", "", "acme/slugs", "1.0.0", json!({}));
    let url = world.url("slugs");
    let done = |reply: Value| {
        assert_eq!(reply["notRemembered"], url.as_str(), "{reply}");
        assert!(reply.get("remembered").is_none(), "{reply}");
        assert_eq!(world.line("acme/slugs")["version"], "1.0.0");
    };
    // One with a comment, which a rewrite would lose.
    let commented = "// mine\n{\"schemaVersion\":1}\n";
    put(world.0.join("home/kscript.json"), commented);
    done(world.ok(&["lib", "add", &url]));
    let kept = fs::read_to_string(world.0.join("home/kscript.json")).unwrap();
    assert_eq!(kept, commented);
    // One in a place where nothing can be made.
    fs::remove_dir_all(world.0.join("home")).unwrap();
    put(world.0.join("home"), "a file");
    done(world.ok(&["lib", "add", &url]));
}

#[test]
fn a_change_of_the_computers_list_waits_for_another_one() {
    let world = World::new();
    world.release("slugs", "", "acme/slugs", "1.0.0", json!({}));
    let url = world.url("slugs");
    let held = fs::File::create(world.0.join("home/.repositories.lock")).unwrap();
    held.lock().unwrap();
    let mut child = world
        .command(&["lib", "repo", "add", &url, "--global"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));
    assert!(child.try_wait().unwrap().is_none());
    assert!(!world.0.join("home/kscript.json").exists());
    drop(held);
    assert!(child.wait().unwrap().success());
    let listed = world.ok(&["lib", "repo", "list", "--global"]);
    assert_eq!(listed["repositories"], json!([url]));
}

/// A Ctrl+C at a terminal reaches kscript and git at once, so git can end
/// before kscript has handled it. The command is still an interrupted one.
#[cfg(unix)]
#[test]
fn a_ctrl_c_at_the_terminal_ends_the_command_as_interrupted() {
    use std::os::unix::process::CommandExt;
    let world = World::new();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let url = format!("https://127.0.0.1:{port}/acme/slugs");
    for round in 0..20 {
        let mut child = world
            .command(&["lib", "add", &url])
            .env_remove("HTTPS_PROXY")
            .env_remove("https_proxy")
            .stdout(std::process::Stdio::null())
            .process_group(0)
            .spawn()
            .unwrap();
        let connection = server.accept().unwrap();
        // git gets it first, as it may: kscript has it a moment later.
        let parent = child.id().to_string();
        let listed = Command::new("/bin/ps")
            .args(["-A", "-o", "pid=,ppid="])
            .output()
            .unwrap();
        let git = String::from_utf8(listed.stdout)
            .unwrap()
            .lines()
            .filter_map(|line| line.trim().split_once(' '))
            .find(|(_, of)| of.trim() == parent)
            .map(|(id, _)| id.to_owned())
            .expect("git runs");
        let signal = |id: &str| {
            Command::new("/bin/kill")
                .args(["-INT", id])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
        };
        signal(&git);
        std::thread::sleep(std::time::Duration::from_millis(150));
        signal(&parent);
        let status = child.wait().unwrap();
        assert_eq!(status.code(), Some(130), "round {round}: {status:?}");
        drop(connection);
    }
}
