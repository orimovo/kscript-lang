//! A local third party may implement an adapter without being in the compiler.
//! Installing a dependency or signing its contents never delegates authority.
#![cfg(feature = "host")]
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

struct App(PathBuf);

impl App {
    fn new() -> Self {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ks-authority-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&root).unwrap();
        let app = Self(root);
        for name in ["reader", "wrapper"] {
            fs::create_dir(app.0.join(name)).unwrap();
            let deps = if name == "wrapper" {
                json!({"acme/reader":{"shared":true}})
            } else {
                json!({})
            };
            app.put(&format!("{name}/kscript.json"), &json!({
                "schemaVersion":1,"kind":"library","name":format!("acme/{name}"),"version":"1.0.0",
                "exports":{".":"index.kscript"},"dependencies":deps
            }).to_string());
        }
        app.put(
            "main.kscript",
            "import 'acme/reader' as reader\necho reader.load()",
        );
        app.put(
            "reader/index.kscript",
            "export fn load(): string => hostRead('sample')",
        );
        app.put(
            "wrapper/index.kscript",
            "import 'acme/reader' as reader\nexport fn get(): string => reader.load()",
        );
        app.grant(json!(["read"]));
        app
    }
    fn grant(&self, grants: Value) {
        self.put(
            "kscript.json",
            &json!({"schemaVersion":1,"dependencies":{
                "acme/reader":{"path":"reader","host":grants},
                "acme/wrapper":{"path":"wrapper"}
            }})
            .to_string(),
        );
    }
    fn put(&self, path: &str, source: &str) {
        fs::write(self.0.join(path), source).unwrap();
    }
    fn fail(&self, args: &[&str]) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?}: {output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }
    fn cli(&self, args: &[&str], error: &str) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            output.status.success(),
            error.is_empty(),
            "{args:?}: {output:?}"
        );
        let msg: Value = serde_json::from_slice(&output.stdout).unwrap();
        if !error.is_empty() {
            assert_eq!(msg["diagnostics"][0]["code"], error, "{args:?}: {msg}");
        }
        msg["result"].clone()
    }
}
impl Drop for App {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn authority_requires_a_lock_and_an_explicit_runtime_resource() {
    let a = App::new();
    fs::create_dir(a.0.join("private")).unwrap();
    a.put("private/sample", "hello");
    a.cli(
        &["run", "main.kscript", "--read", "private"],
        "KS_LOCK_MISSING",
    );
    a.cli(&["lock", "main.kscript"], "");
    let why = a.cli(&["tree", "main.kscript", "--why", "acme/reader"], "");
    assert_eq!(why["effectiveGrants"], json!(["read"]));
    a.cli(&["run", "main.kscript"], "KS_GRANT");
    a.cli(&["run", "main.kscript", "--write", "private"], "KS_GRANT");
    assert_eq!(
        a.cli(
            &["run", "main.kscript", "--read", "private", "--locked"],
            ""
        )["output"],
        "hello"
    );
    let exe = a.0.join(format!("example{}", std::env::consts::EXE_SUFFIX));
    a.cli(
        &[
            "build",
            "main.kscript",
            "--out",
            exe.to_str().unwrap(),
            "--locked",
        ],
        "",
    );
    let invoke = |args: &[&str]| {
        Command::new(&exe)
            .current_dir(&a.0)
            .args(args)
            .output()
            .unwrap()
    };
    assert!(!invoke(&[]).status.success());
    let result = invoke(&["--read", "private"]);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), "hello");
    // Widening a grant is never refreshed silently: it drifts with and
    // without --locked, names the grant, and `kscript lock` accepts it.
    a.grant(json!(["read", "write"]));
    for args in [
        &["run", "main.kscript", "--read", "private", "--locked"][..],
        &["run", "main.kscript", "--read", "private"][..],
    ] {
        let msg = a.fail(args);
        assert_eq!(msg["diagnostics"][0]["code"], "KS_LOCK_DRIFT");
        if !args.contains(&"--locked") {
            assert_eq!(msg["diagnostics"][0]["grant"], json!(["host:write"]));
            assert_eq!(msg["diagnostics"][0]["fix"], "grant-widened");
        }
    }
    a.cli(&["lock", "main.kscript"], "");
    a.cli(
        &["run", "main.kscript", "--read", "private", "--locked"],
        "",
    );
    a.cli(&["run", "main.kscript", "--write", "private"], "KS_GRANT");
    // Narrowing needs no review: a plain run refreshes it, --locked refuses.
    a.grant(json!(["read"]));
    a.cli(
        &["run", "main.kscript", "--read", "private", "--locked"],
        "KS_LOCK_DRIFT",
    );
    a.cli(&["run", "main.kscript", "--read", "private"], "");
    a.put(
        "reader/index.kscript",
        "export fn load(): string => hostRead('../sample')",
    );
    a.cli(
        &["build", "main.kscript", "--out", "other", "--locked"],
        "KS_LOCK_DRIFT",
    );
    a.cli(&["lock", "main.kscript"], "");
    a.cli(&["run", "main.kscript", "--read", "private"], "KS_GRANT");
}

