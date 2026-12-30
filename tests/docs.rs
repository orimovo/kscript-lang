//! `kscript docs`: host checks with a stub renderer, the real kscript/docs
//! pages against `describe`, and absence from builds without the feature.
#[cfg(feature = "docs")]
use crate::support;
use serde_json::Value;
#[cfg(feature = "docs")]
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_kscript"))
}

pub(super) fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kscript-docs-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Only the full host run supplies a fresh per-job directory. The two
/// nextest processes can arrive in either order, or run independently.
#[cfg(feature = "docs")]
pub(super) fn real_site(catalogue: &Path, local: &Path) -> PathBuf {
    let root = std::env::var_os("KSCRIPT_TEST_DOCS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| local.to_owned());
    fs::create_dir_all(&root).unwrap();
    let lock = fs::File::create(root.join("export.lock")).unwrap();
    lock.lock().unwrap();
    let site = root.join("site");
    if !site.exists() {
        let staging = root.join(format!("export-{}", std::process::id()));
        let output = cli()
            .arg("docs")
            .arg("--export")
            .arg(&staging)
            .args(["--env", "dev", "--json"])
            .env("KSCRIPT_CATALOG", catalogue)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        fs::rename(staging, &site).unwrap();
    }
    site
}

fn json_out(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
}

#[cfg(not(feature = "docs"))]
#[test]
fn builds_without_the_feature_have_no_docs_command() {
    let output = cli().args(["docs", "--json"]).output().unwrap();
    assert_eq!(json_out(&output)["diagnostics"][0]["code"], "KS_USAGE");
    let context = json_out(&cli().args(["context", "--json"]).output().unwrap());
    let commands = context["result"]["commands"].as_array().unwrap();
    assert!(!commands.iter().any(|c| c == "docs"));
}

#[cfg(feature = "docs")]
mod host {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::process::Stdio;

    /// A catalogue holding only a stub kscript/docs.
    fn stub(name: &str, source: &str) -> (PathBuf, PathBuf) {
        let dir = scratch(name);
        let manifest = json!({"schemaVersion":1,"name":"kscript/docs","kind":"library","version":"0.1.0",
            "exports":{".":"src/index.kscript"},"dependencies":{},"capabilities":[]});
        let catalogue = json!({"schemaVersion":1,"files":{
            "kscript-docs/kscript.json": manifest.to_string(),
            "kscript-docs/src/index.kscript": source,
        }});
        let path = dir.join("kscript-libraries-v1.json");
        fs::write(&path, catalogue.to_string()).unwrap();
        (dir, path)
    }

    const GOOD: &str = r#"
export fn routes(site: map): list => [{path: "/", chapter: "overview"}, {path: "/quickstart/", chapter: "quickstart"}, {path: "/quickstart.md", chapter: ""}, {path: "/assets/x.css", chapter: ""}, {path: "/gone/", chapter: ""}]
export fn page(site: map, path: string, text: string): string => path == "/quickstart.md" ? "quick\u001b[31m\u0007\u202e" : "{path}|{text}|{site.libraries.length}|{site.hidden.length}|{site.options.published}"
"#;

    fn docs(catalogue: &Path, args: &[&str]) -> Output {
        cli()
            .arg("docs")
            .args(args)
            .args(["--env", "dev", "--json"])
            .env("KSCRIPT_CATALOG", catalogue)
            .output()
            .unwrap()
    }

    fn code(output: &Output) -> Value {
        json_out(output)["diagnostics"][0]["code"].clone()
    }

    #[test]
    fn export_writes_only_validated_routes_with_known_chapters() {
        let (dir, catalogue) = stub("export", GOOD);
        let out = dir.join("site");
        let output = docs(&catalogue, &["--export", out.to_str().unwrap()]);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(json_out(&output)["result"]["pages"], 5);
        let page = fs::read_to_string(out.join("quickstart/index.html")).unwrap();
        assert!(
            page.starts_with("/quickstart/|# ") && page.ends_with("|0|0|false"),
            "{page}"
        );
        assert!(out.join("assets/x.css").is_file());
        // A second export never writes into existing content.
        assert_eq!(
            code(&docs(&catalogue, &["--export", out.to_str().unwrap()])),
            "KS_DOCS_EXPORT"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    /// Coloured, the examples of all these libraries are too much for one value.
    #[test]
    fn each_page_gets_the_colours_of_its_own_examples() {
        let source = r#"
export fn grammar(): map => {scopeName: "source.kscript", patterns: [{match: "a", name: "x"->repeat(2000)}]}
export fn routes(site: map): list {
    var all = [{path: "/lib/", chapter: ""}, {path: "/quickstart/", chapter: "quickstart"}]
    for library in site.libraries { all = all->push({path: "/lib/" + library.name->after("/") + "/", chapter: ""}) }
    return all
}
export fn page(site: map, path: string, text: string): string => site.highlight->keys()->join("|")
"#;
        let (dir, path) = stub("colours", source);
        let mut catalogue: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let example = |n: usize| format!("a{n}{}", " a".repeat(99));
        for n in 0..8 {
            let manifest = json!({"schemaVersion":1,"name":format!("kscript/lib{n}"),"kind":"library","version":"0.1.0",
                "exports":{".":"src/index.kscript"},"dependencies":{},"capabilities":[]});
            let library = format!(
                "/// One.\n/// ```kscript\n/// {}\n/// ```\nexport fn one(): int => 1\n",
                example(n)
            );
            catalogue["files"][format!("kscript-lib{n}/kscript.json")] =
                json!(manifest.to_string());
            catalogue["files"][format!("kscript-lib{n}/src/index.kscript")] = json!(library);
        }
        fs::write(&path, catalogue.to_string()).unwrap();
        let out = dir.join("site");
        let output = docs(&path, &["--export", out.to_str().unwrap()]);
        assert!(output.status.success(), "{output:?}");
        let page = |name: &str| fs::read_to_string(out.join(name).join("index.html")).unwrap();
        for n in 0..8 {
            assert_eq!(page(&format!("lib/lib{n}")), example(n));
        }
        assert_eq!(page("lib"), "");
        assert!(!page("quickstart").is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn each_page_gets_the_library_descriptions_it_shows() {
        let source = r#"
export fn routes(site: map): list => [{path: "/quickstart/", chapter: "quickstart"}, {path: "/quickstart.md", chapter: "quickstart"}, {path: "/lib/", chapter: ""}, {path: "/lib/one/", chapter: ""}, {path: "/assets/search.json", chapter: ""}, {path: "/reference/", chapter: ""}]
export fn page(site: map, path: string, text: string): string => site.libraries->map(fn(library) => library.name)->join(",")
"#;
        let (dir, path) = stub("descriptions", source);
        let mut catalogue: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let manifest = json!({"schemaVersion":1,"name":"kscript/one","kind":"library","version":"0.1.0",
            "exports":{".":"src/index.kscript"},"dependencies":{},"capabilities":[]});
        catalogue["files"]["kscript-one/kscript.json"] = json!(manifest.to_string());
        catalogue["files"]["kscript-one/src/index.kscript"] = json!("export fn one(): int => 1\n");
        fs::write(&path, catalogue.to_string()).unwrap();
        let out = dir.join("site");
        let output = docs(&path, &["--export", out.to_str().unwrap()]);
        assert!(output.status.success(), "{output:?}");
        let page = |name: &str| fs::read_to_string(out.join(name)).unwrap();
        // A guide page names no library, and a library page shows its own.
        assert_eq!(page("quickstart/index.html"), "");
        assert_eq!(page("lib/one/index.html"), "kscript/one");
        for all in [
            "quickstart.md",
            "lib/index.html",
            "assets/search.json",
            "reference/index.html",
        ] {
            assert_eq!(page(all), "kscript/docs,kscript/one", "{all}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn renderer_routes_cannot_escape_or_name_unknown_chapters() {
        for (name, routes) in [
            ("traversal", r#"[{path: "/../x/", chapter: ""}]"#),
            ("absolute", r#"[{path: "//evil/", chapter: ""}]"#),
            ("hidden", r#"[{path: "/.git/", chapter: ""}]"#),
            ("type", r#"[{path: "/x.svg", chapter: ""}]"#),
            ("font", r#"[{path: "/f.woff2", chapter: ""}]"#),
            ("uppercase", r#"[{path: "/Upper/", chapter: ""}]"#),
            (
                "duplicate",
                r#"[{path: "/", chapter: ""}, {path: "/", chapter: ""}]"#,
            ),
            ("unknown", r#"[{path: "/", chapter: "nope"}]"#),
            ("source", r#"[{path: "/", chapter: "src/index.kscript"}]"#),
        ] {
            let source = format!(
                "export fn routes(site: map): list => {routes}\nexport fn page(site: map, path: string, text: string): string => text"
            );
            let (dir, catalogue) = stub(name, &source);
            let out = dir.join("site");
            let output = docs(&catalogue, &["--export", out.to_str().unwrap()]);
            assert_eq!(code(&output), "KS_DOCS_PAGE", "{name}");
            assert!(!out.exists(), "{name}");
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn hide_removes_pages_and_unmatched_entries_fail() {
        let (dir, catalogue) = stub("hide", GOOD);
        let out = dir.join("site");
        let output = docs(
            &catalogue,
            &[
                "--export",
                out.to_str().unwrap(),
                "--hide",
                "gone,quickstart.md,edit-links",
            ],
        );
        assert!(output.status.success(), "{output:?}");
        assert!(
            !out.join("gone").exists()
                && !out.join("quickstart.md").exists()
                && out.join("quickstart/index.html").is_file()
        );
        for (index, bad) in ["nothing", "/", "a b", "../x", ""].into_iter().enumerate() {
            let out = dir.join(format!("bad{index}"));
            let output = docs(
                &catalogue,
                &["--export", out.to_str().unwrap(), "--hide", bad],
            );
            assert!(
                matches!(code(&output).as_str(), Some("KS_DOCS_CONFIG" | "KS_USAGE")),
                "{bad}"
            );
            assert!(!out.exists());
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn config_accepts_known_keys_and_copies_files_without_links() {
        let (dir, catalogue) = stub("config", GOOD);
        fs::create_dir_all(dir.join("extra/fonts")).unwrap();
        fs::write(dir.join("extra/fonts/A.woff2"), b"font").unwrap();
        fs::write(dir.join("extra/.secret"), b"no").unwrap();
        fs::write(
            dir.join("docs.json"),
            json!({"published": true, "hide": ["gone"], "versions": "https://example.com/v.json",
                   "stylesheet": ["/assets/x.css"], "files": "extra"})
            .to_string(),
        )
        .unwrap();
        let out = dir.join("site");
        let config = dir.join("docs.json");
        let output = docs(
            &catalogue,
            &[
                "--export",
                out.to_str().unwrap(),
                "--config",
                config.to_str().unwrap(),
            ],
        );
        assert!(output.status.success(), "{output:?}");
        assert_eq!(fs::read(out.join("fonts/A.woff2")).unwrap(), b"font");
        assert!(!out.join(".secret").exists() && !out.join("gone").exists());
        assert!(
            fs::read_to_string(out.join("quickstart/index.html"))
                .unwrap()
                .ends_with("|0|1|true")
        );
        // A misspelt key, a bad URL and a linked folder are refused before anything is written.
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("extra"), dir.join("linked")).unwrap();
        for (index, config) in [
            json!({"publised": true}),
            json!({"versions": "javascript:alert(1)"}),
            json!({"versions": "http://example.com/v.json"}),
            json!({"stylesheet": "//evil.example/x.css"}),
            json!({"files": "missing"}),
            #[cfg(unix)]
            json!({"files": "linked"}),
            json!({"hide": [1]}),
        ]
        .into_iter()
        .enumerate()
        {
            let path = dir.join(format!("bad{index}.json"));
            fs::write(&path, config.to_string()).unwrap();
            let out = dir.join(format!("out{index}"));
            let output = docs(
                &catalogue,
                &[
                    "--export",
                    out.to_str().unwrap(),
                    "--config",
                    path.to_str().unwrap(),
                ],
            );
            assert_eq!(code(&output), "KS_DOCS_CONFIG", "{config}");
            assert!(!out.exists(), "{config}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reference_and_print_come_from_the_cli_itself() {
        let (dir, catalogue) = stub("reference", GOOD);
        let reference = json_out(&docs(&catalogue, &["--reference"]));
        let result = &reference["result"];
        let commands = result["commands"].as_array().unwrap();
        for name in ["docs", "run", "describe"] {
            assert!(commands.iter().any(|c| c["name"] == name), "{name}");
        }
        assert!(
            result["errors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["code"] == "KS_DOCS_CONFIG")
        );
        assert!(!result["language"]["methods"].as_array().unwrap().is_empty());
        assert!(
            result["flags"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f == "--export")
        );
        let list = json_out(&docs(&catalogue, &["--print"]));
        assert!(
            list["result"]["pages"]
                .as_str()
                .unwrap()
                .contains("quickstart")
        );
        let chapter = json_out(&docs(&catalogue, &["--print", "quickstart"]));
        assert!(
            chapter["result"]["markdown"]
                .as_str()
                .unwrap()
                .starts_with("# ")
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn renderer_cannot_print_reach_the_host_or_import_undeclared_packages() {
        for (name, source, expected) in [
            (
                "echo",
                "export fn routes(site: map): list { echo 1; return [] }\nexport fn page(site: map, path: string, text: string): string => text",
                "KS_OUTPUT",
            ),
            (
                "host",
                "export fn routes(site: map): list => [hostRead(\"/etc/passwd\")]\nexport fn page(site: map, path: string, text: string): string => text",
                "KS_CALL",
            ),
            (
                "import",
                "import \"kscript/io\" as io\nexport fn routes(site: map): list => []\nexport fn page(site: map, path: string, text: string): string => text",
                "KS_IMPORT",
            ),
            (
                "body",
                "let x = 1\nexport fn routes(site: map): list => []\nexport fn page(site: map, path: string, text: string): string => text",
                "KS_MODULE_BODY",
            ),
        ] {
            let (dir, catalogue) = stub(name, source);
            assert_eq!(
                code(&docs(&catalogue, &["--quickstart"])),
                expected,
                "{name}"
            );
            fs::remove_dir_all(dir).unwrap();
        }
    }

    /// A declared dependency on a reviewed host adapter must not give the
    /// renderer file or process access.
    #[test]
    fn renderer_cannot_depend_on_a_reviewed_host_adapter() {
        let Some((_, data)) = support::catalogue() else {
            return;
        };
        let (dir, path) = stub(
            "adapter",
            "import \"kscript/io\" as io\nexport fn routes(site: map): list => []\nexport fn page(site: map, path: string, text: string): string => text",
        );
        let mut catalogue: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        for (key, value) in data["files"].as_object().unwrap() {
            if key.starts_with("kscript-io/") {
                catalogue["files"][key] = value.clone();
            }
        }
        let mut manifest: Value = serde_json::from_str(
            catalogue["files"]["kscript-docs/kscript.json"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        manifest["dependencies"] = json!({"kscript/io": {"shared": true}});
        catalogue["files"]["kscript-docs/kscript.json"] = json!(manifest.to_string());
        fs::write(&path, catalogue.to_string()).unwrap();
        assert_eq!(code(&docs(&path, &["--quickstart"])), "KS_HOST");
        fs::remove_dir_all(dir).unwrap();
    }

    /// The offsets of a declaration in a part point into the part. Read in
    /// the entry file they give other text, or end inside a letter.
    #[test]
    fn describe_reads_a_doc_comment_in_the_part_that_declares_it() {
        let dir = scratch("parts");
        let manifest = json!({"schemaVersion":1,"name":"kscript/split","kind":"library","version":"0.1.0",
            "exports":{".":"src/index.kscript"},"parts":["src/types.kscript"],"dependencies":{},"capabilities":[]});
        // `Place` starts at byte 25 of its part. In the entry file that byte is
        // inside a two-byte letter.
        let part = "/// Where it is..\nexport struct Place { x: int = 0 }\n";
        let entry = format!(
            "//{}\n/// How far.\nexport fn far(): int => 1\n",
            "\u{122}".repeat(200)
        );
        let catalogue = json!({"schemaVersion":1,"files":{
            "kscript-split/kscript.json": manifest.to_string(),
            "kscript-split/src/index.kscript": entry,
            "kscript-split/src/types.kscript": part,
        }});
        let path = dir.join("kscript-libraries-v1.json");
        fs::write(&path, catalogue.to_string()).unwrap();
        let output = cli()
            .args(["describe", "kscript/split", "--env", "dev", "--json"])
            .env("KSCRIPT_CATALOG", &path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let result = json_out(&output)["result"].clone();
        let docs = |name: &str| {
            let functions = result["functions"].as_array().unwrap();
            let found = functions.iter().find(|f| f["name"] == name);
            found.unwrap_or_else(|| panic!("{result}"))["docs"].clone()
        };
        assert!(docs("Place").as_str().unwrap().starts_with("Where it is"));
        assert!(docs("far").as_str().unwrap().starts_with("How far"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn quickstart_strips_terminal_control_characters() {
        let (dir, catalogue) = stub("quickstart", GOOD);
        let output = cli()
            .args(["docs", "--quickstart", "--env", "dev"])
            .env("KSCRIPT_CATALOG", &catalogue)
            .output()
            .unwrap();
        assert!(output.status.success());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(
            !text
                .chars()
                .any(|c| c == '\u{1b}' || c == '\u{7}' || c == '\u{202e}')
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn production_environment_is_refused() {
        let (dir, catalogue) = stub("prod", GOOD);
        let output = cli()
            .args(["docs", "--quickstart", "--env", "prod", "--json"])
            .env("KSCRIPT_CATALOG", &catalogue)
            .output()
            .unwrap();
        assert_eq!(code(&output), "KS_TOOL_ENVIRONMENT");
        fs::remove_dir_all(dir).unwrap();
    }

    fn get(port: &str, path: &str, host: &str) -> String {
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        write!(stream, "GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        text
    }

    #[test]
    fn server_listens_on_loopback_and_checks_host_and_path() {
        let (dir, catalogue) = stub("serve", GOOD);
        /// Stops the server, also when an assertion ends the test.
        struct Server(std::process::Child);
        impl Drop for Server {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let mut child = Server(
            cli()
                .args(["docs", "--port", "0", "--env", "dev"])
                .env("KSCRIPT_CATALOG", &catalogue)
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let mut line = String::new();
        BufReader::new(child.0.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let port = line
            .trim()
            .strip_prefix("http://127.0.0.1:")
            .and_then(|s| s.strip_suffix('/'))
            .unwrap()
            .to_owned();
        let host = format!("127.0.0.1:{port}");
        let ok = get(&port, "/quickstart/?q=1", &host);
        assert!(ok.starts_with("HTTP/1.1 200"));
        assert!(ok.contains("Content-Security-Policy: default-src 'none'"));
        assert!(ok.contains("X-Content-Type-Options: nosniff"));
        assert!(get(&port, "/assets/x.css", &format!("localhost:{port}")).contains("text/css"));
        assert!(get(&port, "/", "attacker.example").starts_with("HTTP/1.1 400"));
        assert!(get(&port, "/../../etc/passwd", &host).starts_with("HTTP/1.1 400"));
        assert!(get(&port, "/missing/", &host).starts_with("HTTP/1.1 404"));
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        let _ = stream.write_all(
            format!(
                "GET / HTTP/1.1\r\nHost: {host}\r\nX: {}\r\n\r\n",
                "a".repeat(20000)
            )
            .as_bytes(),
        );
        let mut text = String::new();
        let _ = stream.read_to_string(&mut text);
        assert!(text.starts_with("HTTP/1.1 431"));
        // The answer is still there for a client that reads it late. A server
        // that closes with a request unread resets the connection, which takes
        // the answer with it.
        for (request, status) in [
            (
                format!("GET / HTTP/1.1\r\nHost: {host}\r\nX: {}", "a".repeat(40000)),
                "431",
            ),
            (
                format!(
                    "POST / HTTP/1.1\r\nHost: {host}\r\n\r\n{}",
                    "a".repeat(40000)
                ),
                "405",
            ),
        ] {
            let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
            stream.write_all(request.as_bytes()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(300));
            let mut text = String::new();
            stream.read_to_string(&mut text).unwrap();
            assert!(text.starts_with(&format!("HTTP/1.1 {status}")), "{text}");
        }
        // A client that keeps its end open does not keep the server.
        let mut open = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        open.write_all(format!("POST / HTTP/1.1\r\nHost: {host}\r\n\r\nrest").as_bytes())
            .unwrap();
        assert!(get(&port, "/", &host).starts_with("HTTP/1.1 200"));
        drop(child);
        fs::remove_dir_all(dir).unwrap();
    }

    fn escape(text: &str) -> String {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&#39;")
    }

    fn signature(f: &Value) -> String {
        let params = f["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                format!(
                    "{}{}: {}{}",
                    p["name"].as_str().unwrap(),
                    if p["optional"] == true { "?" } else { "" },
                    p["type"].as_str().unwrap(),
                    if p["default"] == true { " = …" } else { "" }
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let result = f["result"]
            .as_str()
            .map_or(String::new(), |r| format!(": {r}"));
        format!("fn {}({params}){result}", f["name"].as_str().unwrap())
    }

    /// `@param` text joins its typed parameter and never replaces the list.
    #[test]
    fn describe_keeps_every_typed_parameter() {
        let manifest = json!({"schemaVersion":1,"name":"kscript/page","kind":"library",
            "version":"0.1.0","exports":{".":"src/index.kscript"},"dependencies":{},
            "capabilities":[]})
        .to_string();
        let source = "/// One parameter has docs.\n\
            ///\n\
            /// - second: the other one\n\
            export fn partly(first: string, second: int = 1): string => first\n\
            /// No parameter has docs.\n\
            export fn plain(value: string): string => value\n";
        let catalogue = json!({"schemaVersion":1,"files":{
            "kscript-page/kscript.json": manifest,
            "kscript-page/src/index.kscript": source,
        }});
        let dir = scratch("describe-params");
        let path = dir.join("kscript-libraries-v1.json");
        fs::write(&path, catalogue.to_string()).unwrap();
        let output = cli()
            .args(["describe", "kscript/page", "--json"])
            .env("KSCRIPT_CATALOG", &path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let described = json_out(&output)["result"].clone();
        let shape = |name: &str| {
            described["functions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|f| f["name"] == name)
                .unwrap()["parameters"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| {
                    (
                        p["name"].as_str().unwrap().to_owned(),
                        p["type"].as_str().unwrap().to_owned(),
                        p["default"] == true,
                        p["docs"].is_string(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let row = |name: &str, kind: &str, default, docs| {
            (name.to_owned(), kind.to_owned(), default, docs)
        };
        assert_eq!(
            shape("partly"),
            [
                row("first", "string", false, false),
                row("second", "int", true, true)
            ]
        );
        assert_eq!(shape("plain"), [row("value", "string", false, false)]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn describe_lists_exported_add_ons() {
        let manifest = json!({"schemaVersion":1,"name":"kscript/page","kind":"library",
            "version":"0.1.0","exports":{".":"src/index.kscript"},"dependencies":{},
            "capabilities":[]})
        .to_string();
        let source = "/// Tries again.\n\
            ///\n\
            /// - times: how often\n\
            /// ```kscript\n\
            /// fn f(): int->again(2) => 1\n\
            /// ```\n\
            export modifier again<T>(times: int = 73) on fn(..): T => next()\n\
            export modifier only on fn()\n\
            modifier own<T> on fn(..): T => next()\n";
        let catalogue = json!({"schemaVersion":1,"files":{
            "kscript-page/kscript.json": manifest,
            "kscript-page/src/index.kscript": source,
        }});
        let dir = scratch("describe-add-ons");
        let path = dir.join("kscript-libraries-v1.json");
        fs::write(&path, catalogue.to_string()).unwrap();
        let output = cli()
            .args(["describe", "kscript/page", "--json"])
            .env("KSCRIPT_CATALOG", &path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let described = json_out(&output)["result"].clone();
        let [again] = described["addOns"].as_array().unwrap().as_slice() else {
            panic!("{described}");
        };
        assert_eq!(again["name"], "again");
        assert_eq!(again["on"], "fn(..): T");
        assert_eq!(again["examples"].as_array().unwrap().len(), 1);
        let times = &again["parameters"][0];
        assert_eq!(
            (&times["type"], &times["default"]),
            (&json!("int"), &json!(true))
        );
        assert!(times["docs"].is_string());
        assert!(!described.to_string().contains("73"));
        fs::remove_dir_all(dir).unwrap();
    }

    /// Only a test may ask the app, and its library still has a page.
    #[test]
    fn describe_reads_a_library_that_only_tests_may_use() {
        let manifest = json!({"schemaVersion":1,"name":"kscript/test-app","kind":"library",
            "version":"0.1.0","exports":{".":"src/index.kscript"},"dependencies":{},
            "capabilities":[]})
        .to_string();
        let catalogue = json!({"schemaVersion":1,"files":{
            "kscript-test-app/kscript.json": manifest,
            "kscript-test-app/src/index.kscript":
                "export fn ask(request: map): map => hostTestRequest(request)\n",
        }});
        let dir = scratch("describe-test-app");
        let path = dir.join("kscript-libraries-v1.json");
        fs::write(&path, catalogue.to_string()).unwrap();
        let output = cli()
            .args(["describe", "kscript/test-app", "--json"])
            .env("KSCRIPT_CATALOG", &path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(json_out(&output)["result"]["functions"][0]["name"], "ask");
        fs::remove_dir_all(dir).unwrap();
    }

    /// `describe` lowers `view` blocks the way a normal load does.
    #[test]
    fn describe_lowers_view_declarations() {
        let manifest = |name: &str, dependencies: Value| {
            json!({"schemaVersion":1,"name":name,"kind":"library","version":"0.1.0",
                "exports":{".":"src/index.kscript"},"dependencies":dependencies,"capabilities":[]})
            .to_string()
        };
        let view = "export sealed type Html with [string] {}\n\
            export fn escapeValue(value: any): string => \"{value}\"\n";
        let page = "import \"kscript/view\" as view\n\
            view Hidden(title: string) {\n    ```html\n<p>{title}</p>\n    ```\n}\n\
            export view Card(title: string) {\n    ```html\n<b>{title}</b>\n    ```\n}\n\
            export fn show(title: string): view.Html => Hidden(title)\n";
        let catalogue = json!({"schemaVersion":1,"files":{
            "kscript-view/kscript.json": manifest("kscript/view", json!({})),
            "kscript-view/src/index.kscript": view,
            "kscript-page/kscript.json": manifest("kscript/page", json!({"kscript/view":{}})),
            "kscript-page/src/index.kscript": page,
        }});
        let dir = scratch("describe-view");
        let path = dir.join("kscript-libraries-v1.json");
        fs::write(&path, catalogue.to_string()).unwrap();
        let output = cli()
            .args(["describe", "kscript/page", "--json"])
            .env("KSCRIPT_CATALOG", &path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let described = json_out(&output)["result"].clone();
        let functions = described["functions"].as_array().unwrap();
        let names: Vec<_> = functions
            .iter()
            .map(|f| f["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Card", "show"]);
        for function in functions {
            assert_eq!(function["result"], "view.Html");
            assert_eq!(function["requires"], json!([]));
        }
        fs::remove_dir_all(dir).unwrap();
    }

    /// `members` carries the same names as `fields`: a `private` field is in
    /// neither, a `private set` one is in both.
    #[test]
    fn describe_omits_private_members() {
        let manifest = json!({"schemaVersion":1,"name":"kscript/page","kind":"library",
            "version":"0.1.0","exports":{".":"src/index.kscript"},"dependencies":{},
            "capabilities":[]})
        .to_string();
        let source = "export struct Account {\n\
            \x20   owner: string\n\
            \x20   /// Documented and still private.\n\
            \x20   secret?: private string\n\
            \x20   balance: private set int = 0\n\
            }\n";
        let catalogue = json!({"schemaVersion":1,"files":{
            "kscript-page/kscript.json": manifest,
            "kscript-page/src/index.kscript": source,
        }});
        let dir = scratch("describe-private");
        let path = dir.join("kscript-libraries-v1.json");
        fs::write(&path, catalogue.to_string()).unwrap();
        let output = cli()
            .args(["describe", "kscript/page", "--json"])
            .env("KSCRIPT_CATALOG", &path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let account = json_out(&output)["result"]["types"][0].clone();
        let members: Vec<_> = account["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["name"].as_str().unwrap())
            .collect();
        assert_eq!(members, ["owner", "balance"]);
        assert!(account["fields"]["secret"].is_null());
        fs::remove_dir_all(dir).unwrap();
    }

    /// Every installed library has a page, and each exported function's
    /// signature there is the one `kscript describe kscript/NAME` reports.
    #[test]
    fn library_pages_match_describe() {
        let Some((path, data)) = support::catalogue() else {
            return;
        };
        let dir = scratch("real");
        let mut names = data["files"]
            .as_object()
            .unwrap()
            .keys()
            .filter_map(|k| {
                k.strip_suffix("/kscript.json")
                    .and_then(|s| s.strip_prefix("kscript-"))
            })
            .filter(|s| !s.contains('/'))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        names.sort();
        assert!(!names.is_empty());
        // Neither --quickstart nor describe reads the exported files.
        let (out, descriptions) = std::thread::scope(|scope| {
            let site = scope.spawn(|| super::real_site(&path, &dir));
            scope.spawn(|| {
                let quick = cli()
                    .args(["docs", "--quickstart", "--env", "dev"])
                    .env("KSCRIPT_CATALOG", &path)
                    .output()
                    .unwrap();
                assert!(quick.status.success(), "{quick:?}");
            });
            let descriptions = names
                .iter()
                .map(|slug| {
                    let output = cli()
                        .args(["describe", &format!("kscript/{slug}"), "--json"])
                        .env("KSCRIPT_CATALOG", &path)
                        .output()
                        .unwrap();
                    assert!(output.status.success(), "{slug}: {output:?}");
                    output
                })
                .collect::<Vec<_>>();
            (site.join().unwrap(), descriptions)
        });
        let index = fs::read_to_string(out.join("lib/index.html")).unwrap();
        for (slug, described) in names.into_iter().zip(descriptions) {
            assert!(
                index.contains(&format!("href=\"../lib/{slug}/\"")),
                "{slug}"
            );
            let page = fs::read_to_string(out.join(format!("lib/{slug}/index.html"))).unwrap();
            let described = json_out(&described)["result"].clone();
            // The page and `describe` share their data, so compare that data
            // with the source: a declaration with parameters must list some.
            let prefix = format!("kscript-{slug}/");
            let sources = data["files"]
                .as_object()
                .unwrap()
                .iter()
                .filter(|(path, _)| path.starts_with(&prefix) && path.ends_with(".kscript"))
                .filter_map(|(_, source)| source.as_str())
                .collect::<Vec<_>>();
            for f in described["functions"].as_array().unwrap() {
                let opening = format!("export fn {}(", f["name"].as_str().unwrap());
                let takes_parameters = sources.iter().flat_map(|s| s.lines()).any(|line| {
                    line.strip_prefix(&opening)
                        .is_some_and(|rest| !rest.starts_with(')'))
                });
                assert!(
                    !takes_parameters || !f["parameters"].as_array().unwrap().is_empty(),
                    "{slug} {}",
                    f["name"]
                );
                assert!(
                    page.contains(&escape(&signature(f))),
                    "{slug} {}",
                    f["name"]
                );
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

/// The quickstart's app must run as printed.
#[test]
fn quickstart_example_runs() {
    let text = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/quickstart.md"))
        .unwrap()
        .replace("\r\n", "\n");
    let start = text.find("```kscript\n").unwrap() + "```kscript\n".len();
    let source = &text[start..start + text[start..].find("```").unwrap()];
    let dir = scratch("example");
    fs::write(dir.join("main.kscript"), source).unwrap();
    let output = cli()
        .current_dir(&dir)
        .args(["run", "main.kscript", "--json"])
        .output()
        .unwrap();
    let lines = json_out(&output)["result"]["output"]
        .as_str()
        .unwrap_or("")
        .lines()
        .count();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(lines, 2);
    fs::remove_dir_all(dir).unwrap();
}

/// The docs beside a server hold its pipe and end with it, however it ends.
#[cfg(feature = "docs")]
#[test]
fn the_docs_beside_a_server_end_when_its_pipe_closes() {
    use std::io::{BufRead, BufReader};
    crate::support::needs_released_catalogue!();
    let mut docs = cli()
        .args(["docs", "--port", "0"])
        .env("KSCRIPT_DOCS_BESIDE", "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut address = String::new();
    BufReader::new(docs.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    assert!(address.starts_with("http://127.0.0.1:"), "{address}");
    assert!(docs.try_wait().unwrap().is_none());
    drop(docs.stdin.take());
    for _ in 0..300 {
        if docs.try_wait().unwrap().is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let _ = docs.kill();
    panic!("the docs did not end");
}
