// Plan step 06 (c): `error Name { field: Type }` gives a failure a checked
// payload that a matching `catch` reads.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const HEADER: &str =
    "type IssueId with [string] { min: 2 }\nerror MissingIssue { id: IssueId, tries: int }\n";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-errors-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.kscript"), source).unwrap();
        Self(dir)
    }

    fn invoke(&self, command: &str, args: &[&str], status: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(command)
            .arg(self.0.join("main.kscript"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let mut json: Value = serde_json::from_slice(&output.stdout).unwrap();
        if status == 0 {
            json["result"].take()
        } else {
            json["diagnostics"][0].take()
        }
    }

    fn binary(&self) -> PathBuf {
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        binary
    }

    // The VM and the standalone executable print the same lines.
    fn parity(&self, expected: &str) {
        self.invoke("check", &[], 0);
        assert_eq!(self.invoke("run", &[], 0)["output"], expected);
        let native = Command::new(self.binary()).output().unwrap();
        assert_eq!(native.status.code(), Some(0), "{native:?}");
        assert_eq!(native.stdout, format!("{expected}\n").as_bytes());
    }

    // A failure at run time has the same code in both implementations, and
    // nothing the payload held reaches the diagnostic or the executable.
    fn parity_fails(&self, code: &str, secret: &str) {
        self.invoke("check", &[], 0);
        let failure = self.invoke("run", &[], 3);
        assert_eq!(failure["code"], code, "{failure}");
        assert!(!failure.to_string().contains(secret), "{failure}");
        let native = Command::new(self.binary()).output().unwrap();
        let stderr = String::from_utf8(native.stderr).unwrap();
        assert_eq!(stderr.split_whitespace().next(), Some(code), "{stderr}");
        assert!(!stderr.contains(secret), "{stderr}");
    }
}

// Multibyte text and CRLF line ends sit before every failure.
fn fails(body: &str, code: &str, bad: &str) -> Value {
    let source = format!("// 🧭 π\r\n{HEADER}{body}\r\n")
        .replace('\n', "\r\n")
        .replace("\r\r", "\r");
    let diagnostic = Project::new(&source).invoke("check", &[], 3);
    let start = source.rfind(bad).unwrap();
    assert_eq!(diagnostic["code"], code, "{body}: {diagnostic}");
    assert_eq!(diagnostic["start"], start, "{body}: {diagnostic}");
    assert_eq!(diagnostic["end"], start + bad.len(), "{body}: {diagnostic}");
    diagnostic
}

#[test]
fn a_handler_reads_the_checked_payload_in_both_implementations() {
    let app = Project::new(&format!(
        r#"{HEADER}
fn find(id: IssueId): int {{
    throw MissingIssue "Issue missing" {{ id: id, tries: 3 }}
}}
fn viaCall(): int {{
    throw MissingIssue(message: "by call", id: "cc", tries: 1)
}}
try {{
    find("ab")
}} catch MissingIssue as e {{
    echo e.id
    echo e.tries + 1
    echo e.message
    echo e.type
}}
echo find("cd") catch MissingIssue => err.id
echo viaCall() catch MissingIssue => err.message
echo find("ef") catch => 9
"#
    ));
    app.parity("ab\n4\nIssue missing\nMissingIssue\ncd\nby call\n9");
}

#[test]
fn rethrow_nested_catch_and_cleanup_keep_the_payload() {
    let app = Project::new(&format!(
        r#"{HEADER}
fn find(): int {{
    throw MissingIssue "m" {{ id: "ab", tries: 1 }}
}}
fn wrapped(): int {{
    try {{
        return find()
    }} catch MissingIssue as inner {{
        echo "inner {{inner.id}}"
        throw
    }} finally {{
        echo "cleanup"
    }}
}}
try {{
    try {{
        wrapped()
    }} catch Other {{
        echo "wrong"
    }}
}} catch MissingIssue as outer {{
    echo "outer {{outer.tries}}"
    try {{
        throw outer
    }} catch MissingIssue as again {{
        echo again.id
    }}
}}
try {{
    try {{ find() }} catch MissingIssue as e {{
        throw MissingIssue "wrapped" {{ id: e.id, tries: e.tries + 1, cause: e }}
    }}
}} catch MissingIssue as top {{
    echo top.message
    echo top.tries
}}
"#
    ));
    app.parity("inner ab\ncleanup\nouter 1\nab\nwrapped\n2");
}

#[test]
fn a_caught_payload_is_a_copy_and_a_thrown_one_is_not_aliased() {
    let app = Project::new(&format!(
        r#"{HEADER}
let shared = "ab"
try {{
    throw MissingIssue "m" {{ id: shared, tries: 1 }}
}} catch MissingIssue as e {{
    var copy: any = e
    copy.tries = 99
    echo e.tries
    echo copy.tries
}}
echo shared
"#
    ));
    app.parity("1\n99\nab");
}

#[test]
fn legacy_throws_and_untyped_handlers_behave_as_before() {
    let app = Project::new(&format!(
        r#"{HEADER}
fn risky(): int {{ throw Custom "x" }}
try {{ risky() }} catch Custom as c {{ echo c.message }}
try {{ risky() }} catch err {{ echo err.type }}
try {{ throw Plain(message: "m", extra: 5) }} catch Plain as p {{ echo p.extra }}
echo "x"->toInt() catch Type => "caught"
echo risky() catch Custom => 2
"#
    ));
    app.parity("x\nCustom\n5\ncaught\n2");
}

#[test]
fn invalid_payloads_fail_at_the_throw_with_a_span() {
    fails(
        "throw MissingIssue \"m\" { id: \"ab\", tries: 1, extra: 2 }",
        "KS_FIELD",
        "extra",
    );
    fails(
        "throw MissingIssue(message: \"m\", id: \"ab\", tries: 1, extra: 2)",
        "KS_FIELD",
        "2",
    );
    fails(
        "throw MissingIssue \"m\" { id: \"ab\" }",
        "KS_FIELD",
        "throw MissingIssue \"m\" { id: \"ab\" }",
    );
    fails(
        "throw MissingIssue \"m\" { id: \"ab\", tries: \"x\" }",
        "KS_TYPE",
        "\"x\"",
    );
    fails(
        "throw MissingIssue \"m\" { id: \"a\", tries: 1 }",
        "KS_REFINEMENT",
        "\"a\"",
    );
}

#[test]
fn declarations_reject_reserved_duplicate_and_lowercase_names() {
    fails("error Bad { message: string }", "KS_DUPLICATE", "message");
    fails("error Bad { a: int, a: int }", "KS_DUPLICATE", "a");
    fails("error Type { a: int }", "KS_DUPLICATE", "Type");
    fails("error Validation { a: int }", "KS_DUPLICATE", "Validation");
    fails("error Bad { a: Nothing }", "KS_TYPE", "Nothing");
    // A type name starts with a capital letter.
    let source = "error bad { a: int }\n";
    let diagnostic = Project::new(source).invoke("check", &[], 3);
    assert_eq!(diagnostic["code"], "KS_NAMING");
}

#[test]
fn a_forged_failure_that_claims_the_name_is_fatal_at_the_handler() {
    for body in [
        // A map built apart from the throw is checked where it is caught.
        "let m = {type: \"MissingIssue\", message: \"s3cret\", id: 5, tries: 1}\ntry { throw m } catch MissingIssue as e { echo \"no\" }",
        "let m = {type: \"MissingIssue\", message: \"s3cret\"}\ntry { throw m } catch MissingIssue as e { echo \"no\" }",
        "let m = {type: \"MissingIssue\", message: \"s3cret\"}\necho (throw m) catch MissingIssue => 1",
    ] {
        let app = Project::new(&format!("{HEADER}{body}\n"));
        app.parity_fails(
            if body.contains("id: 5") {
                "KS_TYPE"
            } else {
                "KS_FIELD"
            },
            "s3cret",
        );
    }
    // A literal map naming the error is checked where it is thrown.
    {
        fails(
            "try { throw {type: \"MissingIssue\", message: \"s\", id: 5, tries: 1} } catch MissingIssue as e { echo 1 }",
            "KS_TYPE",
            "5",
        );
    }
}

#[test]
fn tagged_enum_payloads_need_construction_or_decode() {
    let header = "enum Auth { denied(reason: string), ok }\nerror Locked { auth: Auth }\n";
    let app = Project::new(&format!(
        r#"{header}
try {{
    throw Locked "l" {{ auth: Auth.denied(reason: "why") }}
}} catch Locked as e {{
    echo match e.auth {{
        Auth.denied(r) => r
        Auth.ok => "ok"
    }}
}}
try {{
    throw Locked "l" {{ auth: Auth.ok }}
}} catch Locked as e {{
    let wire: any = e.auth->toJson()->parseJson()
    echo Auth.decode(wire) == Auth.ok
}}
"#
    ));
    app.parity("why\ntrue");
    for body in [
        // Data from JSON is not a constructed variant.
        "let wire: any = '{\"#tag\":\"denied\",\"reason\":\"s3cret\"}'->parseJson()\ntry { throw Locked \"l\" { auth: wire } } catch Locked as e { echo \"no\" }",
        // A thrown payload that left the program as JSON is data again.
        "try { throw Locked \"l\" { auth: Auth.ok } } catch Locked as e {\n    let back: any = e->toJson()->parseJson()\n    try { throw back } catch Locked as f { echo \"no\" }\n}",
    ] {
        Project::new(&format!("{header}{body}\n")).parity_fails("KS_TYPE", "s3cret");
    }
}

#[test]
fn a_declared_error_crosses_modules_by_its_qualified_name() {
    let app = Project::new(
        "import './lib.kscript' as lib\ntry { lib.find(\"abc\") } catch lib.NotFound as e { echo e.id }\ntry { throw lib.NotFound \"x\" { id: \"zz\" } } catch Other | lib.NotFound { echo \"multi\" }\necho lib.find(\"abc\") catch lib.NotFound => err.message\n",
    );
    fs::write(
        app.0.join("lib.kscript"),
        "export error NotFound { id: string }\nexport fn find(id: string): int {\n    throw NotFound \"gone\" { id: id }\n}\n",
    )
    .unwrap();
    app.parity("abc\nmulti\ngone");
}

#[test]
fn an_uncaught_payload_failure_reports_no_payload_value() {
    let app = Project::new(&format!(
        "{HEADER}throw MissingIssue \"m\" {{ id: \"s3cret\", tries: 1 }}\n"
    ));
    app.parity_fails("KS_THROW", "s3cret");
}

#[test]
fn describe_lists_the_error_and_completion_offers_its_fields() {
    let source = format!("{HEADER}fn f() {{}}\ntry {{ f() }} catch MissingIssue as e {{ e.");
    let app = Project::new(&source);
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .arg("complete")
        .arg(app.0.join("main.kscript"))
        .arg(source.len().to_string())
        .output()
        .unwrap();
    let items: Vec<String> =
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.as_str().unwrap().to_owned())
            .collect();
    assert_eq!(items, ["type", "message", "cause", "id", "tries"]);
    let app = Project::new(&format!("{HEADER}fn f() {{}}\n"));
    let described = app.invoke("describe", &[], 0);
    let kinds = described["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "MissingIssue")
        .map(|t| t["kind"].clone());
    assert_eq!(kinds, Some(json!("error")));
}

#[test]
fn an_optional_any_accepts_typed_values() {
    let app = Project::new(&format!(
        r#"{HEADER}
let n: int = 4
let record: MissingIssue = {{type: "MissingIssue", message: "m", id: "ab", tries: 1}}
let a: any? = n
let b: any? = record
let c: any? = null
echo a
echo b == record
echo c
"#
    ));
    app.parity("4\ntrue\nnull");
}

#[test]
fn a_private_error_is_unknown_to_other_modules_like_a_private_type() {
    const LIB: &str = "error Hidden { x: int }\nexport error Shown { x: int }\nexport fn f(): int { throw Hidden \"m\" { x: 1 } }\nexport fn g(): int { throw Shown \"m\" { x: 2 } }\n";
    for (main, bad) in [
        ("try { a.f() } catch a.Hidden as e { echo e.x }", "a.Hidden"),
        ("echo a.f() catch a.Hidden => 1", "a.Hidden"),
        (
            "try { a.f() } catch Other | a.Hidden { echo 1 }",
            "Other | a.Hidden",
        ),
        ("throw a.Hidden \"m\" { x: 9 }", "a.Hidden"),
        ("try { a.f() } catch a.Missing { echo 1 }", "a.Missing"),
    ] {
        let source = format!("// 🧭 π\r\nimport './lib.kscript' as a\r\n{main}\r\n");
        let app = Project::new(&source);
        fs::write(app.0.join("lib.kscript"), LIB).unwrap();
        let error = app.invoke("check", &[], 3);
        let start = source.rfind(bad).unwrap();
        assert_eq!(error["code"], "KS_TYPE", "{main}: {error}");
        assert_eq!(error["message"], "Unknown or private type", "{main}");
        assert_eq!(error["start"], start, "{main}: {error}");
        assert_eq!(error["end"], start + bad.len(), "{main}: {error}");
    }
    // The exported one works, by alias and from a package.
    let app = Project::new(
        "import './lib.kscript' as a\ntry { a.g() } catch a.Shown as e { echo e.x }\n",
    );
    fs::write(app.0.join("lib.kscript"), LIB).unwrap();
    app.parity("2");
    let app =
        Project::new("import 'acme/errs' as a\ntry { a.g() } catch a.Shown as e { echo e.x }\n");
    fs::write(
        app.0.join("kscript.json"),
        r#"{"schemaVersion":1,"main":"main.kscript","dependencies":{"acme/errs":{"path":"errs"}}}"#,
    )
    .unwrap();
    fs::create_dir(app.0.join("errs")).unwrap();
    fs::write(
        app.0.join("errs/kscript.json"),
        r#"{"schemaVersion":1,"name":"acme/errs","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#,
    )
    .unwrap();
    fs::write(app.0.join("errs/index.kscript"), LIB).unwrap();
    app.parity("2");
    // A private one stays private from a package too.
    let app = Project::new("import 'acme/errs' as a\ntry { a.f() } catch a.Hidden { echo 1 }\n");
    fs::write(
        app.0.join("kscript.json"),
        r#"{"schemaVersion":1,"main":"main.kscript","dependencies":{"acme/errs":{"path":"errs"}}}"#,
    )
    .unwrap();
    fs::create_dir(app.0.join("errs")).unwrap();
    fs::write(
        app.0.join("errs/kscript.json"),
        r#"{"schemaVersion":1,"name":"acme/errs","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#,
    )
    .unwrap();
    fs::write(app.0.join("errs/index.kscript"), LIB).unwrap();
    assert_eq!(app.invoke("check", &[], 3)["code"], "KS_TYPE");
}

#[test]
fn a_bare_throw_in_a_typed_handler_rethrows_only_the_declared_fields() {
    let app = Project::new(&format!(
        r#"{HEADER}
let forged = {{type: "MissingIssue", message: "m", id: "ab", tries: 1, extra: 7, junk: "j"}}
try {{
    try {{
        throw forged
    }} catch MissingIssue as e {{
        throw
    }}
}} catch outer {{
    echo outer->toJson()
}}
"#
    ));
    app.parity(r#"{"id":"ab","message":"m","tries":1,"type":"MissingIssue"}"#);
}