#[test]
fn authority_is_closed_and_cannot_be_lent_by_a_library() {
    let a = App::new();
    for v in [
        json!([]),
        json!("read"),
        json!(["read", "read"]),
        json!(["all"]),
        json!([true]),
        json!(["read", "listen-public"]),
    ] {
        a.grant(v);
        a.cli(&["lock", "main.kscript"], "KS_MANIFEST");
    }
    a.grant(json!(["write"]));
    a.cli(&["lock", "main.kscript"], "KS_GRANT");
    a.grant(json!(["read"]));
    a.put("main.kscript", "import 'acme/wrapper' as w\necho w.get()");
    a.cli(&["lock", "main.kscript"], "KS_GRANT");
    a.put(
        "wrapper/index.kscript",
        "import 'acme/reader' as reader\nexport fn get(): string => 'x'->load()",
    );
    a.put(
        "reader/index.kscript",
        "export fn load(self: string): string => hostRead(self)",
    );
    a.cli(&["lock", "main.kscript"], "KS_GRANT");
    a.put(
        "reader/index.kscript",
        "export fn docblock(text: string): string => hostRead(text)",
    );
    a.put(
        "wrapper/index.kscript",
        "import 'acme/reader' as reader\nexport fn get(): string => ```reader\nsample\n```",
    );
    a.cli(&["lock", "main.kscript"], "KS_GRANT");
    let manifest = a.0.join("wrapper/kscript.json");
    let mut m: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    m["dependencies"]["acme/reader"]["host"] = json!(["read"]);
    fs::write(manifest, m.to_string()).unwrap();
    a.cli(&["lock", "main.kscript"], "KS_MANIFEST");
}

#[test]
fn host_operations_are_independent() {
    let a = App::new();
    for (effect, call) in [
        ("read", "hostRead('sample')"),
        ("write", "hostWrite('sample','x')"),
        ("exec", "hostProcess(['x'])"),
        ("connect", "hostExchange('hello','')"),
        ("connect", "hostRedisRead(['PING'])"),
        ("service", "hostService(['x'])"),
        ("service", "hostServiceRead(['sql.query'])"),
        ("listen", "hostReceive('x')"),
        ("listen", "hostReceiveBytes(10)"),
        ("listen", "hostSend('x')"),
        ("read", "hostStat('sample')"),
        ("read", "hostList('', true)"),
        ("write", "hostCreateFolder('x')"),
        ("edit", "hostReplace('sample','x')"),
        ("edit", "hostAppend('sample','x')"),
        ("edit", "hostMove('sample','x')"),
        ("edit", "hostDelete('sample',true)"),
        ("ask", "hostAsk('x')"),
        ("ask", "hostAskHidden('x')"),
        ("ask", "hostAskKey('x')"),
        ("read", "hostCreated('sample')"),
    ] {
        a.put(
            "reader/index.kscript",
            &format!("export fn load(): any => {call}"),
        );
        a.grant(json!([effect]));
        a.cli(&["lock", "main.kscript"], "");
        a.grant(if effect == "read" {
            json!(["write"])
        } else {
            json!(["read"])
        });
        a.cli(&["lock", "main.kscript"], "KS_GRANT");
    }
}

