use serde_json::Value;
use std::{path::Path, process::Command};

fn cli(dir: &Path, args: &[&str], status: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(dir)
        .env_remove("KSCRIPT_ENV")
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(status), "{args:?} {out:?}");
    let mut reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(reply["schemaVersion"], 1);
    if status <= 1 {
        reply["result"].take()
    } else {
        reply["diagnostics"][0].take()
    }
}

#[test]
fn agents_is_a_developer_command() {
    let here = Path::new(".");
    for name in ["context", "help"] {
        let info = cli(here, &[name], 0);
        assert_eq!(
            info["commands"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "agents"),
            cfg!(feature = "host")
        );
    }
    if cfg!(feature = "host") {
        let topic = cli(here, &["agents", "--help"], 0);
        let help = topic["help"].as_str().unwrap();
        assert!(help.contains("--check") && help.contains("--print"));
    } else {
        assert_eq!(cli(here, &["agents", "--print"], 2)["code"], "KS_USAGE");
        assert_eq!(cli(here, &["help", "agents"], 2)["code"], "KS_USAGE");
    }
}

#[cfg(feature = "host")]
mod developer {
    use super::*;
    use serde_json::json;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    const INDEX: &str = ".kscript/agents/index.md";
    const PACKAGES: &str = ".kscript/agents/packages/index.md";
    const LANGUAGE: &str = ".kscript/agents/docs/README.md";
    const COMMANDS: &str = ".kscript/agents/docs/cli.md";

    struct Project(PathBuf);
    impl Project {
        fn new() -> Self {
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "ks-agents-{}-{}",
                std::process::id(),
                COUNT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            let app = Self(root.canonicalize().unwrap());
            app.write(
                "kscript.json",
                r#"{"schemaVersion":1,"main":"start.kscript"}"#,
            );
            app.write(
                "start.kscript",
                "fn main() { throw Unexpected 'Entry executed' }",
            );
            app
        }
        fn write(&self, file: &str, text: &str) {
            let path = self.0.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fn read(&self, file: &str) -> String {
            fs::read_to_string(self.0.join(file)).unwrap()
        }
        fn agents(&self, args: &[&str], status: i32) -> Value {
            cli(&self.0, &[&["agents"][..], args].concat(), status)
        }
    }
    impl Drop for Project {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn listed_markdown_goes_into_the_block() {
        let p = Project::new();
        p.write(
            "kscript.json",
            r#"{"schemaVersion":1,"main":"start.kscript","agents":["team/rules.md"]}"#,
        );
        p.write("team/rules.md", "## Team rules\n\nUse pounds.\n");
        let block = p.agents(&["--print"], 0)["section"].clone();
        let block = block.as_str().unwrap();
        assert!(
            block.contains("Use pounds.\n<!-- kscript agents: end -->"),
            "{block}"
        );
        p.write("team/rules.md", "<!-- kscript agents: end -->");
        p.agents(&["--print"], 3);
        // A colon names a drive or a stream on Windows.
        p.write(
            "kscript.json",
            r#"{"schemaVersion":1,"main":"start.kscript","agents":["team/a:b.md"]}"#,
        );
        p.agents(&["--print"], 3);
    }

