//! `type` on money, float, duration, email, uuid, a list or another such type.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ks-type-bases-{}-{next}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.kscript"), source).unwrap();
        Self(dir)
    }

    fn kscript(&self, args: &[&str]) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        let data = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), data)
    }

    fn output(&self, args: &[&str]) -> String {
        let (status, data) = self.kscript(args);
        assert_eq!(status, Some(0), "{data}");
        data["result"]["output"].as_str().unwrap().to_owned()
    }

    /// What a built program prints, with the bundled runtime or as Rust.
    fn built(&self, how: &[&str], args: &[&str]) -> String {
        let name = format!("app{}", how.len());
        if !self.0.join(&name).exists() {
            let mut build = vec!["build", "main.kscript", "--out", &name];
            build.extend(how);
            let (status, data) = self.kscript(&build);
            assert_eq!(status, Some(0), "{data}");
        }
        let output = Command::new(self.0.join(&name))
            .args(args)
            .output()
            .unwrap();
        let text = [output.stdout, output.stderr].concat();
        String::from_utf8(text).unwrap().trim_end().to_owned()
    }
}

const TYPES: &str = r#"
type Price with [money] { min: GBP0.01, max: GBP100.00 }
type Lines with [list<string>] { min: 1, max: 5 }
type Ratio with [float] { min: -0.5, max: 1.5 }
type Wait with [duration] { min: 1s, max: 1m }
type Mail with [email] {}
type Id with [uuid] {}
type Small with [int] { min: 1, max: 100 }
type Tiny with [Small] { max: 10 }
type Picks with [list<Tiny>] { max: 2 }
"#;

const READS: &str = r#"
struct Order {
    price: Price, lines: Lines, ratio: Ratio, wait: Wait, tiny: Tiny,
    picks: Picks, mail: Mail, id: Id
}
fn json(sent: string): string {
    let order: Order = sent->parseJson() catch Type => return "{err.code} {err.path} {err.expected}"
    return "ok {order.price} {order.lines} {order.tiny}"
}
fn form(sent: map): string {
    let order: Order = Order.fromForm(sent) catch Type => return "{err.code} {err.path} {err.expected}"
    return "ok {order.price} {order.lines} {order.tiny}"
}
const GOOD = {
    price: "GBP2.00", lines: ["a"], ratio: "-0.5", wait: "2s", tiny: "10",
    picks: ["1"], mail: "a@example.com", id: "67e55044-10b1-426f-9247-bb680e5fe0c8"
}
echo form(GOOD)
for field in ["price", "ratio", "wait", "tiny", "mail", "id"] {
    var bad = {}
    bad["price"] = "GBP0.00"
    bad["ratio"] = "1.6"
    bad["wait"] = "5ms"
    bad["tiny"] = "11"
    bad["mail"] = "no"
    bad["id"] = "no"
    var sent = GOOD
    sent[field] = bad[field]
    echo form(sent)
}
var sent = GOOD
sent["price"] = "USD2.00"
echo form(sent)
sent = GOOD
sent["tiny"] = "0"
echo form(sent)
sent = GOOD
sent["lines"] = []
echo form(sent)
sent["lines"] = ["1", "2", "3", "4", "5", "6"]
echo form(sent)
sent = GOOD
sent["picks"] = ["1", "20"]
echo form(sent)
sent["picks"] = ["1", "2", "3"]
echo form(sent)
echo json(GOOD->toJson())
"#;

#[test]
fn a_form_and_json_are_checked_against_every_base() {
    let folder = Folder::new(&format!("{TYPES}{READS}"));
    let printed = folder.output(&["run", "main.kscript"]);
    let mut lines = printed.lines();
    assert_eq!(lines.next(), Some("ok GBP2.00 [a] 10"), "{printed}");
    for expected in [
        "KS_REFINEMENT price Price",
        "KS_REFINEMENT ratio Ratio",
        "KS_REFINEMENT wait Wait",
        "KS_REFINEMENT tiny Tiny",
        "mail Mail",
        "id Id",
        "KS_REFINEMENT price Price",
        "KS_REFINEMENT tiny Tiny",
        "KS_REFINEMENT lines Lines",
        "KS_REFINEMENT lines Lines",
        "KS_REFINEMENT picks[1] Tiny",
        "KS_REFINEMENT picks Picks",
    ] {
        let line = lines.next().unwrap_or_default();
        assert!(line.ends_with(expected), "{expected}: {printed}");
    }
}

const MAIN: &str = r#"
fn main(price: Price = GBP1.00, ratio: Ratio = 0.5, wait: Wait = 2s, held: string = "[1]") {
    echo "{price} {ratio} {wait}"
    let picks: Picks = held->parseJson() catch Type => return print("{err.code} {err.path}")
    echo "{picks} {picks.length}"
}
fn print(text: string) {
    echo text
}
"#;

