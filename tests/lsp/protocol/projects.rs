//! The language server on the files of a project: the mistakes of every file
//! that an open one reaches, and what changes behind its back.
use super::*;
use std::{fs, path::PathBuf};

struct Folder(PathBuf, String);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn new(label: &str, files: &[(&str, &str)]) -> Self {
        let (root, base) = block_workspace(label);
        let folder = Self(root, base);
        for (name, text) in files {
            folder.write(name, text);
        }
        folder
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn uri(&self, name: &str) -> String {
        format!("{}/{name}", self.1)
    }

    fn check(&self, name: &str) -> Vec<(String, String)> {
        let out = cli()
            .current_dir(&self.0)
            .args(["check", name, "--env", "dev", "--json"])
            .output()
            .unwrap();
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        let mistakes = report["diagnostics"].as_array().cloned();
        let mut found: Vec<_> = mistakes
            .unwrap_or_default()
            .iter()
            .map(|e| {
                let file = PathBuf::from(e["file"].as_str().unwrap());
                let file = file.strip_prefix(&self.0).unwrap().to_owned();
                let place = json!([e["code"], e["span"]["line"].as_u64().unwrap() - 1]);
                (file.to_str().unwrap().replace('\\', "/"), place.to_string())
            })
            .collect();
        found.sort();
        found
    }
}

/// A client that says it can watch files, on several folders.
fn watching(folders: &[&Folder]) -> Client {
    let roots: Vec<_> = folders.iter().map(|folder| folder.0.as_path()).collect();
    let mut c = Client::launch_in(&mut cli(), &roots);
    c.send(
        json!({"id":0,"method":"initialize","params":{"capabilities":{
            "workspace":{"didChangeWatchedFiles":{"dynamicRegistration":true}}
        }}}),
    );
    let reply = c.read();
    let operations = &reply["result"]["capabilities"]["workspace"]["fileOperations"];
    for name in ["didCreate", "didRename", "didDelete"] {
        assert_eq!(operations[name], operations["willRename"], "{reply}");
    }
    c.send(json!({"method":"initialized","params":{}}));
    let asked = c.read();
    assert_eq!(asked["method"], "client/registerCapability");
    let registered = &asked["params"]["registrations"][0];
    assert_eq!(registered["method"], "workspace/didChangeWatchedFiles");
    let watchers = registered["registerOptions"]["watchers"]
        .as_array()
        .unwrap();
    assert!(watchers.iter().any(|w| w["globPattern"] == "**/*.kscript"));
    assert!(
        watchers
            .iter()
            .any(|w| w["globPattern"] == "**/kscript.json")
    );
    c.send(json!({"id":asked["id"],"result":null}));
    c
}

impl Client {
    fn events(&mut self, uris: &[&str]) {
        let changes: Vec<_> = uris.iter().map(|uri| json!({"uri":uri,"type":2})).collect();
        self.send(json!({"method":"workspace/didChangeWatchedFiles","params":{"changes":changes}}));
    }

    fn change(&mut self, uri: &str, version: i64, text: &str) {
        self.send(json!({"method":"textDocument/didChange","params":{
            "textDocument":{"uri":uri,"version":version},"contentChanges":[{"text":text}]
        }}));
    }

    fn close(&mut self, uri: &str) {
        self.send(json!({"method":"textDocument/didClose","params":{"textDocument":{"uri":uri}}}));
    }

    /// Nothing more was shown before the answer to a new request.
    fn quiet(&mut self) {
        self.send(json!({"id":77,"method":"workspace/symbol","params":{"query":"zz"}}));
        assert_eq!(self.read()["id"], 77);
    }
}

fn codes(list: &Value) -> Vec<&str> {
    let list = list.as_array().unwrap().iter();
    list.map(|e| e["code"].as_str().unwrap()).collect()
}

const MAIN: &str = "import \"./lib/tax.kscript\" as tax\nlet price: int = \"a\"\nlet rate = tax.round(2.0)\necho rate * 2\necho totl\n";
const TAX: &str = "export fn round(n: float): int => rond(n)\n";