#[test]
fn a_type_method_cannot_lend_authority_to_a_caller_without_the_grant() {
    let a = App::new();
    a.grant(json!(["read"]));
    a.put("main.kscript", "import 'acme/wrapper' as w\necho w.get()");
    a.put(
        "reader/index.kscript",
        "export interface Source { path: string\nfn load() => hostRead(this.path) }\nexport fn open(): Source => {path: 'sample'}",
    );
    a.put(
        "wrapper/index.kscript",
        "import 'acme/reader' as reader\nexport fn get(): string => reader.open()->load()",
    );
    a.cli(&["lock", "main.kscript"], "KS_GRANT");
}

#[test]
fn a_package_cannot_reach_the_public_file_calls() {
    let a = App::new();
    a.grant(json!(["listen", "read"]));
    for call in [
        "hostFileInfo('x')",
        "hostSendFile('h', 'x', 's')",
        "hostSendRange('h', 'x', 0, 1, 1, 0)",
        "hostReceiveRaw(1)",
        "hostBodyAccept(1, 'x')",
        "hostBodyParts('x')",
        "hostBodyBytes(0, 0, 1)",
        "hostBodySave(0, 'x')",
    ] {
        a.put(
            "reader/index.kscript",
            &format!("export fn load(): any => {call}"),
        );
        a.cli(&["lock", "main.kscript"], "KS_CALL");
    }
}

// `write` and `edit` say what a package may do through a reviewed adapter.
// They never open the raw operations, which stay with `host`.
#[test]
fn a_package_that_may_save_through_an_adapter_gets_no_raw_write() {
    let a = App::new();
    let manifest = |extra: Value| {
        let mut dep = json!({"path":"reader"});
        for (k, v) in extra.as_object().unwrap() {
            dep[k] = v.clone();
        }
        let deps = json!({"acme/reader":dep,"acme/wrapper":{"path":"wrapper"}});
        let app = json!({"schemaVersion":1,"dependencies":deps});
        a.put("kscript.json", &app.to_string());
    };
    let all = json!({"write": true, "edit": true, "service": true});
    manifest(all.clone());
    for call in [
        "hostWrite('a', 'b')",
        "hostReplace('a', 'b')",
        "hostServiceSave(['x'], 'a', 1s)",
        "hostServiceReplace(['x'], 'a', 1s)",
        "hostServiceBytes(['x'], 'a'->toBytes())",
    ] {
        let source = format!("export fn load(): any => {call}");
        a.put("reader/index.kscript", &source);
        a.cli(&["lock", "main.kscript"], "KS_CALL");
    }
    // Only the application gives them, for a package in its own folder.
    a.put("reader/index.kscript", "export fn load(): string => 'x'");
    for wrong in [
        json!({"write": false}),
        json!({"edit": "yes"}),
        json!({"write": true, "path": null}),
    ] {
        manifest(wrong);
        a.cli(&["lock", "main.kscript"], "KS_MANIFEST");
    }
    for flag in ["write", "edit"] {
        manifest(json!({}));
        a.cli(&["lock", "main.kscript"], "");
        manifest(json!({flag: true}));
        let msg = a.fail(&["check", "main.kscript"]);
        assert_eq!(msg["diagnostics"][0]["code"], "KS_LOCK_DRIFT");
        assert_eq!(msg["diagnostics"][0]["fix"], "grant-widened");
        a.cli(&["lock", "main.kscript"], "");
        a.cli(&["check", "main.kscript", "--locked"], "");
        let why = a.cli(&["tree", "main.kscript", "--why", "acme/reader"], "");
        assert_eq!(why[format!("{flag}Delegated")], true);
    }
}

// `host: ["service"]` opens the raw calls. Those that write a file still need
// the right to write or edit, also in the body that makes the call.
#[test]
fn a_package_with_the_service_alone_saves_and_replaces_no_file() {
    let a = App::new();
    a.grant(json!(["service"]));
    for call in [
        "hostServiceSave(['x'], 'a', 1s)",
        "hostServiceReplace(['x'], 'a', 1s)",
    ] {
        let source = format!("export fn load(): any => {call}");
        a.put("reader/index.kscript", &source);
        a.cli(&["lock", "main.kscript"], "KS_GRANT");
    }
}

