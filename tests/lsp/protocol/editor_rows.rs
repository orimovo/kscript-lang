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
