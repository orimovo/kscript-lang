//! `kscript serve --migrate` applies the waiting migrations before anything
//! listens, with the service that the person names. It is off without the word,
//! and a migration that fails leaves no server behind.
#![cfg(all(unix, feature = "ide"))]

use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader},
    net::{TcpListener, TcpStream},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

// Writes down the variables of each start, and answers each frame with nothing.
const PROVIDER: &str = r#"#!/bin/sh
env >> "$0.seen"
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" 2>/dev/null >/dev/null
    printf '\004\000\000\000\000\000\000\000'
done
"#;

const WORKS: &str = "export fn command(words: list<string>): map {\n    hostService([\"sql.query\"])\n    \
                     return {text: \"Ran {words[0]}\"}\n}\n";
const FAILS: &str =
    "export fn command(words: list<string>): map {\n    throw Broken \"no {words[0]}\"\n}\n";

struct Project(PathBuf);

impl Project {
    fn new(name: &str, command: &str) -> Self {
        Self::locked(name, command, &[&[], &["--env", "dev"], &["--env", "prod"]])
    }

    fn locked(name: &str, command: &str, environments: &[&[&str]]) -> Self {
        let root =
            std::env::temp_dir().join(format!("kscript-serve-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("tool")).unwrap();
        fs::create_dir_all(root.join("database/library")).unwrap();
        fs::create_dir_all(root.join("database/migrations")).unwrap();
        let project = Self(root.canonicalize().unwrap());
        // A `kscript/` package gets the service only when it is a reviewed one,
        // so another package has the command that the database package has.
        let manifest = json!({"schemaVersion": 1, "dependencies": {
            "acme/tool": {"path": "tool", "host": ["service"]},
            "acme/web": {"path": "web", "host": ["listen"]},
            "kscript/database": {"path": "database/library"}}});
        project.put("kscript.json", &manifest.to_string());
        let empty = json!({"schemaVersion": 1, "kind": "library", "name": "kscript/database",
            "version": "1.0.0", "exports": {".": "index.kscript"}});
        project.put("database/library/kscript.json", &empty.to_string());
        project.put(
            "database/library/index.kscript",
            "export fn used(): bool => true\n",
        );
        let tool = json!({"schemaVersion": 1, "kind": "library", "name": "acme/tool",
            "version": "1.0.0", "exports": {".": "index.kscript"},
            "commands": {"db": {"program": "command"}}});
        project.put("tool/kscript.json", &tool.to_string());
        project.put("tool/index.kscript", command);
        project.put("database/migrations/0001.kscript", "");
        fs::create_dir_all(project.0.join("web")).unwrap();
        let web = json!({"schemaVersion": 1, "kind": "library", "name": "acme/web",
            "version": "1.0.0", "exports": {".": "index.kscript"}});
        project.put("web/kscript.json", &web.to_string());
        project.put(
            "web/index.kscript",
            "export fn next(): string => hostReceive(\"\\n\")\n\
             export fn reply(text: string): bool => hostSend(text)\n",
        );
        project.put(
            "main.kscript",
            "import \"acme/web\" as web\nlet line = web.next()\nweb.reply(line)\n",
        );
        project.put("provider", PROVIDER);
        project.put("kscript-services.json", r#"{"databaseEnv": "PROBE_URL"}"#);
        fs::set_permissions(
            project.0.join("provider"),
            fs::Permissions::from_mode(0o700),
        )
        .unwrap();
        // A Mac scans a new script before its first start, for seconds when
        // busy, and a call of a program waits five. So it starts once here.
        let warm = Command::new(project.0.join("provider"))
            .current_dir(&project.0)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(warm.status.success(), "{warm:?}");
        let _ = fs::remove_file(project.0.join("provider.seen"));
        for flags in environments {
            let locked = project
                .command(&[&["lock", "main.kscript"][..], flags].concat())
                .output()
                .unwrap();
            assert!(locked.status.success(), "{locked:?}");
        }
        project
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn command(&self, words: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command
            .args(words)
            .current_dir(&self.0)
            .env_remove("CI")
            .env_remove("KSCRIPT_ENV")
            .env("PROBE_URL", "of-the-shell")
            .stdin(Stdio::null());
        command
    }

    /// Serves until it listens, then gives what the provider saw.
    fn served(&self, flags: &[&str]) -> String {
        self.served_in(flags, &[])
    }

    fn served_in(&self, flags: &[&str], shell: &[(&str, &str)]) -> String {
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let listen = free.local_addr().unwrap().to_string();
        drop(free);
        let provider = self.0.join("provider");
        let mut server = self
            .command(&["serve", "main.kscript", "--listen", &listen])
            .args(["--service", provider.to_str().unwrap()])
            .args(flags)
            .envs(shell.iter().copied())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let listens = (0..3000).any(|_| {
            thread::sleep(Duration::from_millis(10));
            server.try_wait().unwrap().is_none() && TcpStream::connect(&listen).is_ok()
        });
        let _ = server.kill();
        let said: Vec<String> = BufReader::new(server.stderr.take().unwrap())
            .lines()
            .map_while(Result::ok)
            .collect();
        let output = server.wait_with_output().unwrap();
        assert!(listens, "{flags:?} {said:?} {output:?}");
        fs::read_to_string(self.0.join("provider.seen")).unwrap_or_default()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn only_the_word_applies_migrations_before_the_server_listens() {
    let project = Project::new("works", WORKS);
    assert_eq!(project.served(&[]), "", "nothing runs without the word");
    assert_ne!(project.served(&["--migrate"]), "");
}

// Fails unless the person said that the database may be on another machine.
const ASKS: &str = "export fn command(words: list<string>): map {\n    var said = false\n    \
                    for word in words { if word == \"--production\" { said = true } }\n    \
                    if not said { throw Remote \"say it\" }\n    hostService([\"sql.query\"])\n    \
                    return {text: \"Ran\"}\n}\n";

#[test]
fn a_production_server_migrates_with_what_the_person_says() {
    for environment in [&[][..], &["--env", "prod"], &["--env", "dev"]] {
        let project = Project::new("production", ASKS);
        let flags = [&["--migrate", "--production"][..], environment].concat();
        assert_ne!(project.served(&flags), "", "{flags:?}");
    }
    // What a container sets. `db` commands refuse it, so the migration gets
    // none of it, as with the local service.
    let project = Project::new("container", ASKS);
    let flags = ["--migrate", "--production"];
    assert_ne!(project.served_in(&flags, &[("KSCRIPT_ENV", "prod")]), "");
}

#[test]
fn the_provider_of_the_migration_gets_the_named_variables_only_with_the_flag() {
    let project = Project::new("variables", WORKS);
    let seen = |flags: &[&str]| {
        let _ = fs::remove_file(project.0.join("provider.seen"));
        project.served(flags).contains("PROBE_URL=of-the-shell\n")
    };
    assert!(!seen(&["--migrate"]));
    assert!(seen(&["--migrate", "--read-env", "PROBE_URL"]));
}

#[test]
fn a_migration_that_fails_leaves_no_server() {
    let project = Project::new("fails", FAILS);
    let provider = project.0.join("provider");
    let mut server = project.command(&["serve", "main.kscript", "--port", "0", "--migrate"]);
    server.args(["--service", provider.to_str().unwrap(), "--json"]);
    let mut server = server
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let ended = (0..3000).any(|_| {
        thread::sleep(Duration::from_millis(10));
        server.try_wait().unwrap().is_some()
    });
    let _ = server.kill();
    let output = server.wait_with_output().unwrap();
    assert!(ended && !output.status.success(), "{output:?}");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(said.contains("\"KS_"), "{output:?}");
}
