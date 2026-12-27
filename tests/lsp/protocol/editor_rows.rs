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
    let text = hovered(&mut c, "hover", "fn f(names: list) => names->jo▏in(\",\")\n");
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
        !text["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("KS_"),
        "{text}"
    );
    c.finish();
}