    #[test]
    fn preview_check_refresh_and_preserve_hand_written_notes() {
        let p = Project::new();
        p.write("AGENTS.md", "# Local notes");
        p.write("main.kscript", "invalid syntax here");
        let preview = p.agents(&["--print"], 0);
        let block = preview["section"].as_str().unwrap();
        assert!(block.contains("start.kscript") && !block.contains("Local notes"));
        let raw = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .env_remove("KSCRIPT_ENV")
            .args(["agents", "--print"])
            .arg(&p.0)
            .output()
            .unwrap();
        assert!(raw.status.success());
        assert_eq!(raw.stdout, block.as_bytes());
        let stale = p.agents(&["--check"], 1);
        assert_eq!(stale["upToDate"], false);
        assert_eq!(stale["files"].as_array().unwrap().len(), 5);
        assert!(!p.0.join(".kscript").exists());
        assert_eq!(p.read("AGENTS.md"), "# Local notes");
        let first = p.agents(&["."], 0);
        assert_eq!(first["files"], stale["files"]);
        let expected = format!("# Local notes\n\n{block}");
        assert_eq!(p.read("AGENTS.md"), expected);
        assert_eq!(p.agents(&["--check", "--env", "ci"], 0)["files"], json!([]));
        assert_eq!(p.agents(&[], 0)["files"], json!([]));
        let changed = format!(
            "{}\nTeam rules\r\n",
            expected.replace("## KScript", "## OLD")
        );
        p.write("AGENTS.md", &changed);
        assert_eq!(p.agents(&["--check"], 1)["files"], json!(["AGENTS.md"]));
        assert_eq!(p.read("AGENTS.md"), changed);
        cli(&p.0.join(".kscript/agents"), &["agents"], 0);
        assert_eq!(p.read("AGENTS.md"), format!("{expected}\nTeam rules\r\n"));
        p.write("start.kscript", "fn changed(): int => 1");
        assert_eq!(p.agents(&["--check"], 1)["files"], json!([INDEX]));
        assert!(!p.read(INDEX).contains("changed"));
        assert_eq!(p.agents(&[], 0)["files"], json!([INDEX]));
        assert!(p.read(INDEX).contains("fn changed(): int"));
        assert_eq!(p.agents(&["--check"], 0)["upToDate"], true);
        // Add-ons are listed without a default's value or a body.
        p.write(
            "start.kscript",
            "modifier again<T>(times: int = 73) on fn(..): T => next()\nmodifier only on fn()\n",
        );
        p.agents(&[], 0);
        let index = p.read(INDEX);
        assert!(index.contains("modifier again<T>(times: int = …) on fn(..): T"));
        assert!(!index.contains("73") && !index.contains("modifier only"));
        p.write(
            "example.kscript",
            block
                .split_once("```kscript\n")
                .unwrap()
                .1
                .split_once("```")
                .unwrap()
                .0,
        );
        assert_eq!(cli(&p.0, &["run", "example.kscript"], 0)["output"], "JOAN");
    }

    const SERVERS: &str = ".mcp.json";
    const SERVED: &str = r#"{"schemaVersion":1,"main":"start.kscript","devDependencies":{"kscript/mcp":{"version":"0.1.0"}}}"#;

    #[test]
    fn the_assistant_server_is_added_beside_others() {
        let p = Project::new();
        p.agents(&[], 0);
        assert!(!p.0.join(SERVERS).exists());
        p.write("kscript.json", SERVED);
        let entry = json!({"command":"kscript","args":["mcp","--env","local"]});
        let servers = || -> Value { serde_json::from_str(&p.read(SERVERS)).unwrap() };

        let stale = p.agents(&["--check"], 1);
        assert_eq!(stale["files"], json!([SERVERS, "AGENTS.md"]));
        assert!(!p.0.join(SERVERS).exists());
        p.agents(&[], 0);
        assert_eq!(servers(), json!({"mcpServers":{"kscript":entry}}));
        assert_eq!(p.agents(&["--check"], 0)["files"], json!([]));

        for old in [
            "{}",
            "{\n  \"inputs\": []\n}\n",
            r#"{"mcpServers":{}}"#,
            r#"{"x":{"mcpServers":{"a":1}},"mcpServers":{"b \"} {":{"command":"x","args":["{"]}},"y":[1.50]}"#,
            "{\r\n  \"mcpServers\": {\r\n    \"a\": {\"command\": \"x\"}\r\n  }\r\n}\r\n",
        ] {
            p.write(SERVERS, old);
            assert_eq!(p.agents(&["--check"], 1)["files"], json!([SERVERS]));
            assert_eq!(p.read(SERVERS), old);
            p.agents(&[], 0);
            let mut wanted: Value = serde_json::from_str(old).unwrap();
            wanted["mcpServers"]["kscript"] = entry.clone();
            assert_eq!(servers(), wanted);
            // Only text was put in.
            let kept = p.read(SERVERS).replace(char::is_whitespace, "");
            let old = old.replace(char::is_whitespace, "");
            assert!(kept.len() > old.len() && kept.ends_with(&old[old.len() - 1..]));
            assert_eq!(p.agents(&["--check"], 0)["files"], json!([]));
        }
    }

