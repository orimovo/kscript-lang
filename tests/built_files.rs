//! `build.files` of kscript.json: a built program carries what is listed there,
//! and nothing that is private, linked or outside the project.
use serde_json::{Value, json};
use std::{
    env::consts::EXE_SUFFIX,
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(build: Value) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ks-built-files-{}-{next}", std::process::id());
        let project = Self(std::env::temp_dir().join(name).join("project"));
        fs::create_dir_all(&project.0).unwrap();
        let manifest = json!({"schemaVersion":1,"build":build});
        project
            .file("kscript.json", &manifest.to_string())
            .file("main.kscript", "echo 'built'\n")
    }

    fn file(self, name: &str, contents: &str) -> Self {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
        self
    }

    /// `build --app`. A script without windows gets as far as being told so.
    #[cfg(all(feature = "host", feature = "fast-build"))]
    fn app(&self) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(["build", "main.kscript", "--app"])
            .current_dir(&self.0)
            .output()
            .unwrap();
        let value = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), value)
    }

    fn out(&self) -> PathBuf {
        self.0.join(format!("app{EXE_SUFFIX}"))
    }

    fn build(&self, options: &[&str]) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(["build", "main.kscript", "--out"])
            .arg(self.out())
            .args(options)
            .current_dir(&self.0)
            .output()
            .unwrap();
        let value = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), value)
    }

    /// The build fails and leaves nothing behind.
    #[cfg(feature = "host")]
    fn refused(&self, reason: &str) {
        let (status, value) = self.build(&[]);
        let diagnostic = &value["diagnostics"][0];
        assert_eq!(status, Some(3), "{value}");
        assert_eq!(diagnostic["code"], "KS_BUILD", "{value}");
        assert_eq!(diagnostic["reason"], reason, "{value}");
        assert!(!self.out().exists());
    }
}

/// Without host calls a program reads no file, so the key is not known.
#[cfg(not(feature = "host"))]
#[test]
fn a_command_without_host_calls_builds_nothing_that_lists_files() {
    let project = Project::new(json!({"files":["a.txt"]})).file("a.txt", "a");
    let (status, value) = project.build(&[]);
    assert_eq!(status, Some(3), "{value}");
    assert_eq!(value["diagnostics"][0]["code"], "KS_MANIFEST", "{value}");
    assert!(!project.out().exists());
}

/// Source builds with host calls and without the templates of `--fast`.
#[cfg(all(feature = "host", not(feature = "fast-build")))]
#[test]
fn a_native_build_refuses_files_instead_of_leaving_them_out() {
    Project::new(json!({"files":["a.txt"]}))
        .file("a.txt", "a")
        .refused("native");
}

#[cfg(all(feature = "host", feature = "fast-build"))]
mod carried {
    use super::*;

    const INSIDE: &str = "carried-contents-5e0c91d7";
    const OUTSIDE: &str = "unlisted-contents-83ab26f4";

    fn holds(bytes: &[u8], text: &str) -> bool {
        bytes.windows(text.len()).any(|w| w == text.as_bytes())
    }

    fn built(project: &Project) -> (Value, Vec<u8>) {
        let (status, mut value) = project.build(&[]);
        assert_eq!(status, Some(0), "{value}");
        let run = Command::new(project.out()).output().unwrap();
        assert_eq!(run.stdout, b"built\n", "{run:?}");
        (value["result"].take(), fs::read(project.out()).unwrap())
    }