#[test]
fn each_file_an_open_one_reaches_shows_its_mistakes() {
    let folder = Folder::new("reach", &[("main.kscript", MAIN), ("lib/tax.kscript", TAX)]);
    let mut c = watching(&[&folder]);
    let (main, tax) = (folder.uri("main.kscript"), folder.uri("lib/tax.kscript"));
    let mut found = vec![];
    let shown = c.open(&main, MAIN);
    let behind = c.problems(&tax);
    for (file, list) in [("main.kscript", &shown), ("lib/tax.kscript", &behind)] {
        for e in list.as_array().unwrap() {
            assert_eq!(e["severity"], 1);
            let place = json!([e["code"], e["range"]["start"]["line"]]);
            found.push((file.to_owned(), place.to_string()));
        }
    }
    found.sort();
    // The same list as the command, code by code and line by line.
    assert_eq!(found, folder.check("main.kscript"));
    assert_eq!(found.len(), 3);

    // The first correction leaves the others as they were.
    c.change(&main, 2, &MAIN.replace("\"a\"", "1"));
    assert_eq!(codes(&c.problems(&main)), ["KS_NAME"]);
    c.quiet();
    // The other file is corrected in the editor. The disk is not read.
    assert_eq!(
        c.open(&tax, "export fn round(n: float): int => 1\n"),
        json!([])
    );
    c.change(&tax, 2, "export fn round(n: float): string => \"\"\n");
    assert_eq!(c.problems(&tax), json!([]));
    let list = c.problems(&main);
    assert_eq!(codes(&list).len(), 2, "{list}");
    // Closed without saving, the file on disk counts again.
    c.close(&tax);
    assert_eq!(codes(&c.problems(&tax)), ["KS_CALL"]);
    assert_eq!(codes(&c.problems(&main)), ["KS_NAME"]);
    // Nothing open reaches it now.
    c.close(&main);
    assert_eq!(c.problems(&main), json!([]));
    assert_eq!(c.problems(&tax), json!([]));
    c.finish();
}

#[test]
fn a_quick_fix_works_on_every_mistake() {
    let source =
        "interface P { left: int }\nlet a: P = {lft: 1}\nlet n = 1\nn += 1\nlet b: P = {lef: 1}\n";
    let mut c = Client::start();
    c.initialize();
    let uri = "file:///folder/fixes.kscript";
    let found = c.open(uri, source);
    assert_eq!(found.as_array().unwrap().len(), 3, "{found}");
    for issue in found.as_array().unwrap() {
        let actions = c.request(
            "textDocument/codeAction",
            json!({"textDocument":{"uri":uri},"range":issue["range"],"context":{"only":["quickfix"]}}),
        );
        let edit = &actions[0]["edit"]["changes"][uri][0]["newText"];
        assert!(edit == "left" || edit == "var", "{issue} {actions}");
    }
    c.finish();
}

#[test]
fn a_file_that_is_not_read_is_no_mistake_and_hides_none() {
    let mut c = Client::start();
    c.initialize();
    let main = "file:///folder/main.kscript";
    let text = MAIN.replace("./lib/", "./");
    let list = c.open(main, &text);
    let found: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["code"].as_str().unwrap(), e["severity"].as_u64().unwrap()))
        .collect();
    assert_eq!(
        found,
        [("KS_IMPORT", 3), ("KS_TYPE", 1), ("KS_NAME", 1)],
        "{list}"
    );
    // Opened, it is read, and both files are right about each other.
    let tax = "file:///folder/tax.kscript";
    assert_eq!(codes(&c.open(tax, TAX)), ["KS_CALL"]);
    assert_eq!(codes(&c.problems(main)), ["KS_TYPE", "KS_NAME"]);
    c.close(tax);
    assert_eq!(c.problems(tax), json!([]));
    assert_eq!(codes(&c.problems(main))[0], "KS_IMPORT");
    c.finish();
}

#[test]
fn a_command_that_the_host_answers_is_no_program_with_mistakes() {
    let text = "folder->copy(to: destination, recursive)";
    let folder = Folder::new("host-call", &[("copy.kscript", text)]);
    assert_eq!(folder.check("copy.kscript"), []);
    let mut c = watching(&[&folder]);
    let uri = folder.uri("copy.kscript");
    assert_eq!(c.open(&uri, text), json!([]));
    let wrong = "folder->copy(to: destination, unknown)";
    folder.write("copy.kscript", wrong);
    c.change(&uri, 2, wrong);
    assert_eq!(codes(&c.problems(&uri)), ["KS_LABEL"]);
    c.finish();
}

