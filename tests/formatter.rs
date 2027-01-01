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
fn a_chosen_production_environment_is_refused_before_reading_source() {
    let response = invoke(cli().args(["missing.kscript", "--env", "prod"]), 3);
    assert_eq!(response["diagnostics"][0]["code"], "KS_FMT_ENVIRONMENT");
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

    /// A space that carries meaning stays, and so does each form of `throw if`.
    #[test]
    fn a_minus_apart_from_its_number_and_a_throw_if_keep_their_meaning() {
        let project = Project::new();
        let source = "let bad = false\necho - 5->abs()\necho -5->abs()\nthrow if bad {type: \"Bad\", message: \"no\"}\n";
        let file = project.0.join("minus.kscript");
        fs::write(&file, source).unwrap();
        invoke(cli().current_dir(&project.0).arg("minus.kscript"), 0);
        let formatted = fs::read_to_string(&file).unwrap();
        assert!(formatted.contains("echo - 5->abs()\n"), "{formatted}");
        assert!(formatted.contains("echo -5->abs()\n"), "{formatted}");
        assert!(formatted.contains("throw if bad {"), "{formatted}");
    }

    /// The formatter moves no closing fence, so the value of every block stays.
    #[test]
    fn a_formatted_file_has_the_same_block_values() {
        use crate::fence_indent::{PRINTED, VALUES};
        for (name, source) in [
            ("lf", VALUES.to_owned()),
            ("crlf", VALUES.replace('\n', "\r\n")),
        ] {
            let project = Project::new();
            fs::write(project.0.join("blocks.kscript"), source).unwrap();
            let printed = || {
                let mut run = Command::new(env!("CARGO_BIN_EXE_kscript"));
                run.env_remove("KSCRIPT_ENV").current_dir(&project.0);
                let out = run.arg("blocks.kscript").output().unwrap();
                assert!(out.status.success(), "{name} {out:?}");
                String::from_utf8_lossy(&out.stdout).replace('\r', "")
            };
            assert_eq!(printed(), PRINTED, "{name}");
            invoke(cli().current_dir(&project.0).arg("blocks.kscript"), 0);
            assert_eq!(printed(), PRINTED, "{name} formatted");
        }
    }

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
                standalone()
                    .current_dir(&self.0)
                    .args(["--stdout", FILE, "--json"]),
                status,
            );
            let wrapped = invoke(
                cli()
                    .current_dir(&self.0)
                    .args([FILE, "--stdout", "--env", "dev", "--json"]),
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
        crate::support::copy_program(main, &isolated);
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
                    .args(["--stdout", FILE])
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
                "code":"KS_SYNTAX","file":FILE,"start":16,"end":17,"message":"Expected a name"
            }]})
        );
        assert_eq!(
            project.compare([0xff], 2),
            json!({"schemaVersion":1,"diagnostics":[{"code":"KS_INPUT","file":FILE,"message":"Cannot read UTF-8 source"}]})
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
        let project = Project::new();
        for args in [
            &[FILE, "--write"][..],
            &["--stdout"],
            &["--stdout", "."],
            &["--stdout", FILE, FILE],
            &["--check", "--stdout", FILE],
        ] {
            let response = invoke(standalone().current_dir(&project.0).args(args), 2);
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
    const UNTIDY: &str = "let  a=1\n\n\n\necho a\n";
    /// What `kscript lib add` writes beside the folder of a library.
    fn pin() -> String {
        let hash = "0".repeat(64);
        json!({"version":"1.0.0","sourceSha256":hash,"manifestSha256":hash}).to_string()
    }

    const TIDY: &str = "let a = 1\n\necho a\n";

    impl Project {
        fn file(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }

        fn fmt(&self, folder: &str, args: &[&str], status: i32) -> Value {
            let mut cmd = cli();
            invoke(cmd.current_dir(self.0.join(folder)).args(args), status)
        }
    }

    #[test]
    fn a_project_is_formatted_in_place_and_checked() {
        let project = Project::new();
        let own = [
            "main.kscript",
            "src/deep/a.kscript",
            "nested/n.kscript",
            "libs/box/src/index.kscript",
        ];
        for name in own {
            project.file(name, UNTIDY);
        }
        project.file("nested/kscript.json", r#"{"schemaVersion":1}"#);
        project.file("src/ok.kscript", TIDY);
        // Nothing of these is the project's own source.
        project.file(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"kscript/fmt":{"version":"0.1.0"},"acme/box":{"path":"libs/box"},"acme/got":{"path":"libraries/acme-got","pin":PINNED}}}"#
                .replace("PINNED", &pin())
                .as_str(),
        );
        let left = [
            "libraries/acme-got/src/index.kscript",
            ".cache/c.kscript",
            "target/t.kscript",
            "node_modules/m/m.kscript",
            "src/notes.txt",
        ]
        .map(|name| project.file(name, UNTIDY));

        let found = project.fmt("", &["--check"], 1);
        let untidy = [
            "libs/box/src/index.kscript",
            "main.kscript",
            "nested/n.kscript",
            "src/deep/a.kscript",
        ];
        let native = untidy.map(|name| name.replace('/', std::path::MAIN_SEPARATOR_STR));
        assert_eq!(found["result"], json!({"unformatted":native,"checked":5}));
        assert_eq!(fs::read_to_string(project.0.join(own[0])).unwrap(), UNTIDY);

        // From a folder of the project, the whole project.
        assert_eq!(project.fmt("src", &["--check"], 1)["result"]["checked"], 5);
        let done = project.fmt("", &[], 0);
        assert_eq!(done["result"], json!({"changed":native,"checked":5}));
        for name in own {
            assert_eq!(fs::read_to_string(project.0.join(name)).unwrap(), TIDY);
        }
        for path in &left {
            assert_eq!(fs::read_to_string(path).unwrap(), UNTIDY);
        }
        let found = project.fmt("", &["--check"], 0);
        assert_eq!(found["result"], json!({"unformatted":[],"checked":5}));
        assert_eq!(project.fmt("", &[], 0)["result"]["changed"], json!([]));

        let named = project.fmt("", &["libs/box", "main.kscript"], 0);
        assert_eq!(named["result"]["checked"], 2);
        assert!(!fs::read_dir(&project.0).unwrap().any(|entry| {
            let name = entry.unwrap().file_name();
            name.to_string_lossy().ends_with(".tmp")
        }));
    }

    /// It names the installed libraries, which would be formatted as well. The
    /// command reads only the one of the folder that it is started in.
    #[test]
    fn nothing_is_formatted_while_kscript_json_cannot_be_read() {
        let large = format!("{{\"schemaVersion\":1,\"x\":\"{}\"}}", "x".repeat(70_000));
        for manifest in [Some("{ <<<<<<< HEAD"), Some("[]"), Some(&large), None] {
            let project = Project::new();
            match manifest {
                Some(text) => drop(project.file("app/kscript.json", text)),
                None => fs::create_dir_all(project.0.join("app/kscript.json")).unwrap(),
            }
            let file = "app/libraries/acme-got/src/index.kscript";
            let path = project.file(file, UNTIDY);
            for args in [&[][..], &["app"], &[file], &["--check"]] {
                let refused = project.fmt("", args, 3);
                assert_eq!(refused["diagnostics"][0]["code"], "KS_MANIFEST");
            }
            assert_eq!(fs::read_to_string(&path).unwrap(), UNTIDY);
            // Printing changes nothing.
            let mut print = cli();
            print.current_dir(&project.0).args(["--stdout", file]);
            assert!(print.output().unwrap().status.success());
        }
    }

    /// The project that names a folder can come before it, after it or above
    /// what was named. What is formatted is the same.
    #[test]
    fn an_installed_library_is_left_alone_and_a_folder_of_your_own_is_not() {
        let project = Project::new();
        for (first, second) in [("a", "z"), ("z", "a")] {
            let manifest = |own: &str, got: &str| {
                format!(
                    r#"{{"schemaVersion":1,"dependencies":{{"acme/own":{{"path":"{own}"}},"acme/got":{{"path":"{got}","pin":{}}}}}}}"#,
                    pin()
                )
            };
            let app = format!("{first}/app");
            let (own, got) = (format!("{second}/own"), format!("{second}/got"));
            project.file(
                &format!("{app}/kscript.json"),
                &manifest(&format!("../../{own}"), &format!("../../{got}")),
            );
            let own = project.file(&format!("{own}/src/index.kscript"), UNTIDY);
            let pinned = project.file(&format!("{got}/src/index.kscript"), UNTIDY);
            project.file(&format!("{got}/kscript.json"), r#"{"schemaVersion":1}"#);
            let done = project.fmt("", &["."], 0);
            assert_eq!(done["result"]["checked"], 1, "{done}");
            assert_eq!(fs::read_to_string(own).unwrap(), TIDY);
            assert_eq!(fs::read_to_string(pinned).unwrap(), UNTIDY);
            for name in ["a", "z"] {
                fs::remove_dir_all(project.0.join(name)).unwrap();
            }
        }
        // By its own name, or from inside, it is refused and not skipped.
        project.file(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"acme/got":{"path":"libraries/acme-got","pin":PINNED}}}"#
                .replace("PINNED", &pin())
                .as_str(),
        );
        project.file("libraries/acme-got/kscript.json", r#"{"schemaVersion":1}"#);
        let file = "libraries/acme-got/src/index.kscript";
        let path = project.file(file, UNTIDY);
        for (folder, args) in [
            ("", &["libraries/acme-got"][..]),
            ("", &[file]),
            ("", &["--check", file]),
            ("libraries/acme-got", &[]),
            ("libraries/acme-got/src", &["."]),
        ] {
            let refused = project.fmt(folder, args, 2);
            assert_eq!(refused["diagnostics"][0]["code"], "KS_USAGE", "{args:?}");
            assert_eq!(fs::read_to_string(&path).unwrap(), UNTIDY);
        }
        let shown = project.fmt("", &["--stdout", file], 0);
        assert_eq!(shown["result"]["formatted"], TIDY);
    }

    #[test]
    fn a_file_that_cannot_be_formatted_does_not_stop_the_others() {
        let project = Project::new();
        let bad = project.file("a.kscript", "let = 1\necho \"x\"\nfn (\n");
        let good = project.file("b.kscript", UNTIDY);
        let done = project.fmt("", &[], 3);
        assert_eq!(done["result"], json!({"changed":["b.kscript"],"checked":2}));
        let found = done["diagnostics"].as_array().unwrap();
        assert!(found.len() > 1 && found.iter().all(|e| e["file"] == "a.kscript"));
        assert_eq!(found[0]["code"], "KS_SYNTAX");
        assert_eq!(fs::read_to_string(good).unwrap(), TIDY);
        assert!(fs::read_to_string(bad).unwrap().starts_with("let = 1"));
        let done = project.fmt("", &["missing.kscript"], 2);
        assert_eq!(done["diagnostics"][0]["code"], "KS_INPUT");
    }

    #[test]
    fn a_file_that_is_no_script_is_left_alone() {
        let project = Project::new();
        for name in [".env", "data.json", "notes.txt", "Makefile"] {
            let path = project.file(name, "A=1\n");
            for mode in [&[][..], &["--check"], &["--stdout"]] {
                let args = [mode, &[name]].concat();
                let refused = project.fmt("", &args, 2);
                assert_eq!(refused["diagnostics"][0]["code"], "KS_INPUT", "{name}");
            }
            assert_eq!(fs::read_to_string(path).unwrap(), "A=1\n");
        }
        let good = project.file("b.kscript", UNTIDY);
        project.fmt("", &["b.kscript", ".env"], 3);
        assert_eq!(fs::read_to_string(good).unwrap(), TIDY);
    }

    #[test]
    fn a_file_keeps_the_line_ending_it_uses_throughout() {
        let project = Project::new();
        let block = "echo sql\n\nfn sql(): string {\n    return ```text\n        a\n        b\n    ```\n}\n";
        for (untidy, tidy) in [(UNTIDY, TIDY), (&*block.replace("echo ", "echo  "), block)] {
            let path = project.file("a.kscript", &untidy.replace('\n', "\r\n"));
            project.fmt("", &["a.kscript", "--check"], 1);
            project.fmt("", &["a.kscript"], 0);
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                tidy.replace('\n', "\r\n")
            );
            project.fmt("", &["a.kscript", "--check"], 0);
        }
        // One that mixes them gets the usual one.
        let path = project.file("a.kscript", "let  a = 1\r\necho a\n");
        project.fmt("", &["a.kscript"], 0);
        assert_eq!(fs::read_to_string(&path).unwrap(), "let a = 1\necho a\n");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_never_followed_and_rights_are_kept() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let project = Project::new();
        let outside = Project::new();
        let far = outside.file("far.kscript", UNTIDY);
        symlink(&far, project.0.join("link.kscript")).unwrap();
        symlink(&outside.0, project.0.join("folder")).unwrap();
        let own = project.file("main.kscript", UNTIDY);
        fs::set_permissions(&own, fs::Permissions::from_mode(0o640)).unwrap();
        assert_eq!(project.fmt("", &[], 0)["result"]["checked"], 1);
        let mode = fs::metadata(&own).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        let refused = project.fmt("", &["link.kscript"], 2);
        assert_eq!(refused["diagnostics"][0]["code"], "KS_INPUT");
        assert_eq!(fs::read_to_string(&far).unwrap(), UNTIDY);
        // So is the link to a folder, however it is written.
        for name in ["folder", "folder/", "./folder/."] {
            let refused = project.fmt("", &[name], 2);
            assert_eq!(refused["diagnostics"][0]["code"], "KS_INPUT", "{name}");
        }
        let refused = project.fmt("", &["folder", "main.kscript"], 3);
        assert_eq!(refused["result"]["checked"], 2);
        assert_eq!(fs::read_to_string(&far).unwrap(), UNTIDY);
        // A file that may not be written is left and reported.
        project.file("main.kscript", UNTIDY);
        fs::set_permissions(&own, fs::Permissions::from_mode(0o440)).unwrap();
        let refused = project.fmt("", &[], 3);
        assert_eq!(refused["diagnostics"][0]["code"], "KS_IO");
        assert_eq!(fs::read_to_string(&own).unwrap(), UNTIDY);
    }
}