    /// The file of `rights.service` goes to other people, as a listed file does.
    #[test]
    fn the_services_file_of_an_app_is_checked_as_a_listed_file() {
        let asked = |service: &str| {
            let project = Project::new(json!({}))
                .file("service.json", "{}")
                .file(".service.json", "{}")
                .file("prod.env", "{}")
                .file("prod.envbak", "{}")
                .file("in/service.json", "{}")
                .file("twice.json", "{}");
            fs::hard_link(project.0.join("twice.json"), project.0.join("../second")).unwrap();
            let app = json!({"schemaVersion":1,"app":{"rights":{"service":service}}});
            let project = project.file("kscript.json", &app.to_string());
            let (status, mut value) = project.app();
            assert_eq!(status, Some(3), "{value}");
            let diagnostic = value["diagnostics"][0].take();
            assert_eq!(diagnostic["code"], "KS_APP", "{diagnostic}");
            diagnostic
        };
        for (service, reason) in [
            (".service.json", "hidden"),
            ("prod.env", "env"),
            ("prod.envbak", "env"),
            ("Service.json", "missing"),
            ("none.json", "missing"),
            ("in", "file"),
            ("twice.json", "link"),
            ("../project/service.json", "path"),
        ] {
            let diagnostic = asked(service);
            assert_eq!(diagnostic["reason"], reason, "{service}: {diagnostic}");
            assert_eq!(diagnostic["path"], service, "{diagnostic}");
        }
        // These go past the check.
        for service in ["service.json", "in/service.json"] {
            let diagnostic = asked(service);
            assert!(diagnostic["reason"].is_null(), "{service}: {diagnostic}");
        }
    }

    #[test]
    fn exactly_the_listed_files_go_in_and_are_told() {
        // Larger than the smallest templates hold.
        let large = format!("{INSIDE}{}", "x".repeat(300_000));
        let project = Project::new(json!({"files":["pages/","data/rates.csv","data/rates.csv"]}))
            .file("pages/a.html", &large)
            .file("pages/deep/b.html", "b")
            .file("pages/.hidden", OUTSIDE)
            .file("pages/.env.example", "TOKEN=")
            .file("pages/.DS_Store", OUTSIDE)
            .file("data/rates.csv", "1,2")
            .file("data/other.csv", OUTSIDE);
        let (result, bytes) = built(&project);
        assert_eq!(
            result["files"],
            json!([
                {"path":"data/rates.csv","bytes":3},
                {"path":"pages/a.html","bytes":large.len()},
                {"path":"pages/deep/b.html","bytes":1},
            ])
        );
        assert_eq!(
            result["leftOut"],
            json!(["pages/.env.example", "pages/.hidden"])
        );
        assert!(holds(&bytes, &large));
        assert!(!holds(&bytes, OUTSIDE));
    }

    #[test]
    fn a_window_of_one_small_file_also_fits_beside_a_small_program() {
        let project = Project::new(json!({"files":["a.txt"]})).file("a.txt", INSIDE);
        let (result, bytes) = built(&project);
        assert_eq!(result["files"][0]["path"], "a.txt");
        assert!(holds(&bytes, INSIDE));
    }

    #[test]
    fn a_built_program_reads_what_it_carries_and_nothing_else_without_a_flag() {
        let project = Project::new(json!({"files":["pages"]}))
            .file("pages/a.txt", "carried")
            .file("private.txt", "stays outside")
            .file(
                "kscript.json",
                &json!({"schemaVersion":1,"build":{"files":["pages"]},
                    "dependencies":{"acme/lib":{"path":"lib","host":["read"]}}})
                .to_string(),
            )
            .file(
                "lib/kscript.json",
                r#"{"schemaVersion":1,"name":"acme/lib","kind":"library","version":"1.0.0",
                "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
            )
            .file(
                "lib/index.kscript",
                "export fn text(path: string): string => hostRead(path)\n\
                 export fn about(path: string): any => hostStat(path)\n\
                 export fn all(path: string): any => hostList(path, true)\n",
            )
            .file(
                "main.kscript",
                "import 'acme/lib' as lib\necho lib.text('pages/a.txt')\necho lib.about('pages/a.txt')->toJson()\n\
                 echo lib.all('pages')->toJson()\necho lib.text('private.txt')\n",
            );
        let lock = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(["lock", "main.kscript"])
            .current_dir(&project.0)
            .output()
            .unwrap();
        assert!(lock.status.success());
        assert_eq!(project.build(&[]).0, Some(0));
        let ran = Command::new(project.out())
            .current_dir(&project.0)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(said.starts_with("carried\n"), "{said}");
        assert!(said.contains("\"size\":7"), "{said}");
        assert!(said.contains("\"pages/a.txt\""), "{said}");
        assert!(String::from_utf8_lossy(&ran.stderr).contains("KS_GRANT"));
    }