#[test]
fn files_that_come_and_go_are_followed() {
    let folder = Folder::new("follow", &[("main.kscript", "echo 1\n")]);
    let mut c = watching(&[&folder]);
    let main = folder.uri("main.kscript");
    let new = folder.uri("lib/new.kscript");
    assert_eq!(c.open(&main, "echo 1\n"), json!([]));
    let text = "import \"./lib/new.kscript\" as new\nlet a: string = new.one()\n";
    c.change(&main, 2, text);
    assert_eq!(codes(&c.problems(&main)), ["KS_IMPORT_PATH"]);
    // The file appears. No restart, and its names lead to it.
    folder.write("lib/new.kscript", "export fn one(): int => 1\n");
    c.events(&[&new]);
    assert_eq!(codes(&c.problems(&main)), ["KS_TYPE"]);
    c.change(&main, 3, &text.replace("string", "int"));
    assert_eq!(c.problems(&main), json!([]));
    let definition = c.request("textDocument/definition", point(&main, 1, 18));
    assert_eq!(definition["uri"], new);
    // It changes on disk, and then its name does.
    folder.write("lib/new.kscript", "export fn one(): string => \"\"\n");
    c.events(&[&new]);
    assert_eq!(codes(&c.problems(&main)), ["KS_TYPE"]);
    let renamed = folder.uri("lib/newer.kscript");
    fs::rename(
        folder.0.join("lib/new.kscript"),
        folder.0.join("lib/newer.kscript"),
    )
    .unwrap();
    c.send(json!({"method":"workspace/didRenameFiles","params":{
        "files":[{"oldUri":new,"newUri":renamed}]
    }}));
    assert_eq!(codes(&c.problems(&main)), ["KS_IMPORT_PATH"]);
    c.change(&main, 4, &text.replace("new.kscript", "newer.kscript"));
    assert_eq!(c.problems(&main), json!([]));
    fs::remove_file(folder.0.join("lib/newer.kscript")).unwrap();
    c.send(json!({"method":"workspace/didDeleteFiles","params":{"files":[{"uri":renamed}]}}));
    assert_eq!(codes(&c.problems(&main)), ["KS_IMPORT_PATH"]);
    // Back again, the names lead to it before anything is typed.
    folder.write("lib/newer.kscript", "\nexport fn one(): string => \"\"\n");
    c.events(&[&renamed]);
    assert_eq!(c.problems(&main), json!([]));
    let definition = c.request("textDocument/definition", point(&main, 1, 21));
    assert_eq!(definition, json!({"uri":renamed,"range":span(1, 10, 13)}));
    fs::remove_file(folder.0.join("lib/newer.kscript")).unwrap();
    c.events(&[&renamed]);
    assert_eq!(codes(&c.problems(&main)), ["KS_IMPORT_PATH"]);
    // Many changes at once read the project again.
    folder.write("lib/newer.kscript", "export fn one(): string => \"\"\n");
    let names: Vec<_> = (0..300)
        .map(|n| folder.uri(&format!("lib/x{n}.kscript")))
        .collect();
    let mut names: Vec<_> = names.iter().map(String::as_str).collect();
    names.push(&renamed);
    c.events(&names);
    assert_eq!(c.problems(&main), json!([]));
    c.finish();
}

#[test]
fn unsaved_text_wins_over_an_event() {
    let files = [("main.kscript", MAIN), ("lib/tax.kscript", TAX)];
    let folder = Folder::new("unsaved", &files);
    let mut c = watching(&[&folder]);
    let tax = folder.uri("lib/tax.kscript");
    assert_eq!(
        c.open(&tax, "export fn round(n: float): int => 1\n"),
        json!([])
    );
    folder.write("lib/tax.kscript", "export fn round(\n");
    c.events(&[&tax]);
    c.quiet();
    let main = folder.uri("main.kscript");
    assert_eq!(codes(&c.open(&main, MAIN)), ["KS_TYPE", "KS_NAME"]);
    c.quiet();
    c.finish();
}

#[test]
fn a_client_that_cannot_watch_compares_on_open_and_save() {
    let good = "import \"./lib/tax.kscript\" as tax\necho tax.round(2.0)\n";
    let folder = Folder::new(
        "compare",
        &[
            ("main.kscript", good),
            ("lib/tax.kscript", "export fn round(n: float): int => 1\n"),
        ],
    );
    let mut c = Client::launch_with(&mut cli(), Some(&folder.0));
    assert_eq!(c.initialize()["textDocumentSync"]["save"], true);
    let (main, tax) = (folder.uri("main.kscript"), folder.uri("lib/tax.kscript"));
    assert_eq!(c.open(&main, good), json!([]));
    folder.write("lib/tax.kscript", TAX);
    c.send(json!({"method":"textDocument/didSave","params":{"textDocument":{"uri":main}}}));
    assert_eq!(codes(&c.problems(&tax)), ["KS_CALL"]);
    c.finish();
}