#[cfg(feature = "fmt")]
#[test]
fn a_project_sets_the_layout_and_leaves_parts_alone() {
    let project = Project::new();
    let write = |name: &str, text: &str| {
        let path = project.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"kscript/fmt":{"version":"0.1.0"}},"fmt":{"indent":2,"width":30,"lineEndings":"lf","exclude":["generated"]}}"#,
    );
    let source = "// kscript-fmt: off\r\nlet grid = [1,0,\r\n            0,1]\r\n// kscript-fmt: on\r\nfn f(items: list) {\r\n// a comment that is much longer than the width allows\r\nreturn items->map(fn(x) => x)->filter(fn(x) => x)\r\n}\r\necho f([111111, 222222, 333333, 444444])\r\n";
    write("main.kscript", source);
    write("generated/a.kscript", "echo   1\n");
    invoke(cli().current_dir(&project.0).arg("--json"), 0);
    let text = fs::read_to_string(project.0.join("main.kscript")).unwrap();
    assert_eq!(
        text,
        "// kscript-fmt: off\nlet grid = [1,0,\n            0,1]\n// kscript-fmt: on\nfn f(items: list) {\n  // a comment that is much\n  // longer than the width\n  // allows\n  return items\n    ->map(fn(x) => x)\n    ->filter(fn(x) => x)\n}\necho f([\n  111111,\n  222222,\n  333333,\n  444444\n])\n"
    );
    assert_eq!(
        fs::read_to_string(project.0.join("generated/a.kscript")).unwrap(),
        "echo   1\n"
    );
    // A second run changes nothing.
    invoke(cli().current_dir(&project.0).args(["--check", "--json"]), 0);
    write("kscript.json", r#"{"schemaVersion":1,"fmt":{"tabs":true}}"#);
    let response = invoke(
        cli()
            .current_dir(&project.0)
            .args(["--stdout", "main.kscript", "--json"]),
        3,
    );
    assert_eq!(response["diagnostics"][0]["code"], "KS_MANIFEST");
}