    /// CI installs without the developer tools, and checks the same files.
    #[test]
    fn a_selection_of_this_computer_changes_no_guide() {
        let p = Project::new();
        p.write("kscript.json", SERVED);
        p.agents(&[], 0);
        cli(&p.0, &["lib", "get", "--omit=dev,local"], 0);
        assert_eq!(p.agents(&["--check"], 0)["files"], json!([]));
        p.agents(&[], 0);
        assert!(p.0.join(SERVERS).exists());
        cli(&p.0, &["lib", "get"], 0);
        assert_eq!(p.agents(&["--check"], 0)["files"], json!([]));
    }

    #[test]
    fn a_server_file_that_is_not_ours_to_change_stays() {
        let p = Project::new();
        p.write("kscript.json", SERVED);
        p.agents(&[], 0);
        for old in [
            "not json",
            "// a comment\n{}",
            "[]",
            r#"{"mcpServers":[]}"#,
            r#"{"mcpServers":{"kscript":{"command":"other"}}}"#,
            r#"{"mcpServers":{"docs":{"command":"/opt/bin/kscript","args":["mcp","--dir","a"]}}}"#,
            r#"{"mcpServers":{"docs":{"command":"C:\\bin\\KScript.exe","args":["mcp"]}}}"#,
            r#"{"mcpServers":{},"mcpServers":{"a":{}}}"#,
        ] {
            p.write(SERVERS, old);
            assert_eq!(p.agents(&["--check"], 0)["files"], json!([]), "{old}");
            p.agents(&[], 0);
            assert_eq!(p.read(SERVERS), old);
        }
        #[cfg(unix)]
        {
            p.write("other.json", "{}");
            fs::remove_file(p.0.join(SERVERS)).unwrap();
            std::os::unix::fs::symlink("other.json", p.0.join(SERVERS)).unwrap();
            assert_eq!(p.agents(&[], 0)["files"], json!([]));
            assert_eq!(p.read("other.json"), "{}");
        }
    }

    #[test]
    fn a_new_project_has_the_assistant_server() {
        let p = Project::new();
        cli(&p.0, &["make", "project", "demo"], 0);
        let demo = Project(p.0.join("demo"));
        let servers: Value = serde_json::from_str(&demo.read(SERVERS)).unwrap();
        assert_eq!(
            servers["mcpServers"]["kscript"]["args"],
            json!(["mcp", "--env", "local"])
        );
        let notes = demo.read("AGENTS.md");
        assert!(notes.contains(SERVERS));
        // The block is replaced by the full guide, not repeated.
        demo.agents(&[], 0);
        let begin = "<!-- kscript agents: begin -->";
        assert_eq!(demo.read("AGENTS.md").matches(begin).count(), 1);
        assert_eq!(demo.agents(&["--check"], 0)["files"], json!([]));
    }

    #[test]
    fn offline_reference_matches_installed_metadata_and_templates() {
        let p = Project::new();
        p.agents(&[], 0);
        let docs = p.read(LANGUAGE);
        let catalog = cli(&p.0, &["describe"], 0);
        for field in catalog["properties"].as_array().unwrap() {
            assert!(docs.contains(&format!(
                "`{}.{}: {}`",
                field[0].as_str().unwrap(),
                field[1].as_str().unwrap(),
                field[2].as_str().unwrap()
            )));
        }
        for method in catalog["methods"].as_array().unwrap() {
            let args = vec!["_"; method[2].as_u64().unwrap() as usize].join(", ");
            assert!(docs.contains(&format!(
                "`{}->{}({args}): {}`",
                method[0].as_str().unwrap(),
                method[1].as_str().unwrap(),
                method[3].as_str().unwrap()
            )));
        }
        let calls = docs
            .split_once("```json\n")
            .unwrap()
            .1
            .split_once("```")
            .unwrap()
            .0;
        assert_eq!(
            serde_json::from_str::<Value>(calls).unwrap(),
            catalog["calls"]
        );
        let cli_page = p.read(COMMANDS);
        for template in cli(&p.0, &["make", "--list"], 0)["templates"]
            .as_array()
            .unwrap()
        {
            assert!(cli_page.contains(template["path"].as_str().unwrap()));
            assert!(cli_page.contains(template["description"].as_str().unwrap()));
        }
        for command in cli(&p.0, &["context"], 0)["commands"].as_array().unwrap() {
            assert!(cli_page.contains(&format!("## `{}`", command.as_str().unwrap())));
        }
        fs::remove_file(p.0.join(COMMANDS)).unwrap();
        assert_eq!(p.agents(&["--check"], 1)["files"], json!([COMMANDS]));
        assert!(!p.0.join(COMMANDS).exists());
    }

