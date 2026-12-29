//! An application's own files share its rights. Package files never do.
#![cfg(feature = "host")]

use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const MANIFEST: &str = r#"{"schemaVersion":1,"dependencies":{"acme/net":{"path":"net","service":true},"acme/wrap":{"path":"wrap"}}}"#;
const PING: &str = "import \"acme/net\" as net\nexport fn name(): string => net.ping()\n";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let p = Self(root);
        p.put("app/kscript.json", MANIFEST);
        p.library(
            "app/net",
            "acme/net",
            "export fn ping(): string => \"net\"\n",
        );
        p.library(
            "app/wrap",
            "acme/wrap",
            "export fn call(f: function): any => f()\n",
        );
        p
    }

    fn library(&self, dir: &str, name: &str, source: &str) {
        self.put(
            &format!("{dir}/kscript.json"),
            &format!(
                r#"{{"schemaVersion":1,"kind":"library","name":"{name}","version":"1.0.0","exports":{{".":"src/index.kscript"}}}}"#
            ),
        );
        self.put(&format!("{dir}/src/index.kscript"), source);
    }

    fn put(&self, path: &str, source: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn run(&self, verb: &str) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(self.0.join("app"))
            .env_remove("KSCRIPT_ENV")
            .args([verb, "main.kscript"])
            .output()
            .unwrap();
        let data = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), data)
    }

    fn output(&self, main: &str) -> Value {
        self.put("app/main.kscript", main);
        // The project delegates the service, so it runs with a lock only.
        let (code, data) = self.run("lock");
        assert_eq!(code, Some(0), "{data}");
        let (code, data) = self.run("run");
        assert_eq!(code, Some(0), "{data}");
        data["result"]["output"].clone()
    }

    // Refused with this code because of a file ending like this. A refusal
    // inside a library stands at the import, and names that file beside it.
    fn reject(&self, main: &str, code: &str, file: &str) {
        self.put("app/main.kscript", main);
        let (status, data) = self.run("check");
        assert_ne!(status, Some(0), "{data}");
        // Without a lock that is said first, and then what is wrong.
        let found = data["diagnostics"].as_array().unwrap();
        let d = found
            .iter()
            .find(|d| d["code"] != "KS_LOCK_MISSING")
            .unwrap();
        assert_eq!(d["code"], code, "{data}");
        let within = &d["related"][0]["file"];
        if within.is_string() {
            assert!(d["file"].as_str().unwrap().ends_with("main.kscript"));
            assert_eq!(d["start"], 0, "{data}");
        }
        let found = within.as_str().or(d["file"].as_str()).unwrap_or_default();
        let found = found.replace('\\', "/");
        assert!(found.ends_with(file), "{data}");
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const MAIN: &str = "import \"./lib/a.kscript\" as a\necho a.name()\n";

#[test]
fn imported_application_files_share_the_applications_rights() {
    let p = Project::new("own");
    p.put(
        "app/lib/a.kscript",
        "import \"./deep/b.kscript\" as b\nexport fn name(): string => b.name()\n",
    );
    p.put(
        "app/lib/deep/b.kscript",
        "import \"../c.kscript\" as c\nexport fn name(): string => c.name()\n",
    );
    p.put("app/lib/c.kscript", PING);
    assert_eq!(p.output(MAIN), "net");
}

#[test]
fn a_dependency_without_the_delegation_stays_checked() {
    let p = Project::new("dependency");
    p.library("app/wrap", "acme/wrap", PING);
    p.put(
        "app/wrap/kscript.json",
        r#"{"schemaVersion":1,"kind":"library","name":"acme/wrap","version":"1.0.0","exports":{".":"src/index.kscript"},"dependencies":{"acme/net":{"shared":true}}}"#,
    );
    let main = "import \"acme/wrap\" as wrap\necho wrap.name()\n";
    p.reject(main, "KS_GRANT", "wrap/src/index.kscript");
    // Nor does a file the dependency imports from itself.
    p.put(
        "app/wrap/src/index.kscript",
        "import \"./inner.kscript\" as inner\nexport fn name(): string => inner.name()\n",
    );
    p.put("app/wrap/src/inner.kscript", PING);
    p.reject(main, "KS_GRANT", "wrap/src/inner.kscript");
}

#[test]
fn a_dependency_cannot_borrow_rights_through_an_application_function() {
    let p = Project::new("callback");
    p.put("app/lib/a.kscript", PING);
    p.reject(
        "import \"acme/wrap\" as wrap\nimport \"./lib/a.kscript\" as a\necho wrap.call(a.name)\n",
        "KS_GRANT",
        "wrap/src/index.kscript",
    );
}

#[test]
fn a_dependency_cannot_borrow_rights_through_a_contract() {
    let p = Project::new("contract");
    p.put("app/lib/a.kscript", PING);
    p.library(
        "app/wrap",
        "acme/wrap",
        "export interface Reader { fn read(): string }\nexport fn call(reader: Reader): string => reader->read()\n",
    );
    p.reject(
        "import \"acme/wrap\" as wrap\nimport \"./lib/a.kscript\" as a\nstruct Mine { fn read(): string => a.name() }\necho wrap.call(Mine())\n",
        "KS_GRANT",
        "wrap/src/index.kscript",
    );
}

/// A library with a method that the application writes in a block, as a job
/// has its handler. `work` calls it, `send` does not.
const TASKS: &str = r#"export struct Task { name: string }
export struct FieldType { name: string, nullable: bool, refinement: string?, default: any }
export fn block(name: string): Task => Task(name: name)
export fn field(self: Task, name: string, type: FieldType): Task => self
export fn requiredHandle(self: Task, item: Self): string => ""
export fn send(self: Task, item: Self): string => self.name
export fn work(self: Task, data: map): string => self->handle(data)
fn again(self: Task, data: map, left: int): string => left == 0 ? self->handle(data) : again(self, data, left - 1)
export fn deep(self: Task, data: map): string => again(self, data, 2)
export fn later(): any => fn(task: Task) => task->handle({n: 1})
"#;
const HANDLER: &str = "import \"acme/wrap\" as task\nimport \"./lib/a.kscript\" as a\ntask Ping { n: int\n fn handle(item: Ping): string => \"{a.name()} {item.n}\" }\n";

#[test]
fn a_program_that_only_sends_needs_no_right_for_the_handler() {
    let p = Project::new("handler");
    p.put("app/lib/a.kscript", PING);
    p.library("app/wrap", "acme/wrap", TASKS);
    assert_eq!(
        p.output(&format!("{HANDLER}echo Ping->send(n: 1)\n")),
        "Ping"
    );
    // The application calls its own handler in its own name.
    let own = format!("{HANDLER}echo Ping->handle({{n: 1}})\n");
    assert_eq!(p.output(&own), "net 1");
    // A library function that calls what it is given asks only once it is used.
    let calls = "export fn call(f: function): any => f()\n";
    p.library("app/wrap", "acme/wrap", &format!("{TASKS}{calls}"));
    let kept = format!("{HANDLER}let kept = fn() => a.name()\necho kept()\n");
    assert_eq!(p.output(&kept), "net");
    p.reject(
        &format!("{kept}echo task.call(kept)\n"),
        "KS_GRANT",
        "wrap/src/index.kscript",
    );
    // Also one of another file, but only when that file exports it.
    p.put(
        "app/lib/tasks.kscript",
        &HANDLER
            .replace("./lib/", "./")
            .replace("task Ping", "export task Ping"),
    );
    let other = "import \"./lib/tasks.kscript\" as tasks\necho tasks.Ping->handle({n: 2})\n";
    // As for every other method of the library, whose name the refusal has.
    p.reject(other, "KS_METHOD", "main.kscript");
    let other = format!("import \"acme/wrap\" as task\n{other}");
    assert_eq!(p.output(&other), "net 2");
}

/// Every way to the handler that goes through the library stays refused.
#[test]
fn a_library_never_calls_a_handler_with_rights_it_lacks() {
    let p = Project::new("handled");
    p.put("app/lib/a.kscript", PING);
    let library = |more: &str| p.library("app/wrap", "acme/wrap", &format!("{TASKS}{more}"));
    library("");
    for call in [
        "Ping->work({n: 1})",
        "Ping->deep({n: 1})",
        // A function value can be called from anywhere.
        "task.later()(Ping)",
        "[Ping]->map(fn(each: task.Task) => each->work({n: 1}))",
        "([1]->map(fn(n) => Ping->work({n: n})))->join(\"\")",
    ] {
        let main = format!("{HANDLER}echo {call}\n");
        p.reject(&main, "KS_GRANT", "wrap/src/index.kscript");
    }
    // Through a function of the application that nothing but a callback uses.
    let through =
        format!("{HANDLER}fn run(): string => Ping->work({{n: 1}})\nlet kept = run\necho kept()\n");
    p.reject(&through, "KS_GRANT", "wrap/src/index.kscript");
    // Through an add-on of the library, which may wrap the application's own call.
    library(
        "export modifier around<T> on fn(..): T => next()\nexport modifier before<T>(name: string) on fn(..): T { echo again(Task(name: name), {n: 1}, 0)\n return next() }\n",
    );
    let handler = HANDLER.replacen("as task", "as task { around, before }", 1);
    let around = |call: &str| format!("{handler}fn run(): string->{call}\necho run()\n");
    assert_eq!(
        p.output(&around("around() => Ping->handle({n: 1})")),
        "net 1"
    );
    for call in [
        "around() => Ping->work({n: 1})",
        "before(\"Ping\") => \"x\"",
    ] {
        p.reject(&around(call), "KS_GRANT", "wrap/src/index.kscript");
    }
    // Through a contract.
    library(
        "export interface Runs { fn run(): string }\nexport fn each(runs: Runs): string => runs->run()\n",
    );
    for call in ["handle", "work"] {
        let main = format!(
            "{HANDLER}struct Mine {{ fn run(): string => Ping->{call}({{n: 1}}) }}\necho task.each(Mine())\n"
        );
        p.reject(&main, "KS_GRANT", "wrap/src/index.kscript");
    }
    // The part that calls it is there, and nothing reaches it.
    assert_eq!(
        p.output(&format!("{HANDLER}echo Ping->send(n: 1)\n")),
        "Ping"
    );
}

#[test]
fn relative_imports_cannot_enter_a_package_or_leave_the_application() {
    let p = Project::new("escape");
    // A declared dependency's folder, and an undeclared nested package.
    p.put("app/net/src/extra.kscript", PING);
    p.library("app/vendor/other", "acme/other", PING);
    p.put("outside.kscript", PING);
    for path in [
        "./net/src/extra.kscript",
        "./net/src/index.kscript",
        "./vendor/other/src/index.kscript",
        "../outside.kscript",
        "./lib/../../outside.kscript",
    ] {
        let main = format!("import \"{path}\" as a\necho a.name()\n");
        p.reject(&main, "KS_IMPORT_PATH", "app/main.kscript");
    }
}

// A case-insensitive file system opens a dependency folder under any spelling.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_case_variant_cannot_reach_a_package_file() {
    let p = Project::new("case");
    let main = "import \"./NET/src/index.kscript\" as a\necho a.ping()\n";
    p.reject(main, "KS_IMPORT_PATH", "app/main.kscript");
}