#[test]
fn built_programs_keep_the_same_bounds() {
    let folder = Folder::new(&format!("{TYPES}{MAIN}"));
    for how in [&[][..], &["--native"]] {
        let printed = folder.built(how, &["--price", "GBP3.00", "--held", "[1,2]"]);
        assert_eq!(printed, "GBP3.00 0.5 2s\n[1, 2] 2", "{how:?}");
        let printed = folder.built(how, &["--held", "[11]"]);
        assert!(printed.ends_with("KS_REFINEMENT [0]"), "{how:?}: {printed}");
        let printed = folder.built(how, &["--price", "GBP0.00"]);
        assert!(printed.starts_with("KS_USAGE"), "{how:?}: {printed}");
        let help = folder.built(how, &["--help"]);
        for bounds in [
            "from GBP0.01 to GBP100.00",
            "from -0.5 to 1.5",
            "from 1s to 1m",
        ] {
            assert!(help.contains(bounds), "{how:?}: {help}");
        }
    }
}

#[test]
fn describe_gives_each_bound_as_it_is_written() {
    let folder = Folder::new(TYPES);
    let (status, data) = folder.kscript(&["describe", "main.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    let types = data["result"]["types"].as_array().unwrap();
    let bounds = |name: &str| {
        let found = types.iter().find(|t| t["name"] == name).unwrap();
        json!([found["base"], found["min"], found["max"]])
    };
    assert_eq!(bounds("Price"), json!(["money", "GBP0.01", "GBP100.00"]));
    assert_eq!(bounds("Ratio"), json!(["float", -0.5, 1.5]));
    assert_eq!(bounds("Wait"), json!(["duration", "1s", "1m"]));
    assert_eq!(bounds("Lines"), json!(["list", 1, 5]));
    assert_eq!(bounds("Tiny"), json!(["int", null, 10]));
}

#[test]
fn a_struct_schema_writes_lengths_and_float_bounds() {
    let folder = Folder::new(&format!(
        "{TYPES}{}",
        r#"struct Sent { ratio: Ratio, lines: Lines, price: Price, wait: Wait }
echo Sent.schema->get("properties")->toJson()
"#
    ));
    let printed = folder.output(&["run", "main.kscript"]);
    let found: Value = serde_json::from_str(&printed).unwrap();
    assert_eq!(
        found["ratio"],
        json!({"type":"number","minimum":-0.5,"maximum":1.5})
    );
    let lines = &found["lines"];
    assert_eq!(
        json!([lines["minItems"], lines["maxItems"]]),
        json!([1, 5]),
        "{found}"
    );
    for unwritten in ["price", "wait"] {
        assert_eq!(found[unwritten], json!({"type":"string"}), "{found}");
    }
}

#[test]
fn a_type_on_a_hidden_type_is_hidden_too() {
    let folder = Folder::new(
        r#"type Secret with [string] { hidden: true }
type Short with [Secret] { max: 5 }
let value: Short = "abc"
echo value
"#,
    );
    assert_eq!(folder.output(&["run", "main.kscript"]), "<hidden>");
}

#[test]
fn a_bound_of_the_wrong_kind_and_an_unfit_base_are_refused_at_the_type() {
    let base = "A type is made on int, float, string, handle, email, uuid, money, \
                duration, list<T> or another such type";
    for (source, code, message) in [
        (
            "type P with [money] { min: 1s }",
            "KS_TYPE",
            "Write this bound as money, such as GBP1.00",
        ),
        (
            "type P with [money] { min: 5 }",
            "KS_TYPE",
            "Write this bound as money, such as GBP1.00",
        ),
        (
            "type P with [money] { min: GBP1.00, max: USD2.00 }",
            "KS_REFINEMENT",
            "min and max name two currencies",
        ),
        (
            "type P with [duration] { min: 5 }",
            "KS_TYPE",
            "Write this bound as a time, such as 1s",
        ),
        (
            "type P with [float] { min: 2.0, max: 1.0 }",
            "KS_REFINEMENT",
            "Invalid bounds",
        ),
        (
            "struct S { a: int }\ntype P with [S] { max: 1 }",
            "KS_TYPE",
            base,
        ),
        ("type P with [bool] { max: 1 }", "KS_TYPE", base),
        (
            "type P with [Q] { max: 1 }\ntype Q with [P] { max: 1 }",
            "KS_TYPE",
            base,
        ),
    ] {
        let folder = Folder::new(&format!("{source}\nlet x = 1\n"));
        let (status, data) = folder.kscript(&["check", "main.kscript"]);
        assert_eq!(status, Some(1), "{source}: {data}");
        let found = &data["diagnostics"][0];
        assert_eq!(found["code"], code, "{source}: {data}");
        assert_eq!(found["message"], message, "{source}: {data}");
        let start = found["start"].as_u64().unwrap() as usize;
        assert!(source[start..].starts_with("type P"), "{source}: {data}");
    }
}

#[test]
fn describe_lists_no_value_of_a_type_made_on_a_hidden_type() {
    let folder = Folder::new(
        r#"type Secret with [string] { hidden: true }
type Known with [Secret] { oneOf: ["tok1"] }
type Banned with [Secret] { not: ["tok2"] }
type Further with [Banned] { not: ["tok3"] }
"#,
    );
    let (status, data) = folder.kscript(&["describe", "main.kscript"]);
    assert_eq!(status, Some(0), "{data}");
    let types = data["result"]["types"].as_array().unwrap();
    assert_eq!(types.len(), 4, "{data}");
    for found in types {
        assert_eq!(found["hidden"], true, "{data}");
        assert!(
            found.get("oneOf").is_none() && found.get("not").is_none(),
            "{data}"
        );
    }
    assert!(!data.to_string().contains("tok"), "{data}");
}
