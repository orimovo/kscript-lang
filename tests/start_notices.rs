//! A service says once, when it listens, what would quietly not work: public
//! files below the --read folder, and a policy of the site that stops live
//! components. The tests look at the fields of those lines, not at their words.
#![cfg(feature = "host")]

use crate::live_components::VIEW;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

const ROUTES: &str = r#"export interface Files { prefix: string }
export fn files(rest: string): Files => {prefix: rest}
export fn autoFiles(): bool => false
"#;

const WEB: &str = r#"export fn accept(): string { return hostReceive("\r\n\r\n") }
"#;

const COUNTER: &str = r#"import "kscript/component" as component
import "kscript/view" as view
component Counter {
    n: int = 0
    action add() => {n: n + 1}
    ```html
<button on:click={add}>{n}</button>
    ```
}
"#;

/// Waits for one request and fails it, so that a line of the request follows
/// all that was said at the start.
const SERVES: &str = r#"import "kscript/routes" as routes
import "acme/web" as web
let asked = web.accept()
throw Done "over"
"#;

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-start-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let p = Self(root);
        let live = include_str!("support/stand_ins/live.kscript")
            .replace("\"./view.kscript\"", "\"kscript/view\"");
        let shared = json!({"kscript/view": {"shared": true}});
        for (package, source, dependencies) in [
            ("view", VIEW, json!({})),
            ("component", &live, shared),
            ("routes", ROUTES, json!({})),
            ("web", WEB, json!({})),
        ] {
            fs::create_dir_all(p.0.join(package).join("src")).unwrap();
            let owner = if package == "web" { "acme" } else { "kscript" };
            let manifest = json!({"schemaVersion": 1, "name": format!("{owner}/{package}"), "kind": "library",
                "version": "0.1.0", "exports": {".": "src/index.kscript"}, "dependencies": dependencies});
            p.put(&format!("{package}/kscript.json"), &manifest.to_string());
            p.put(&format!("{package}/src/index.kscript"), source);
        }
        for folder in ["public", "data"] {
            fs::create_dir_all(p.0.join(folder)).unwrap();
        }
        p.manifest(None);
        p
    }

    fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
    }

    fn manifest(&self, policy: Option<&str>) {
        let mut manifest = json!({"schemaVersion": 1, "main": "main.kscript", "dependencies": {
            "kscript/component": {"path": "component"}, "kscript/view": {"path": "view"},
            "kscript/routes": {"path": "routes"},
            "acme/web": {"path": "web", "host": ["listen"]}}});
        if let Some(policy) = policy {
            manifest["http"] = json!({"headers": {"content-security-policy": policy}});
        }
        self.put("kscript.json", &manifest.to_string());
    }

    fn kscript(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command.current_dir(&self.0).env_remove("KSCRIPT_ENV");
        command
    }

    fn done(&self, args: &[&str]) {
        let output = self.kscript().args(args).output().unwrap();
        let data: Value = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        assert!(output.status.success(), "{args:?} {data} {output:?}");
    }

    fn serve(&self, folders: &[&str]) -> Vec<String> {
        self.done(&["lock", "main.kscript"]);
        let mut command = self.kscript();
        command.args(["serve", "main.kscript", "--port", "0"]);
        said(command.args(folders).arg("--locked"))
    }
}

/// Everything a service writes before the line of its first request.
fn said(command: &mut Command) -> Vec<String> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = BufReader::new(child.stderr.take().unwrap());
    let (send, lines) = mpsc::channel();
    thread::spawn(move || {
        for line in stderr.lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    let line = || lines.recv_timeout(Duration::from_secs(10));
    let Ok(first) = line() else {
        let mut out = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut out)
            .unwrap();
        panic!("{out}");
    };
    let mut all = vec![first];
    let address = all[0].strip_prefix("LISTENING ").expect(&all[0]).to_owned();
    let mut stream = TcpStream::connect(&*address).unwrap();
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: local\r\n\r\n")
        .unwrap();
    let _ = stream.read_to_end(&mut Vec::new());
    loop {
        match line() {
            Ok(next) if next.contains(r#""logger":"http""#) => break,
            Ok(next) => all.push(next),
            Err(_) => panic!("{all:?}"),
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    all
}

/// The one line that has this field, if any.
fn line<'a>(said: &'a [String], field: &str) -> Option<&'a str> {
    let mut found = said.iter().filter(|line| line.contains(field));
    let first = found.next();
    assert_eq!(found.next(), None, "{said:?}");
    first.map(String::as_str)
}

#[test]
fn a_read_folder_that_holds_the_public_one_is_said() {
    let p = Project::new("read");
    p.put("main.kscript", SERVES);
    let said = p.serve(&["--read", ".", "--public", "public"]);
    let notice = line(&said, " public=").expect("a line about the public folder");
    // Windows can write the folder in front of them in two ways.
    let project = p.0.file_name().unwrap().to_str().unwrap();
    let public = format!("{project}{}public\" read=\"", std::path::MAIN_SEPARATOR);
    assert!(notice.contains(&public), "{notice}");
    assert!(notice.ends_with(&format!("{project}\"")), "{notice}");

    // Apart from each other, or only a part of the public folder.
    for folders in [
        &["--read", "data", "--public", "public"][..],
        &["--public", "public"],
        &["--read", "."],
    ] {
        let said = p.serve(folders);
        assert_eq!(line(&said, " public="), None, "{folders:?}");
    }

    // A program with a route for files sends them as before.
    let own = "fn shelf(): routes.Files => routes.files(\"a\")\n";
    p.put("main.kscript", &format!("{SERVES}{own}"));
    let said = p.serve(&["--read", ".", "--public", "public"]);
    assert_eq!(line(&said, " public="), None);
}

#[test]
fn a_site_policy_that_stops_live_components_is_said() {
    let p = Project::new("policy");
    p.put("main.kscript", &format!("{COUNTER}{SERVES}"));
    let fields = |policy: Option<&str>| {
        p.manifest(policy);
        let said = p.serve(&[]);
        line(&said, " script=").map(|line| line.split_once(" script=").unwrap().1.to_owned())
    };
    assert_eq!(fields(None), None);
    let own = "default-src 'none'; script-src 'self'; connect-src 'self'";
    assert_eq!(fields(Some(own)), None);
    assert_eq!(
        fields(Some("default-src 'none'")).as_deref(),
        Some("stops connect=stops")
    );
    assert_eq!(
        fields(Some("script-src https://cdn.example.com")).as_deref(),
        Some("may connect=allowed")
    );

    // Without a live component the policy stops nothing of ours.
    p.put("main.kscript", SERVES);
    assert_eq!(fields(Some("default-src 'none'")), None);
}

#[test]
fn a_built_program_says_both_when_it_serves() {
    let p = Project::new("built");
    p.manifest(Some("default-src 'none'; script-src 'self'"));
    p.put("main.kscript", &format!("{COUNTER}{SERVES}"));
    p.done(&["lock", "main.kscript"]);
    let exe = format!("app{}", std::env::consts::EXE_SUFFIX);
    p.done(&["build", "main.kscript", "--out", &exe, "--locked"]);
    let mut command = Command::new(p.0.join(&exe));
    command.current_dir(&p.0).args([
        "--listen",
        "127.0.0.1:0",
        "--serve",
        "--read",
        ".",
        "--public",
        "public",
    ]);
    let said = said(&mut command);
    assert!(line(&said, " public=").is_some(), "{said:?}");
    let notice = line(&said, " script=").expect("a line about the policy");
    assert!(notice.contains(" script=allowed connect=stops"), "{notice}");
}