// A library's documentation example runs inside the consuming project, but
// the library's files do not gain that project's rights.
#[cfg(feature = "testing")]
#[test]
fn a_library_examples_relative_imports_stay_checked() {
    let p = Project::new("example");
    p.library("app/wrap", "acme/wrap", "@example {\n    import \"./helper.kscript\" as h\n    assert(h.name() == \"net\")\n}\nexport fn ok(): bool => true\n");
    p.put("app/wrap/src/helper.kscript", PING);
    p.put(
        "app/wrap/kscript.json",
        r#"{"schemaVersion":1,"kind":"library","name":"acme/wrap","version":"1.0.0","exports":{".":"src/index.kscript"},"dependencies":{"acme/net":{"shared":true}}}"#,
    );
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(p.0.join("app"))
        .env_remove("KSCRIPT_ENV")
        .args(["test", "wrap/src/index.kscript"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        !output.status.success() && text.contains("KS_GRANT"),
        "{text}"
    );
}

#[cfg(unix)]
#[test]
fn links_out_of_the_application_are_not_followed() {
    use std::os::unix::fs::symlink;
    let p = Project::new("links");
    p.put("elsewhere/a.kscript", PING);
    symlink(p.0.join("elsewhere/a.kscript"), p.0.join("app/a.kscript")).unwrap();
    symlink(p.0.join("elsewhere"), p.0.join("app/linked")).unwrap();
    for path in ["./a.kscript", "./linked/a.kscript"] {
        let main = format!("import \"{path}\" as a\necho a.name()\n");
        p.reject(&main, "KS_IMPORT_PATH", "app/main.kscript");
    }
}

#[test]
fn application_files_gain_no_raw_host_operations() {
    let p = Project::new("raw");
    p.put(
        "app/lib/a.kscript",
        "export fn name(): int => hostClock()\n",
    );
    p.put("app/main.kscript", MAIN);
    let (status, data) = p.run("check");
    assert_ne!(status, Some(0), "{data}");
}

// The public file calls have no delegation name, so sharing the application's
// rights can never reach them.
#[test]
fn application_files_cannot_reach_the_public_file_calls() {
    let p = Project::new("public");
    for call in [
        "hostFileInfo('a.css')",
        "hostSendFile('h', 'a.css', 's')",
        "hostSendRange('h', 'a.css', 0, 1, 1, 0)",
        "hostReceiveRaw(1)",
        "hostBodyAccept(1, 'x')",
        "hostBodyParts('x')",
        "hostBodyBytes(0, 0, 1)",
        "hostBodySave(0, 'x')",
    ] {
        p.put(
            "app/lib/a.kscript",
            &format!("export fn name(): any => {call}\n"),
        );
        p.reject(MAIN, "KS_CALL", "lib/a.kscript");
        p.reject(&format!("echo {call}\n"), "KS_CALL", "main.kscript");
    }
}