    #[test]
    fn checked_graph_uses_imports_and_contracts_without_leaking_literals_or_running_code() {
        let p = Project::new();
        p.write("kscript.json", r#"{"schemaVersion":1,"main":"start.kscript","dependencies":{"sample/store":{"path":"vendor/store"}}}"#);
        p.write(
            "start.kscript",
            "import './model.kscript' as model\nfn main() { throw Unexpected 'Entry executed' }",
        );
        p.write("model.kscript", "import 'sample/store' as store\nexport fn count(): int => store.total()\nfn hidden() => 4");
        p.write("vendor/store/kscript.json", r#"{"schemaVersion":1,"name":"sample/store","version":"1.0.0","kind":"library","exports":{".":"src/index.kscript"},"parts":["src/types.kscript"]}"#);
        p.write(
            "vendor/store/src/types.kscript",
            r#"export enum State { Open, Closed }
export interface Ticket { state: State }
export type Count with [int] { min: 0 }
export const label: string = "omit-secret"
"#,
        );
        let library = r#"// omit-comment
export fn total(): int => 4
export fn route((add: string | remove: string)?, test?: bool, path: string = "omit-default"): string => path
fn hidden() => 1
"#;
        p.write("vendor/store/src/index.kscript", library);
        p.write("unrelated.kscript", "invalid @@@");
        p.agents(&[], 0);
        let app = p.read(INDEX);
        let packages = p.read(PACKAGES);
        for text in [
            "fn main()",
            "model.kscript",
            "fn count(): int",
            "sample/store",
        ] {
            assert!(app.contains(text), "{app}");
        }
        for text in [
            "sample/store",
            "vendor/store/src/types.kscript",
            "enum State { Open, Closed }",
            "interface Ticket { state: State }",
            "type Count with [int]",
            "const label: string",
            "fn total(): int",
            "fn route((add: string | remove: string)?, test?: bool, path: string = …): string",
        ] {
            assert!(packages.contains(text), "{text}\n{packages}");
        }
        for text in [
            "omit-",
            "hidden",
            "assert",
            "unrelated",
            p.0.to_str().unwrap(),
        ] {
            assert!(!app.contains(text) && !packages.contains(text));
        }
        cli(&p.0, &["lock"], 0);
        p.write(
            "vendor/store/src/index.kscript",
            &library.replace("total()", "total(value: int = 0)"),
        );
        assert_eq!(p.agents(&[], 3)["code"], "KS_LOCK_DRIFT");
        assert_eq!(p.read(PACKAGES), packages);
        p.write("start.kscript", "echo 1");
        cli(&p.0, &["lock"], 0);
        p.agents(&[], 0);
        assert!(!p.read(PACKAGES).contains("sample/store"));
    }

    #[test]
    fn fenced_examples_and_crlf_notes_remain_verbatim() {
        let p = Project::new();
        let notes = "See `<!-- kscript agents: end -->`.\r\n~~~md\r\n<!-- kscript agents: begin -->\r\nKeep me\r\n<!-- kscript agents: end -->\r\n~~~\r\n";
        p.write("AGENTS.md", notes);
        let preview = p.agents(&["--print"], 0);
        let block = preview["section"].as_str().unwrap().replace('\n', "\r\n");
        p.agents(&[], 0);
        assert_eq!(p.read("AGENTS.md"), format!("{notes}\r\n{block}"));
        p.agents(&["--check"], 0);
        let broken = "Hand-written\n````md\n```\n";
        let suffix = format!("{block}{broken}");
        p.write("AGENTS.md", &suffix);
        assert_eq!(p.agents(&[], 3)["code"], "KS_AGENTS");
        assert_eq!(p.read("AGENTS.md"), suffix);
        p.write("AGENTS.md", broken);
        assert_eq!(p.agents(&[], 3)["code"], "KS_AGENTS");
        assert_eq!(p.read("AGENTS.md"), broken);
    }

    #[test]
    fn malformed_input_and_unmanaged_files_are_never_replaced() {
        let p = Project::new();
        for args in [
            vec!["--check", "--print"],
            vec!["--check", "--check"],
            vec!["--bad"],
            vec![".", "."],
            vec![""],
        ] {
            assert_eq!(p.agents(&args, 2)["code"], "KS_USAGE");
        }
        assert_eq!(
            p.agents(&["--env", "prod"], 3)["code"],
            "KS_TOOL_ENVIRONMENT"
        );
        for text in [
            "<!-- kscript agents: begin -->",
            "<!-- kscript agents: end -->\n<!-- kscript agents: begin -->",
            "text <!-- kscript agents: begin -->\n<!-- kscript agents: end -->",
            "<!-- kscript agents: begin -->\n<!-- kscript agents: end -->\n<!-- kscript agents: end -->",
        ] {
            p.write("AGENTS.md", text);
            assert_eq!(p.agents(&[], 3)["code"], "KS_AGENTS");
            assert_eq!(p.read("AGENTS.md"), text);
        }
        assert!(!p.0.join(".kscript").exists());
        p.write("AGENTS.md", "Keep this");
        p.write(COMMANDS, "unmanaged");
        assert_eq!(p.agents(&[], 3)["code"], "KS_AGENTS");
        assert_eq!(p.read(COMMANDS), "unmanaged");
        assert!(!p.0.join(INDEX).exists());
        p.write("start.kscript", "echo missingName");
        p.agents(&[], 3);
        p.write("kscript.json", "{");
        assert_eq!(p.agents(&[], 3)["code"], "KS_MANIFEST");
        assert_eq!(p.read("AGENTS.md"), "Keep this");
    }

    #[cfg(unix)]
    #[test]
    fn existing_notes_keep_their_permissions_and_read_only_notes_block_refresh() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let p = Project::new();
        p.write("AGENTS.md", "Team notes");
        let notes = p.0.join("AGENTS.md");
        fs::set_permissions(&notes, fs::Permissions::from_mode(0o440)).unwrap();
        assert_eq!(p.agents(&[], 3)["code"], "KS_AGENTS");
        assert_eq!(p.read("AGENTS.md"), "Team notes");
        assert!(!p.0.join(INDEX).exists());
        fs::set_permissions(&notes, fs::Permissions::from_mode(0o640)).unwrap();
        p.agents(&[], 0);
        assert_eq!(notes.metadata().unwrap().mode() & 0o777, 0o640);
    }

    #[cfg(unix)]
    #[test]
    fn linked_inputs_and_outputs_are_rejected_before_writes() {
        use std::os::unix::fs::symlink;
        let other = Project::new();
        other.write("AGENTS.md", "untouched");
        let p = Project::new();
        symlink(&other.0, p.0.join("alias")).unwrap();
        p.agents(&["alias/"], 3);
        symlink(other.0.join("AGENTS.md"), p.0.join("AGENTS.md")).unwrap();
        p.agents(&[], 3);
        assert!(!p.0.join(".kscript").exists());
        assert_eq!(other.read("AGENTS.md"), "untouched");
        let p = Project::new();
        symlink(&other.0, p.0.join(".kscript")).unwrap();
        p.agents(&[], 3);
        assert!(!p.0.join("AGENTS.md").exists());
        assert!(!other.0.join("agents").exists());
        let p = Project::new();
        symlink(&other.0, p.0.join("linked")).unwrap();
        p.write("start.kscript", "import './linked/start.kscript' as other");
        p.agents(&["--print"], 3);
        assert!(!p.0.join(".kscript").exists());
        let p = Project::new();
        fs::hard_link(other.0.join("AGENTS.md"), p.0.join("AGENTS.md")).unwrap();
        p.agents(&[], 0);
        assert_eq!(other.read("AGENTS.md"), "untouched");
    }
}