// Another version of an adapter, or a changed copy, has no host interface. The
// refusal names the package, since its reader did not write that file.
#[test]
fn an_adapter_of_another_release_is_refused_by_name() {
    let a = App::new();
    a.put(
        "reader/kscript.json",
        &json!({
            "schemaVersion":1,"kind":"library","name":"kscript/http","version":"0.3.0-rc.3",
            "exports":{".":"index.kscript"},"dependencies":{}
        })
        .to_string(),
    );
    a.put(
        "reader/index.kscript",
        "export fn load(): string => hostReceive('x')",
    );
    a.put(
        "kscript.json",
        &json!({"schemaVersion":1,"dependencies":{
            "kscript/http":{"path":"reader","listen":true}
        }})
        .to_string(),
    );
    a.put(
        "main.kscript",
        "import 'kscript/http' as http\necho http.load()",
    );
    let refused = a.fail(&["lock", "main.kscript"])["diagnostics"][0].clone();
    assert_eq!(refused["code"], "KS_CALL", "{refused}");
    assert_eq!(refused["package"], "kscript/http", "{refused}");
}

// A host right and a delegation can share a name. Gaining the delegation
// must still count as new authority.
#[test]
fn a_delegation_is_not_hidden_by_a_host_right_of_the_same_name() {
    let a = App::new();
    for (host, flag) in [("listen", "listen"), ("service", "service")] {
        let call = if host == "listen" {
            "hostReceive('x')"
        } else {
            "hostService(['x'])"
        };
        a.put(
            "reader/index.kscript",
            &format!("export fn load(): any => {call}"),
        );
        let manifest = |extra: Value| {
            let mut dep = json!({"path":"reader","host":[host]});
            for (k, v) in extra.as_object().unwrap() {
                dep[k] = v.clone();
            }
            a.put(
                "kscript.json",
                &json!({"schemaVersion":1,"dependencies":{
                    "acme/reader":dep,"acme/wrapper":{"path":"wrapper"}
                }})
                .to_string(),
            );
        };
        manifest(json!({}));
        a.cli(&["lock", "main.kscript"], "");
        manifest(json!({flag: true}));
        let msg = a.fail(&["check", "main.kscript"]);
        assert_eq!(msg["diagnostics"][0]["code"], "KS_LOCK_DRIFT");
        assert_eq!(msg["diagnostics"][0]["fix"], "grant-widened");
        a.cli(&["lock", "main.kscript"], "");
        a.cli(&["check", "main.kscript", "--locked"], "");
    }
}

#[test]
fn a_named_import_carries_the_same_grants_as_an_alias() {
    let a = App::new();
    fs::create_dir(a.0.join("private")).unwrap();
    a.put("private/sample", "hello");
    a.put("main.kscript", "import 'acme/reader' { load }\necho load()");
    a.cli(&["lock", "main.kscript"], "");
    let why = a.cli(&["tree", "main.kscript", "--why", "acme/reader"], "");
    assert_eq!(why["effectiveGrants"], json!(["read"]));
    a.cli(&["run", "main.kscript"], "KS_GRANT");
    a.cli(
        &["run", "main.kscript", "--read", "private", "--locked"],
        "",
    );
    // The wrapper was never given the right, whichever way it imports.
    a.put("main.kscript", "import 'acme/wrapper' { get }\necho get()");
    a.put(
        "wrapper/index.kscript",
        "import 'acme/reader' { load }\nexport fn get(): string => load()",
    );
    a.cli(&["lock", "main.kscript"], "KS_GRANT");
    // Without a delegation, listing a name grants nothing.
    a.put(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/reader":{"path":"reader"}}}"#,
    );
    a.put("main.kscript", "import 'acme/reader' { load }\necho load()");
    // The host call does not even exist in the library.
    a.cli(&["lock", "main.kscript"], "KS_CALL");
}

