//! What the editor shows for the parity rows of the editor: each test names
//! its row.
use super::*;

/// The completion labels at `▏`, in a file of its own.
fn offered(c: &mut Client, name: &str, marked: &str) -> Vec<String> {
    let (uri, position) = place(c, name, marked);
    let reply = c.request(
        "textDocument/completion",
        json!({"textDocument":{"uri":uri},"position":position}),
    );
    let items = reply["items"].as_array().cloned().unwrap_or_default();
    items
        .iter()
        .map(|item| item["label"].as_str().unwrap().to_owned())
        .collect()
}

/// Opens the file without `▏` and gives the position it marked.
fn place(c: &mut Client, name: &str, marked: &str) -> (String, Value) {
    let (before, after) = marked.split_once('▏').unwrap();
    let uri = format!("untitled:{name}");
    c.open(&uri, &format!("{before}{after}"));
    let line = before.matches('\n').count();
    let character = before.rsplit('\n').next().unwrap().encode_utf16().count();
    (uri, json!({"line":line,"character":character}))
}

fn hovered(c: &mut Client, name: &str, marked: &str) -> String {
    let (uri, position) = place(c, name, marked);
    let reply = c.request(
        "textDocument/hover",
        json!({"textDocument":{"uri":uri},"position":position}),
    );
    reply["contents"]["value"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// 14-076
#[test]
fn a_built_in_method_says_what_it_does() {
    let Some(mut c) = Client::editor() else {
        return;
    };
    let text = hovered(
        &mut c,
        "hover",
        "fn f(names: list) => names->jo▏in(\",\")\n",
    );
    assert!(
        text.starts_with("list->join(separator): string\n\n"),
        "{text}"
    );
    assert!(text.contains("echo [1, 2]->join(\", \")"), "{text}");
    let (uri, position) = place(&mut c, "call", "fn f(names: list) => names->join(▏)\n");
    let help = c.request(
        "textDocument/signatureHelp",
        json!({"textDocument":{"uri":uri},"position":position}),
    );
    assert_eq!(
        help["signatures"][0]["parameters"],
        json!([{"label":"separator"}])
    );
    c.finish();
}

/// 14-147
#[test]
fn a_mistake_links_to_its_explanation() {
    let Some(mut c) = Client::editor() else {
        return;
    };
    let uri = "untitled:code";
    let problems = c.open(uri, "let a = 1\na = 2\n");
    assert_eq!(problems[0]["code"], "KS_IMMUTABLE");
    assert_eq!(
        problems[0]["codeDescription"]["href"],
        "https://kscript.orimovo.co.uk/docs/reference/errors.html#KS_IMMUTABLE"
    );
    assert!(problems[0]["data"]["why"].is_string());
    let text = c.request("textDocument/hover", point(uri, 1, 0));
    let text = text["contents"]["value"].as_str().unwrap();
    assert!(text.contains("\n\nKS_IMMUTABLE: "), "{text}");
    // Away from the mistake there is nothing to explain.
    let text = c.request("textDocument/hover", point(uri, 0, 4));
    assert!(
        !text["contents"]["value"].as_str().unwrap().contains("KS_"),
        "{text}"
    );
    c.finish();
}

const ROW: &str = "struct Row { name: string }\nfn all(): list<Row> => []\n";

/// 14-060 and 12-050
#[test]
fn a_type_the_compiler_works_out_completes_members() {
    let Some(mut c) = Client::editor() else {
        return;
    };
    for (at, marked) in [
        "for a in all() {\n    echo a.▏\n}\n",
        "fn f(rows: list<Row>) => rows->map(fn(r) => r.▏)\n",
        "echo all()->sortBy(.▏)\n",
        "echo all()->filter(.▏)\n",
        "fn f(row: Row) => \"x {row.▏}\"\n",
        "import \"kscript/view\" as view\nfn V(rows: list<Row>) => ```html\n<ul><k:for p in rows><li>{p.▏}</li></k:for></ul>\n```\n",
    ]
    .iter()
    .enumerate()
    {
        let items = offered(&mut c, &format!("member-{at}"), &format!("{ROW}{marked}"));
        assert_eq!(items, ["name"], "{marked}");
    }
    // A number has no fields, and a value with none is not filled in.
    let items = offered(&mut c, "none", "for n in 0..3 {\n    echo n.▏\n}\n");
    assert!(items.is_empty(), "{items:?}");
    c.finish();
}

/// 14-060
#[test]
fn an_empty_place_and_a_text_offer_the_names_in_scope() {
    let Some(mut c) = Client::editor() else {
        return;
    };
    for (at, (marked, wanted)) in [
        ("fn add(one: int, two: int) => one + ▏\n", "two"),
        ("fn f(mail: email) => \"to {▏}\"\n", "mail"),
        ("fn f(mail: email) => \"to {ma▏}\"\n", "mail"),
        ("fn main() {\n  let b = 2\n  ▏\n}\n", "b"),
    ]
    .into_iter()
    .enumerate()
    {
        let items = offered(&mut c, &format!("empty-{at}"), marked);
        assert!(
            items.iter().any(|item| item == wanted),
            "{marked} {items:?}"
        );
    }
    // A plain text has no names.
    let items = offered(&mut c, "plain", "let a = 1\necho \"a ▏\"\n");
    assert!(items.is_empty(), "{items:?}");
    c.finish();
}

/// 14-060
#[test]
fn an_html_block_offers_tags_attributes_and_style_properties() {
    let Some(mut c) = Client::editor() else {
        return;
    };
    for (at, (body, wanted)) in [
        ("<di▏", "div"),
        ("<a hr▏></a>", "href"),
        ("<style>\n.a { col▏ }\n</style>", "color"),
    ]
    .into_iter()
    .enumerate()
    {
        let marked = format!("fn page() => ```html\n{body}\n```\n");
        let items = offered(&mut c, &format!("markup-{at}"), &marked);
        assert!(items.iter().any(|item| item == wanted), "{body} {items:?}");
    }
    let items = offered(&mut c, "text", "fn page() => ```html\n<p>hel▏</p>\n```\n");
    assert!(items.is_empty(), "{items:?}");
    c.finish();
}

/// 09-118
#[test]
fn a_query_on_a_declared_model_shows_its_sql() {
    use std::fs;
    let (root, base) = block_workspace("model-sql");
    let library = format!(
        "{}export const modelSql: string = 'FROM {{table}}'\n\
         export const whereSql: string = 'WHERE {{match}}'\n",
        crate::model_filters::LIB
    );
    let main = "import \"./orm.kscript\" as orm\n\
                orm Book { id: orm.Id, title: string }\n\
                orm Story(table: \"tales\") { id: orm.Id, title: string }\n\
                echo Book->where(title: \"a\")\n\
                echo Story->where(title: \"a\")\n";
    fs::write(root.join("orm.kscript"), library).unwrap();
    fs::write(root.join("main.kscript"), main).unwrap();
    let mut c = Client::launch_with(&mut cli(), Some(&root));
    if c.initialize()["workspaceSymbolProvider"] != true {
        assert!(!cfg!(feature = "ide"), "workspace capabilities absent");
        c.finish();
        fs::remove_dir_all(root).unwrap();
        return;
    }
    let source = format!("{base}/main.kscript");
    assert_eq!(c.open(&source, main), json!([]));
    for (line, column, table) in [(3, 13, "books"), (4, 14, "tales")] {
        let hover = c.request("textDocument/hover", point(&source, line, column));
        let text = hover["contents"]["value"].as_str().unwrap_or_default();
        assert!(
            text.contains(&format!("SELECT * FROM {table}\nWHERE title = ?")),
            "{hover}"
        );
    }
    c.finish();
    fs::remove_dir_all(root).unwrap();
}

/// 14-073
#[test]
fn a_count_above_a_function_includes_the_uses_in_other_files() {
    use std::fs;
    let (root, base) = block_workspace("lens-project");
    let math = "export fn twice(n: int): int => n * 2\nfn once(n: int): int => n\nexport fn thrice(n: int): int => once(n) * 3\n";
    let main = "import \"./math.kscript\" as math\necho math.twice(1)\necho math.twice(2)\n";
    fs::write(root.join("kscript.json"), "{\"schemaVersion\":1}").unwrap();
    fs::write(root.join("math.kscript"), math).unwrap();
    fs::write(root.join("main.kscript"), main).unwrap();
    let mut c = Client::launch_with(&mut cli(), Some(&root));
    if c.initialize()["workspaceSymbolProvider"] != true {
        assert!(!cfg!(feature = "ide"), "workspace capabilities absent");
        c.finish();
        fs::remove_dir_all(root).unwrap();
        return;
    }
    let source = format!("{base}/math.kscript");
    assert_eq!(c.open(&source, math), json!([]));
    let lenses = c.request(
        "textDocument/codeLens",
        json!({"textDocument":{"uri":source}}),
    );
    let text = lenses.to_string();
    assert!(text.contains("2 references"), "{lenses}");
    assert!(text.contains("main.kscript"), "{lenses}");
    assert!(text.contains("1 reference"), "{lenses}");
    c.finish();
    fs::remove_dir_all(root).unwrap();
}

/// The labels that bring their own import, with what each writes.
fn imported(c: &mut Client, uri: &str, position: Value) -> Vec<(String, String)> {
    let reply = c.request(
        "textDocument/completion",
        json!({"textDocument":{"uri":uri},"position":position}),
    );
    let items = reply["items"].as_array().cloned().unwrap_or_default();
    items
        .iter()
        .filter_map(|item| {
            let edit = item["additionalTextEdits"][0]["newText"].as_str()?;
            Some((item["label"].as_str()?.to_owned(), edit.to_owned()))
        })
        .collect()
}

/// 14-061 and 14-071: names come from the scripts of the granted project and
/// from the libraries kscript.json already has, and from nowhere else.
#[test]
fn a_name_from_elsewhere_is_offered_with_its_import() {
    use crate::support::Package;
    use std::fs;
    let (parent, parent_uri) = block_workspace("imports");
    let root = parent.join("app");
    let base = format!("{parent_uri}/app");
    let write = |name: &str, text: &str| {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    for (name, export) in [
        ("acme/badge", "offerDeclared"),
        ("acme/other", "offerUndeclared"),
    ] {
        let source = format!("export fn {export}(): int => 1");
        Package::new(name, "1.0.0")
            .file("src/index.kscript", &source)
            .write_to(&root.join("libraries").join(name.replace('/', "-")));
    }
    let manifest = json!({"schemaVersion": 1, "dependencies": {
        "acme/badge": {"path": "libraries/acme-badge"}}});
    write("kscript.json", &manifest.to_string());
    write(
        "deep/math.kscript",
        "export fn offerLocal(): int => 2\nexport fn offerMethod(self: int): int => self\nexport struct OfferPoint { x: int }\nfn offerPrivate(): int => 3\n",
    );
    // A script that runs something, a test, a hidden folder and another
    // project cannot be imported from.
    write(
        "runs.kscript",
        "export fn offerRunning(): int => 4\necho 1\n",
    );
    write("a.test.kscript", "export fn offerTest(): int => 5\n");
    write(".cache/c.kscript", "export fn offerCached(): int => 6\n");
    write("inner/kscript.json", "{\"schemaVersion\":1}");
    write("inner/i.kscript", "export fn offerInner(): int => 7\n");
    fs::write(
        parent.join("outside.kscript"),
        "export fn offerOutside(): int => 8\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(parent.join("outside.kscript"), root.join("link.kscript"))
            .unwrap();
        std::os::unix::fs::symlink(&parent, root.join("up")).unwrap();
        fs::hard_link(parent.join("outside.kscript"), root.join("hard.kscript")).unwrap();
    }
    write("main.kscript", "echo off\n");

    let mut c = Client::launch_with(&mut cli(), Some(&root));
    if c.initialize()["workspaceSymbolProvider"] != true {
        assert!(!cfg!(feature = "ide"), "workspace capabilities absent");
        c.finish();
        fs::remove_dir_all(parent).unwrap();
        return;
    }
    let source = format!("{base}/main.kscript");
    c.open(&source, "echo offer\n");
    let mut found = imported(&mut c, &source, json!({"line":0,"character":10}));
    found.sort();
    assert_eq!(
        found,
        [
            (
                "offerDeclared()".to_owned(),
                "import \"acme/badge\" { offerDeclared }\n\n".to_owned()
            ),
            (
                "offerLocal()".to_owned(),
                "import \"./deep/math.kscript\" { offerLocal }\n\n".to_owned()
            ),
        ]
    );
    let uri = format!("{base}/typed.kscript");
    write("typed.kscript", "let p: Offer\n");
    c.open(&uri, "let p: Offer\n");
    assert_eq!(
        imported(&mut c, &uri, json!({"line":0,"character":12})),
        [(
            "OfferPoint".to_owned(),
            "import \"./deep/math.kscript\" { OfferPoint }\n\n".to_owned()
        )]
    );
    // An import that is already there takes one more name, in each way of
    // writing it.
    for (at, (import, wanted)) in [
        ("{ OfferPoint }", ", offerLocal"),
        ("as math", " { offerLocal }"),
        ("{\n    OfferPoint,\n}", " offerLocal"),
    ]
    .into_iter()
    .enumerate()
    {
        let uri = format!("{base}/next{at}.kscript");
        let text = format!("import \"./deep/math.kscript\" {import}\necho offerLo\n");
        write(&format!("next{at}.kscript"), &text);
        c.open(&uri, &text);
        let line = text.lines().count() - 1;
        let found = imported(&mut c, &uri, json!({"line":line,"character":12}));
        assert_eq!(
            found,
            [("offerLocal()".to_owned(), wanted.to_owned())],
            "{import}"
        );
    }
    // What is written is a file without a mistake.
    let uri = format!("{base}/applied.kscript");
    let applied = "import \"./deep/math.kscript\" { offerLocal }\n\necho offerLocal()\n";
    write("applied.kscript", applied);
    assert_eq!(c.open(&uri, applied), json!([]));
    // A comment, a text and a new name have none.
    for (at, text) in ["// offer", "echo \"offer", "let offer"].iter().enumerate() {
        let uri = format!("{base}/none{at}.kscript");
        write(&format!("none{at}.kscript"), text);
        c.open(&uri, text);
        let found = imported(&mut c, &uri, json!({"line":0,"character":text.len()}));
        assert!(found.is_empty(), "{text}: {found:?}");
    }
    // The quick fix on an unknown name writes the same line.
    let uri = format!("{base}/fix.kscript");
    write("fix.kscript", "echo offerDeclared()\n");
    let problems = c.open(&uri, "echo offerDeclared()\n");
    let reply = c.request(
        "textDocument/codeAction",
        json!({"textDocument":{"uri":uri},"range":problems[0]["range"],"context":{"diagnostics":[]}}),
    );
    let edits = &reply[0]["edit"]["changes"][&uri];
    assert_eq!(
        edits[0]["newText"], "import \"acme/badge\" { offerDeclared }\n\n",
        "{reply}"
    );
    // Nothing was written: no library added, no lock made.
    assert_eq!(
        fs::read_to_string(root.join("kscript.json")).unwrap(),
        manifest.to_string()
    );
    for lock in ["kscript.dev.lock", "kscript.lock", "kscript.libs.lock"] {
        assert!(!root.join(lock).exists(), "{lock}");
    }
    // A lock that is there is left as it is, whatever it holds.
    write("kscript.dev.lock", "not a lock\n");
    c.open(&format!("{base}/locked.kscript"), "echo offer\n");
    imported(&mut c, &source, json!({"line":0,"character":10}));
    assert_eq!(
        fs::read_to_string(root.join("kscript.dev.lock")).unwrap(),
        "not a lock\n"
    );
    c.finish();
    fs::remove_dir_all(parent).unwrap();
}

/// 02-110 and 14-097: an editor formats each block with the formatter it has
/// for that language, and `kscript fmt` leaves the block as it is written.
#[cfg(feature = "fmt")]
#[test]
fn a_block_names_what_its_formatter_must_keep() {
    let Some(mut c) = Client::editor() else {
        return;
    };
    let uri = "untitled:blocks";
    let source = "let  q = ```sql\nselect  *  from t where id = {id}\n```\n";
    c.open(uri, source);
    let reply = c.request("kscript/formatWithFences", point(uri, 0, 0));
    let text = reply["text"].as_str().unwrap();
    assert!(
        text.contains("select  *  from t where id = {id}\n"),
        "{text}"
    );
    let fence = &reply["fences"][0];
    assert_eq!(fence["language"], "sql");
    assert_eq!(fence["holes"], json!(["{id}"]));
    assert_eq!(fence["length"], 3);
    // Past the limit a block is not offered for formatting.
    let uri = "untitled:crowded";
    let source = format!("let q = ```sql\n{}\n```\n", "?".repeat(1025));
    c.open(uri, &source);
    let reply = c.request("kscript/formatWithFences", point(uri, 0, 0));
    assert_eq!(reply["fences"], json!([]));
    c.finish();
}

/// 14-061: a script's names are read once, and again when its file changes.
#[test]
fn a_script_is_read_again_only_when_it_changes() {
    use std::fs;
    let (root, base) = block_workspace("imports-kept");
    let path = root.join("math.kscript");
    fs::write(&path, "export fn offerFirst(): int => 1\n").unwrap();
    let mut c = Client::launch_with(&mut cli(), Some(&root));
    if c.initialize()["workspaceSymbolProvider"] != true {
        assert!(!cfg!(feature = "ide"), "workspace capabilities absent");
        c.finish();
        fs::remove_dir_all(root).unwrap();
        return;
    }
    let source = format!("{base}/main.kscript");
    fs::write(root.join("main.kscript"), "echo offer\n").unwrap();
    c.open(&source, "echo offer\n");
    let at = json!({"line":0,"character":10});
    let names = |c: &mut Client| -> Vec<String> {
        imported(c, &source, at.clone())
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    };
    assert_eq!(names(&mut c), ["offerFirst()"]);
    // The same size and time: the file is taken as it was, so it was not read.
    let written = fs::metadata(&path).unwrap().modified().unwrap();
    let rewrite = |text: &str| {
        fs::write(&path, text).unwrap();
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(written).unwrap();
    };
    rewrite("export fn offerOther(): int => 1\n");
    assert_eq!(names(&mut c), ["offerFirst()"]);
    // Another size is a changed file.
    rewrite("export fn offerSecond(): int => 1\n");
    assert_eq!(names(&mut c), ["offerSecond()"]);
    c.finish();
    fs::remove_dir_all(root).unwrap();
}

/// 09-117: a migration step takes the tables and columns that the project's
/// migrations make.
#[test]
fn a_migration_names_its_tables_and_columns() {
    use std::fs;
    let (root, base) = block_workspace("migrations");
    let folder = root.join("migrations");
    fs::create_dir_all(&folder).unwrap();
    fs::write(root.join("kscript.json"), "{\"schemaVersion\":1}").unwrap();
    fs::write(
        folder.join("a.kscript"),
        "import \"kscript/migration\" as migration\nexport migration a {\n    create(\"books\") {\n        id()\n        string(\"title\")\n    }\n}\n",
    )
    .unwrap();
    let mut c = Client::launch_with(&mut cli(), Some(&root));
    if c.initialize()["workspaceSymbolProvider"] != true {
        assert!(!cfg!(feature = "ide"), "workspace capabilities absent");
        c.finish();
        fs::remove_dir_all(root).unwrap();
        return;
    }
    let uri = format!("{base}/migrations/b.kscript");
    let text = "import \"kscript/migration\" as migration\nexport migration b {\n    table(\"books\") {\n        renameColumn(\"titel\", \"name\")\n        dropColumn(\"\")\n    }\n}\n";
    let shown = c.open(&uri, text);
    assert!(
        shown.to_string().contains("gives books a column titel"),
        "{shown}"
    );
    let reply = c.request(
        "textDocument/completion",
        json!({"textDocument":{"uri":uri},"position":{"line":4,"character":20}}),
    );
    let labels: Vec<_> = reply["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["id", "name", "title"], "{reply}");
    c.finish();
    fs::remove_dir_all(root).unwrap();
}

/// 03-107: the rules of a drawing take its symbols.
#[test]
fn a_drawing_offers_its_symbols() {
    let Some(mut c) = Client::editor() else {
        return;
    };
    let found = offered(
        &mut c,
        "mask",
        "import \"kscript/mask\" as mask\nlet d = \"x#x\"\nlet m = mask.define(\"a\", d, {▏})\n",
    );
    assert_eq!(found, ["\"#\": ", "x: "]);
    c.finish();
}

/// 07-079
#[cfg(feature = "css")]
#[test]
fn a_stylesheet_is_checked_while_it_is_typed() {
    let Some(mut c) = Client::editor() else {
        return;
    };
    let fine = c.open("untitled:a.ks.css", "a { color: {$brand}; }\n");
    assert_eq!(fine, json!([]));
    let wrong = c.open("untitled:b.ks.css", "a {\n    content: \"open;\n}\n");
    assert_eq!(wrong[0]["code"], "KS_CSS", "{wrong}");
    assert_eq!(wrong[0]["range"]["start"]["line"], 1, "{wrong}");
    // An expression is read, not calculated with stand-in values.
    let choice = c.open(
        "untitled:c.ks.css",
        "a { margin: {$gap * 2}; color: {$dark ? white : #000}; }\n",
    );
    assert_eq!(choice, json!([]));
    let indented = c.open("untitled:d.ks.sass", "a\n  color: {$brand}\n");
    assert_eq!(indented, json!([]));
    let broken = c.open("untitled:e.ks.css", "a { margin: {$gap * }; }\n");
    assert_eq!(broken[0]["code"], "KS_CSS", "{broken}");
    c.finish();
}

/// A formatter's new text is read for its pieces as the block was.
#[test]
fn the_pieces_of_a_new_block_text_are_named() {
    let Some(mut c) = Client::editor() else {
        return;
    };
    let named = |c: &mut Client, text: &str| {
        c.request("kscript/holes", json!({"language":"sql","text":text}))["holes"].clone()
    };
    assert_eq!(named(&mut c, "a {id} b :n"), json!(["{id}", ":n"]));
    assert_ne!(named(&mut c, "a \\{id}"), named(&mut c, "a {id}"));
    c.finish();
}
