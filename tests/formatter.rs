use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "ks-fmt-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        fs::write(
            project.0.join("kscript.json"),
            r#"{"schemaVersion":1,"dependencies":{"kscript/fmt":{"version":"0.1.0"}}}"#,
        )
        .unwrap();
        project
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn cli() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript"));
    cmd.env_remove("KSCRIPT_ENV").arg("fmt");
    cmd
}

fn invoke(cmd: &mut Command, status: i32) -> Value {
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(status), "{cmd:?} {out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let response: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(response["schemaVersion"], 1);
    response
}

#[test]
fn production_rejects_formatting_before_reading_source() {
    for args in [&[][..], &["--env", "prod"]] {
        let response = invoke(cli().arg("missing.kscript").args(args), 3);
        assert_eq!(response["diagnostics"][0]["code"], "KS_FMT_ENVIRONMENT");
    }
}

#[cfg(not(feature = "fmt"))]
#[test]
fn development_scope_cannot_enable_a_missing_feature() {
    let project = Project::new();
    let response = invoke(
        cli()
            .current_dir(&project.0)
            .args(["missing.kscript", "--env", "dev"]),
        3,
    );
    assert_eq!(response["diagnostics"][0]["code"], "KS_FMT_UNAVAILABLE");
}

#[cfg(feature = "fmt")]
mod enabled {
    use super::*;
    use serde_json::json;
    use std::path::Path;

    const FILE: &str = "test script.kscript";