// An add-on's body and the body it wraps each keep their own package's grants.
#[test]
fn an_add_on_and_what_it_wraps_never_share_grants() {
    let a = App::new();
    fs::create_dir(a.0.join("private")).unwrap();
    a.put("private/sample", "hello");
    a.put(
        "reader/index.kscript",
        "export fn load(): string => hostRead('sample')\n\
         export modifier logged<T> on fn(..): T { echo hostRead('sample')\n return next() }",
    );
    a.put("wrapper/index.kscript", "export fn get(): string => 'none'");
    let run = |main: &str, error: &str| {
        a.put("main.kscript", main);
        let _ = fs::remove_file(a.0.join("main.kscript.lock"));
        a.cli(&["lock", "main.kscript"], error);
        if error.is_empty() {
            a.cli(&["run", "main.kscript", "--read", "private"], "")["output"].clone()
        } else {
            Value::Null
        }
    };
    let logged = "import 'acme/reader' { logged }\n";
    // The add-on reads with its library's grant, which the function lacks.
    assert_eq!(
        run(
            &format!("{logged}fn f(): string->logged() => 'mine'\necho f()"),
            ""
        ),
        "hello\nmine"
    );
    run(
        &format!("{logged}fn f(): string->logged() => hostRead('sample')\necho f()"),
        "KS_CALL",
    );
    // A package without the grant cannot use the add-on either.
    a.put(
        "wrapper/index.kscript",
        "import 'acme/reader' { logged }\nexport fn get(): string->logged() => 'x'",
    );
    run("import 'acme/wrapper' as w\necho w.get()", "KS_GRANT");
    // An add-on without grants gets none from the function it wraps.
    a.put(
        "wrapper/index.kscript",
        "export modifier peek<T> on fn(..): T { echo hostRead('sample')\n return next() }",
    );
    run("import 'acme/wrapper' as w\necho 1", "KS_CALL");
    a.put(
        "wrapper/index.kscript",
        "export modifier plain<T> on fn(..): T => next()\n\
         export fn call(act: fn(): string): string => act()",
    );
    let main = "import 'acme/reader' as reader\nimport 'acme/wrapper' as w { plain }\n\
                fn f(): string->plain() => reader.load()\n";
    assert_eq!(run(&format!("{main}echo f()"), ""), "hello");
    // Nor does wrapping hide what a function value reaches from a package.
    run(&format!("{main}echo w.call(f)"), "KS_GRANT");
}

// The lock of the main program also covers a second program beside it, with
// exactly the authority that was reviewed and never more.
#[test]
fn a_second_program_never_gains_authority_from_the_lock_of_the_first() {
    let a = App::new();
    fs::create_dir(a.0.join("private")).unwrap();
    a.put("private/sample", "hello");
    a.put(
        "other.kscript",
        "import 'acme/reader' as reader\necho reader.load()",
    );
    let read = ["run", "other.kscript", "--read", "private"];
    a.cli(&read, "KS_LOCK_MISSING");
    a.grant(json!(["read", "write"]));
    a.cli(&["lock", "main.kscript"], "");
    let lock = || fs::read_to_string(a.0.join("kscript.lock")).unwrap();
    let reviewed = lock();
    assert_eq!(a.cli(&read, "")["output"], "hello");
    a.cli(&["run", "other.kscript"], "KS_GRANT");
    a.cli(
        &["run", "other.kscript", "--read", "private", "--locked"],
        "KS_LOCK_DRIFT",
    );
    // A changed grant waits for the main program, which refreshes its lock.
    a.grant(json!(["read"]));
    a.cli(&read, "KS_LOCK_DRIFT");
    assert_eq!(lock(), reviewed);
    a.cli(&["run", "main.kscript", "--read", "private"], "");
    assert_ne!(lock(), reviewed);
    assert_eq!(a.cli(&read, "")["output"], "hello");
    // More authority stops each program.
    a.grant(json!(["read", "clock"]));
    for file in ["main.kscript", "other.kscript"] {
        let msg = a.fail(&["run", file, "--read", "private"]);
        assert_eq!(msg["diagnostics"][0]["code"], "KS_LOCK_DRIFT");
        assert_eq!(msg["diagnostics"][0]["fix"], "grant-widened");
        assert_eq!(msg["diagnostics"][0]["grant"], json!(["host:clock"]));
    }
    // So does a grant for a package the lock lists without one.
    a.put("main.kscript", "import 'acme/wrapper' as w\necho 1");
    a.put("wrapper/index.kscript", "export fn get(): string => 'x'");
    a.grant(json!(["read"]));
    a.cli(&["lock", "main.kscript"], "");
    let msg = a.fail(&read);
    assert_eq!(msg["diagnostics"][0]["package"], "acme/reader");
    assert_eq!(msg["diagnostics"][0]["fix"], "grant-widened");
    assert_eq!(msg["diagnostics"][0]["grant"], json!(["host:read"]));
}