    #[test]
    fn a_carried_file_larger_than_one_value_is_read_whole_only_as_a_file() {
        let large = "x".repeat(1024 * 1024 + 1);
        for (read, whole) in [
            ("lib.text('pages/a.txt')", true),
            ("lib.maybe('pages/a.txt')", false),
        ] {
            let project = Project::new(json!({"files":["pages"]}))
                .file("pages/a.txt", &large)
                .file(
                    "kscript.json",
                    &json!({"schemaVersion":1,"build":{"files":["pages"]},
                        "dependencies":{"acme/lib":{"path":"lib","host":["read"]}}})
                    .to_string(),
                )
                .file(
                    "lib/kscript.json",
                    r#"{"schemaVersion":1,"name":"acme/lib","kind":"library","version":"1.0.0",
                    "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
                )
                .file(
                    "lib/index.kscript",
                    "export fn text(path: string): string => hostRead(path)\n\
                     export fn maybe(path: string): string? => hostReadOrNull(path, false)\n",
                )
                .file(
                    "main.kscript",
                    &format!("import 'acme/lib' as lib\nlet found = {read}\necho 'read'\n"),
                );
            let lock = Command::new(env!("CARGO_BIN_EXE_kscript"))
                .args(["lock", "main.kscript"])
                .current_dir(&project.0)
                .output()
                .unwrap();
            assert!(lock.status.success());
            assert_eq!(project.build(&[]).0, Some(0));
            let ran = Command::new(project.out())
                .current_dir(&project.0)
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&ran.stderr);
            assert_eq!(ran.status.success(), whole, "{said}");
            let printed = String::from_utf8_lossy(&ran.stdout);
            assert_eq!(printed == "read\n", whole, "{printed}");
            assert_eq!(said.contains("KS_VALUE_LIMIT"), !whole, "{said}");
        }
    }

    #[test]
    fn an_empty_list_carries_nothing() {
        for build in [json!({"files":[]}), json!({})] {
            let project = Project::new(build).file("a.txt", OUTSIDE);
            let (result, bytes) = built(&project);
            assert_eq!(result["files"], Value::Null);
            assert!(!holds(&bytes, OUTSIDE));
        }
    }

    #[test]
    fn a_session_carries_them_too() {
        use std::io::Write;
        let project = Project::new(json!({"files":["a.txt"]})).file("a.txt", INSIDE);
        let mut child = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .args(["build", "main.kscript", "--session"])
            .current_dir(&project.0)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let request = json!({"out":project.out()});
        writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
        let output = child.wait_with_output().unwrap();
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["result"]["files"][0]["path"], "a.txt", "{value}");
        assert!(holds(&fs::read(project.out()).unwrap(), INSIDE));
    }

    #[test]
    fn native_builds_refuse_files_instead_of_leaving_them_out() {
        let project = Project::new(json!({"files":["a.txt"]})).file("a.txt", "a");
        let (status, value) = project.build(&["--native"]);
        assert_eq!(status, Some(3), "{value}");
        assert_eq!(value["diagnostics"][0]["reason"], "native", "{value}");
        assert!(!project.out().exists());
    }

    fn refuses(listed: &str, files: &[&str], reason: &str) {
        let mut project = Project::new(json!({"files":[listed]}));
        for file in files {
            project = project.file(file, "SECRET=1");
        }
        project.refused(reason);
    }

    #[test]
    fn files_of_settings_never_go_in() {
        for name in [".env", ".env.local", "prod.env", "PROD.ENV", ".envrc"] {
            refuses(name, &[name], "env");
            refuses("data", &[&format!("data/{name}")], "env");
            refuses("data", &[&format!("data/deep/{name}")], "env");
        }
        for name in [
            "prod.env.bak",
            "prod.env~",
            "#.env#",
            ".env-live",
            "prod.env2",
        ] {
            refuses("data", &[&format!("data/{name}")], "env");
        }
        refuses(".env.d/live", &[".env.d/live"], "env");
        refuses("data", &["data/.env.d/live"], "env");
        // Case tricks: a disk that ignores case would open the real file.
        refuses(".ENV", &[".env"], "env");
        refuses("Prod.Env", &["prod.env"], "env");
    }

    #[test]
    fn a_path_stays_inside_the_project_and_is_spelt_as_on_disk() {
        let project = Project::new(json!({}));
        let outside = project.0.parent().unwrap().join("outside.txt");
        fs::write(&outside, "secret").unwrap();
        for listed in [
            "",
            ".",
            "..",
            "../outside.txt",
            "data/../../outside.txt",
            "data/./a.txt",
            "data//a.txt",
            "/etc/hosts",
            outside.to_str().unwrap(),
            "C:secret",
            "data\\a.txt",
            "data/a.txt.",
            "data/a.txt ",
        ] {
            refuses(listed, &["data/a.txt"], "path");
        }
        refuses("Data/a.txt", &["data/a.txt"], "missing");
        refuses("data/A.TXT", &["data/a.txt"], "missing");
        refuses("nothing", &[], "missing");
        refuses("data/a.txt/b", &["data/a.txt"], "missing");
        refuses(".git/config", &[".git/config"], "hidden");
        refuses(".hidden", &[".hidden"], "hidden");
    }

    #[test]
    fn the_other_names_of_windows_are_refused() {
        let file = "data/long name of it.txt";
        for (listed, reason) in [
            ("data/long name of it.txt::$DATA", "path"),
            ("data/long name of it.txt:more", "path"),
            ("data/LONGNA~1.TXT", "missing"),
            ("data/longna~1.txt", "missing"),
            ("NUL", "missing"),
            (".GIT/config", "hidden"),
            ("GIT~1/config", "missing"),
        ] {
            refuses(listed, &[file, ".git/config"], reason);
        }
        // Such a file can be there elsewhere, and no Windows can hold it.
        #[cfg(unix)]
        refuses("data", &["data/a:b"], "path");
    }

    #[test]
    fn only_the_list_of_the_application_counts() {
        let library = json!({"schemaVersion":1,"name":"acme/lib","version":"1.0.0",
            "kind":"library","exports":{".":"index.kscript"}});
        let mut greedy = library.clone();
        greedy["build"] = json!({"files":["index.kscript"]});
        for (manifest, status) in [(library, 0), (greedy, 3)] {
            let project = Project::new(json!({"files":["pages"]}))
                .file("lib/kscript.json", &manifest.to_string())
                .file("lib/index.kscript", "export fn one(): int => 1\n")
                .file(
                    "main.kscript",
                    "import \"acme/lib\" as lib\necho lib.one()\n",
                )
                // Beside a page it is a file like any other.
                .file("pages/kscript.json", r#"{"build":{"files":["../secret"]}}"#)
                .file("secret", OUTSIDE);
            let own = json!({"schemaVersion":1,"build":{"files":["pages"]},
                "dependencies":{"acme/lib":{"path":"lib"}}});
            let project = project.file("kscript.json", &own.to_string());
            let (code, value) = project.build(&[]);
            assert_eq!(code, Some(status), "{value}");
            if status == 0 {
                let files = value["result"]["files"].as_array().unwrap();
                assert_eq!(files.len(), 1, "{value}");
                assert_eq!(files[0]["path"], "pages/kscript.json");
                assert!(!holds(&fs::read(project.out()).unwrap(), OUTSIDE));
            } else {
                assert_eq!(value["diagnostics"][0]["code"], "KS_MANIFEST", "{value}");
                assert!(!project.out().exists());
            }
        }
    }

    #[test]
    fn names_with_accents_go_in() {
        for name in ["donn\u{e9}es/\u{e9}.txt", "donne\u{301}es/e\u{301}.txt"] {
            let folder = name.split('/').next().unwrap();
            let project = Project::new(json!({"files":[folder]})).file(name, INSIDE);
            let (result, bytes) = built(&project);
            assert_eq!(result["files"][0]["path"], name);
            assert!(holds(&bytes, INSIDE));
        }
    }

    /// A junction needs no rights, so anyone can make one.
    #[cfg(windows)]
    #[test]
    fn junctions_never_go_in() {
        for listed in ["away", "away/a.txt", "data"] {
            let project = Project::new(json!({"files":[listed]})).file("data/b.txt", "b");
            let outside = project.0.parent().unwrap().join("outside");
            fs::create_dir_all(&outside).unwrap();
            fs::write(outside.join("a.txt"), OUTSIDE).unwrap();
            for link in ["away", "data\\inside"] {
                let made = Command::new("cmd")
                    .args(["/d", "/c", "mklink", "/J"])
                    .args([&project.0.join(link), &outside])
                    .output()
                    .unwrap();
                assert!(made.status.success(), "{made:?}");
            }
            project.refused("link");
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_never_go_in() {
        use std::os::unix::fs::symlink;
        // A link to a file and to a folder: listed, on the way, and inside.
        for listed in ["file", "folder", "folder/a.txt", "data"] {
            let project = Project::new(json!({"files":[listed]}))
                .file("real/a.txt", "a")
                .file("data/b.txt", "b");
            symlink(project.0.join("real/a.txt"), project.0.join("file")).unwrap();
            symlink("real", project.0.join("folder")).unwrap();
            symlink("../real", project.0.join("data/inside")).unwrap();
            project.refused("link");
        }
        let project = Project::new(json!({"files":["data"]})).file("data/b.txt", "b");
        symlink("nowhere", project.0.join("data/broken")).unwrap();
        project.refused("link");
    }

    /// A second name of a file that can be anywhere.
    #[test]
    fn a_file_with_a_second_name_never_goes_in() {
        for listed in ["data", "data/second"] {
            let project = Project::new(json!({"files":[listed]})).file("data/b.txt", "b");
            let outside = project.0.parent().unwrap().join("outside.txt");
            fs::write(&outside, "secret").unwrap();
            let second = project.0.join("data/second");
            fs::hard_link(&outside, &second).unwrap();
            project.refused("link");
            // The same file under one name goes in.
            fs::remove_file(outside).unwrap();
            let (result, bytes) = built(&project);
            assert!(holds(&bytes, "secret"), "{result}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn only_files_and_folders_go_in() {
        let project = Project::new(json!({"files":["data"]})).file("data/a.txt", "a");
        let _socket = std::os::unix::net::UnixListener::bind(project.0.join("data/s")).unwrap();
        project.refused("special");
    }

    #[test]
    fn too_much_does_not_go_in() {
        const LIMIT: u64 = 16 * 1024 * 1024;
        let project = Project::new(json!({"files":["large"]}));
        let large = fs::File::create(project.0.join("large")).unwrap();
        large.set_len(LIMIT + 1).unwrap();
        project.refused("size");
        // It fits alone, and not with the program.
        large.set_len(LIMIT - 64).unwrap();
        let (status, value) = project.build(&[]);
        assert_eq!(status, Some(3), "{value}");
        assert_eq!(value["diagnostics"][0]["code"], "KS_BUILD", "{value}");
        assert!(!project.out().exists());

        let mut many = Project::new(json!({"files":["data"]}));
        for n in 0..4097 {
            many = many.file(&format!("data/{n}"), "");
        }
        many.refused("many");
        let listed: Vec<_> = (0..257).map(|_| "a.txt").collect();
        Project::new(json!({"files":listed}))
            .file("a.txt", "a")
            .refused("many");
        let deep = "d/".repeat(33);
        Project::new(json!({"files":["d"]}))
            .file(&format!("{deep}a"), "a")
            .refused("many");
    }

    #[test]
    fn a_setting_of_another_form_is_refused() {
        for build in [
            json!("data"),
            json!(["data"]),
            json!({"file":["data"]}),
            json!({"files":"data"}),
            json!({"files":[1]}),
            json!({"files":["data"],"rights":{}}),
        ] {
            Project::new(build).file("data/a.txt", "a").refused("form");
        }
    }
}