#[test]
fn several_folders_and_projects_are_held() {
    let one = Folder::new(
        "multi-one",
        &[
            ("main.kscript", "echo 1\n"),
            ("nested/kscript.json", "{\"schemaVersion\":1}"),
            (
                "nested/app.kscript",
                "import \"./part.kscript\" as part\necho part.two()\n",
            ),
            ("nested/part.kscript", "export fn two(): int => 2\n"),
        ],
    );
    let two = Folder::new("multi-two", &[("other.kscript", TAX)]);
    let mut c = watching(&[&one, &two]);
    let other = two.uri("other.kscript");
    assert_eq!(codes(&c.open(&other, TAX)), ["KS_CALL"]);
    // The project below the folder is read when one of its files opens.
    let files = c.request("kscript/workspaceFiles", json!({}));
    let part = one.uri("nested/part.kscript");
    assert!(files.get(&part).is_none(), "{files}");
    let text = "import \"./part.kscript\" as part\necho part.two()\n";
    let app = one.uri("nested/app.kscript");
    assert_eq!(c.open(&app, text), json!([]));
    let files = c.request("kscript/workspaceFiles", json!({}));
    assert!(files[&part].is_string(), "{files}");
    c.finish();

    let folders: Vec<_> = (0..9)
        .flat_map(|_| ["--workspace".into(), one.0.clone()])
        .collect();
    let refused = cli()
        .arg("lsp")
        .args(folders)
        .args(["--env", "dev"])
        .output();
    assert_eq!(refused.unwrap().status.code(), Some(2));
}

#[cfg(unix)]
#[test]
fn nothing_outside_the_folder_is_read() {
    use std::os::unix::fs::symlink;
    // The project around the folder was not granted.
    let around = Folder::new(
        "outside",
        &[
            ("kscript.json", "{\"schemaVersion\":1}"),
            ("secret.kscript", "export fn code(): int => totl\n"),
            ("own/main.kscript", "echo 1\n"),
        ],
    );
    symlink(
        around.0.join("secret.kscript"),
        around.0.join("own/link.kscript"),
    )
    .unwrap();
    symlink(&around.0, around.0.join("own/up")).unwrap();
    let own = Folder(around.0.join("own"), format!("{}/own", around.1));
    let mut c = watching(&[&own]);
    let main = own.uri("main.kscript");
    for path in ["../secret.kscript", "./link.kscript", "./up/secret.kscript"] {
        let text = format!("import \"{path}\" as other\necho other.code()\n");
        let list = c.open(&main, &text);
        assert_eq!(codes(&list).len(), 1, "{path}: {list}");
        assert!(codes(&list)[0].starts_with("KS_IMPORT"), "{list}");
        // Neither an event nor a changed folder of the client grants more.
        c.events(&[
            &around.uri("secret.kscript"),
            &own.uri("link.kscript"),
            &own.uri("up/secret.kscript"),
            &format!("{}/../secret.kscript", own.1),
        ]);
        c.send(
            json!({"method":"workspace/didChangeWorkspaceFolders","params":{"event":{
                "added":[{"uri":around.1,"name":"around"}],"removed":[]
            }}}),
        );
        c.quiet();
        c.close(&main);
        assert_eq!(c.problems(&main), json!([]));
    }
    let files = c.request("kscript/workspaceFiles", json!({}));
    assert!(
        files
            .as_object()
            .unwrap()
            .keys()
            .all(|uri| !uri.contains("secret"))
    );
    c.finish();
    std::mem::forget(own);
}

/// Each check of a file with many mistakes takes a while. Keys that are typed
/// meanwhile are checked together.
#[test]
fn keys_typed_during_a_check_are_checked_once() {
    let folder = Folder::new("typed", &[("main.kscript", "echo 1\n")]);
    let mut c = watching(&[&folder]);
    let main = folder.uri("main.kscript");
    let text: String = (0..150).map(|i| format!("echo nope{i}\n")).collect();
    c.send(
        json!({"method":"textDocument/didOpen","params":{"textDocument":{
            "uri":main,"version":1,"languageId":"kscript","text":text
        }}}),
    );
    let start = json!({"line":0,"character":0});
    for version in 2..=60 {
        let key = json!({"range":{"start":start,"end":start},"text":"\n"});
        c.send(json!({"method":"textDocument/didChange","params":{
            "textDocument":{"uri":main,"version":version},"contentChanges":[key]
        }}));
    }
    // An impossible change is skipped, and hides none before it.
    c.send(json!({"method":"textDocument/didChange","params":{
        "textDocument":{"uri":main,"version":61},"contentChanges":[{"range":{"start":start}}]
    }}));
    let mut shown = vec![];
    while shown.last() != Some(&json!(60)) {
        let reply = c.read();
        assert_eq!(reply["params"]["uri"], main);
        shown.push(reply["params"]["version"].clone());
        if shown.last() == Some(&json!(60)) {
            let first = &reply["params"]["diagnostics"][0]["range"]["start"];
            assert_eq!(first["line"], 59);
        }
    }
    assert!(shown.len() < 30, "{shown:?}");
    c.quiet();
    c.finish();
}