    fn standalone() -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript-fmt"));
        cmd.env_remove("KSCRIPT_ENV");
        cmd
    }

    impl Project {
        fn compare(&self, source: impl AsRef<[u8]>, status: i32) -> Value {
            let path = self.0.join(FILE);
            fs::write(&path, &source).unwrap();
            let direct = invoke(
                standalone().current_dir(&self.0).args([FILE, "--json"]),
                status,
            );
            let wrapped = invoke(
                cli()
                    .current_dir(&self.0)
                    .args([FILE, "--env", "dev", "--json"]),
                status,
            );
            assert_eq!(direct, wrapped);
            assert_eq!(fs::read(path).unwrap(), source.as_ref());
            direct
        }
    }

    #[test]
    fn named_and_arrow_bodies_keep_statement_boundaries() {
        let project = Project::new();
        let source = "config local(default){fn build(s:Setup)=>s->run(as:site,port:80)};routes{get('/')=>'one';get('/two'){return 'two'}};while true{if false=>continue;break};echo 'abc'->indexOf('x',not last)";
        let expected = "config local(default) {
    fn build(s: Setup) => s->run(as: site, port: 80)
}
routes {
    get('/') => 'one'
    get('/two') {
        return 'two'
    }
}
while true {
    if false => continue
    break
}
echo 'abc'->indexOf('x', not last)";
        let result = project.compare(source, 0);
        assert_eq!(result["result"]["formatted"], expected);
        assert_eq!(project.compare(expected, 0), result);
    }

    #[test]
    fn parallel_entries_take_a_line_each() {
        let project = Project::new();
        let source = "let s=parallel{ // first\na:one(),b : parallel {c: 2}.c}";
        let expected = "let s = parallel {
    // first
    a: one(),
    b: parallel {
        c: 2
    }.c
}";
        let result = project.compare(source, 0);
        assert_eq!(result["result"]["formatted"], expected);
        assert_eq!(project.compare(expected, 0), result);
    }

    /// `ask` starts a line of a struct and is still a field's name.
    #[test]
    fn an_ask_line_keeps_its_own_line() {
        let project = Project::new();
        let source =
            "struct S { a: string, ask: string, ask a  free in m . User.email; rule a!=ask }";
        let expected = "struct S {
    a: string,
    ask: string,
    ask a free in m.User.email
    rule a != ask
}";
        let result = project.compare(source, 0);
        assert_eq!(result["result"]["formatted"], expected);
        assert_eq!(project.compare(expected, 0), result);
    }

    #[test]
    fn an_error_keeps_its_status_at_its_name() {
        let project = Project::new();
        let source = "error   A( status:409 , exposed )\nexport error B (status: http . gone){id:int}\njson C for D {a:\"x.y\",b: \"z\"  with E}\nstruct F { a: list<string> =[], b: map={} }\nroutes { post(\"/\", save)->reads( C ) }";
        let expected = "error A(status: 409, exposed)
export error B(status: http.gone) {
    id: int
}
json C for D {
    a: \"x.y\",
    b: \"z\" with E
}
struct F {
    a: list<string> = [],
    b: map = { }
}
routes {
    post(\"/\", save)->reads(C)
}";
        let result = project.compare(source, 0);
        assert_eq!(result["result"]["formatted"], expected);
        assert_eq!(project.compare(expected, 0), result);
    }

    // The file on disk ends with a line break, and so does the result.
    #[test]
    fn line_breaks_blank_lines_and_the_last_line_stay_as_written() {
        let project = Project::new();
        let source = "let a = {\n    tags: [\n        \"a\",\n        \"b\",\n    ],\n}\n\nlet b = a.tags\n    ->map(fn(x) => x)\n    ->join(\"-\")\n";
        let result = project.compare(source, 0);
        assert_eq!(result["result"]["formatted"], source);
        let loose = source.replace("\n\n", "\n\n\n\n").replace("    ->", "  ->");
        assert_eq!(project.compare(loose, 0), result);
    }

    // The parser rejects retired spellings. The formatter accepts them so it
    // can produce the canonical form, which then checks.
    #[test]
    fn retired_logical_symbols_and_split_arrows_are_rewritten() {
        let project = Project::new();
        let source = "fn f(x: int): bool\n=> x > 1&&!(x == 3)||false\necho f(2)";
        let expected = "fn f(x: int): bool => x > 1 and not (x == 3) or false\necho f(2)";
        let result = project.compare(source, 0);
        assert_eq!(result["result"]["formatted"], expected);
        assert_eq!(project.compare(expected, 0), result);
        let path = project.0.join("main.kscript");
        for (text, code) in [(source, "KS_SYNTAX"), (expected, "")] {
            fs::write(&path, text).unwrap();
            let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
                .arg("check")
                .arg(&path)
                .output()
                .unwrap();
            let response: Value = serde_json::from_slice(&out.stdout).unwrap();
            if code.is_empty() {
                assert!(out.status.success(), "{response}");
            } else {
                assert_eq!(response["diagnostics"][0]["code"], code);
            }
        }
    }

    #[test]
    fn missing_sibling_never_falls_back_to_path_or_project_executables() {
        let project = Project::new();
        let bin = project.0.join("bin");
        fs::create_dir(&bin).unwrap();
        let main = Path::new(env!("CARGO_BIN_EXE_kscript"));
        let tool = Path::new(env!("CARGO_BIN_EXE_kscript-fmt"));
        let isolated = bin.join(main.file_name().unwrap());
        fs::copy(main, &isolated).unwrap();
        fs::copy(tool, project.0.join(tool.file_name().unwrap())).unwrap();
        fs::write(project.0.join(FILE), "echo 1").unwrap();
        let mut command = Command::new(isolated);
        command
            .current_dir(&project.0)
            .env_remove("KSCRIPT_ENV")
            .env("PATH", &project.0)
            .args(["fmt", FILE, "--env", "ci"]);
        let response = invoke(&mut command, 3);
        assert_eq!(response["diagnostics"][0]["code"], "KS_FMT_UNAVAILABLE");
    }

    #[test]
    fn typed_literals_keep_their_spelling_and_line_endings_normalise() {
        let project = Project::new();
        for eol in ["\n", "\r\n"] {
            let src = format!(
                "let address: email = \" Joan.Smith@Example.COM \"{eol}echo address.local{eol}echo address.domain"
            );
            assert_eq!(
                project.compare(&src, 0),
                json!({"schemaVersion":1,"result":{"formatted":src.replace("\r\n", "\n")}})
            );
        }
    }

    #[test]
    fn dev_local_and_ci_format_without_resolving_imports() {
        let project = Project::new();
        let source = "import 'missing/module' as m;echo m.f( 1,2 ) // π";
        let response = project.compare(source, 0);
        assert_eq!(
            response["result"]["formatted"],
            "import 'missing/module' as m\necho m.f(1, 2) // π"
        );
        for env in ["dev", "local", "ci"] {
            for mut cmd in [standalone(), cli()] {
                let command = cmd
                    .current_dir(&project.0)
                    .arg(FILE)
                    .env("KSCRIPT_ENV", env);
                assert_eq!(invoke(command, 0), response);
            }
        }
    }

    #[test]
    fn syntax_and_input_errors_keep_their_codes_status_and_byte_spans() {
        let project = Project::new();
        assert_eq!(
            project.compare("echo 'π'; f(a: )", 3),
            json!({"schemaVersion":1,"diagnostics":[{
                "code":"KS_SYNTAX","start":16,"end":17,"message":"Expected a name"
            }]})
        );
        assert_eq!(
            project.compare([0xff], 2),
            json!({"schemaVersion":1,"diagnostics":[{"code":"KS_INPUT","message":"Cannot read UTF-8 source"}]})
        );
        let mut source = vec![b' '; 4 * 1024 * 1024];
        assert_eq!(project.compare(&source, 0)["result"]["formatted"], "");
        source.push(b' ');
        assert_eq!(
            project.compare(source, 3)["diagnostics"][0]["code"],
            "KS_LIMIT"
        );
    }

    #[test]
    fn standalone_rejects_bad_arguments_and_explicit_production() {
        for args in [&[][..], &["--json"], &[FILE, "--write"]] {
            let response = invoke(standalone().args(args), 2);
            assert_eq!(response["diagnostics"][0]["code"], "KS_USAGE");
        }
        for (env, code) in [
            ("prod", "KS_FMT_ENVIRONMENT"),
            ("unknown", "KS_ENVIRONMENT"),
        ] {
            let response = invoke(standalone().env("KSCRIPT_ENV", env).arg(FILE), 3);
            assert_eq!(response["diagnostics"][0]["code"], code);
        }
    }
}
