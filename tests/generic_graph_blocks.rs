use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

// A library of a generic type with a block, standing in for kscript/graph.
const LIB: &str = "export struct Net<Node, Edge> { nodes: list<Node>, edges: list<Edge> }
export fn docblock(source: string): Net<any, map> {
    var nodes: list = []
    var edges: list<map> = []
    for written in source->split('\\n') {
        let parts = written->trim()->split(' -> ')
        if parts.length == 1 and parts[0] != '' { nodes->push(parts[0]) }
        if parts.length != 2 { continue }
        let rest = parts[1]->split(': ')
        for node in [parts[0], rest[0]] { if not (node in nodes) { nodes->push(node) } }
        var edge: map = {from: parts[0], to: rest[0]}
        if rest.length == 2 { edge = edge->set('length', rest[1]->split(' ')[1]->toNumber()) }
        edges->push(edge)
    }
    return Net(nodes: nodes, edges: edges)
}
export fn docblockParts(parsed: Net<any, map>): list => [parsed.nodes, parsed.edges]
export fn docblockOf<N, E>(parsed: Net<any, map>, nodes: list<N>, edges: list<E>): Net<N, E> => Net(nodes: nodes, edges: edges)
";

const HEAD: &str = "import './roads.kscript' as roads
enum City { London, Bath }
struct Road { from: City, to: City, length: int }
";

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "ks-typed-blocks-{}-{:?}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("roads.kscript"), LIB).unwrap();
        Self(root)
    }

    fn run(&self, args: &[&str], source: &str) -> Value {
        fs::write(self.0.join("main.kscript"), source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_block_is_converted_for_the_type_it_is_given_to() {
    let p = Project::new();
    let source = format!(
        "{HEAD}fn first(net: roads.Net<City, Road>): Road => net.edges[0]
let net: roads.Net<City, Road> = ```roads
    London -> Bath: length 5
```
echo net.edges[0].to == City.Bath
echo first(```roads
    Bath -> London: length 7
```).length
"
    );
    let answer = p.run(&["run", "main.kscript"], &source);
    assert_eq!(answer["result"]["output"], "true\n7", "{answer}");
}

#[test]
fn a_wrong_node_or_edge_is_reported_on_its_line() {
    let p = Project::new();
    for (line, code, message) in [
        (
            "London -> Paris: length 5",
            "KS_ENUM",
            "The node 'Paris' does not satisfy City",
        ),
        ("Paris", "KS_ENUM", "The node 'Paris' does not satisfy City"),
        (
            "London -> Bath: length \"5\"",
            "KS_TYPE",
            "This edge does not satisfy Road",
        ),
        (
            "London -> Bath",
            "KS_FIELD",
            "This edge does not satisfy Road",
        ),
    ] {
        let source = format!("{HEAD}let net: roads.Net<City, Road> = ```roads\n  {line}\n```\n");
        let answer = p.run(&["check", "main.kscript"], &source);
        let found = &answer["diagnostics"][0];
        assert_eq!(
            (&found["code"], &found["message"]),
            (&json!(code), &json!(message)),
            "{line}: {answer}"
        );
        assert_eq!(
            (&found["span"]["line"], &found["span"]["column"]),
            (&json!(5), &json!(3)),
            "{line}"
        );
    }
}

// A line the checker does not read is still checked as the program runs.
#[test]
fn what_is_not_read_while_checking_is_checked_while_running() {
    let p = Project::new();
    let source = format!(
        "{HEAD}let net: roads.Net<City, Road> = ```roads\n  London -> Bath: length 1 2\n  Lon\\don\n```\n"
    );
    let answer = p.run(&["run", "main.kscript"], &source);
    assert_eq!(answer["diagnostics"][0]["code"], "KS_ENUM", "{answer}");
}

// The compiler calls the two functions itself, so what they declare is held.
#[test]
fn a_library_function_of_another_shape_is_refused() {
    let p = Project::new();
    let of = "export fn docblockOf<N, E>(parsed: Net<any, map>, nodes: list<N>, edges: list<E>): Net<N, E> => Net(nodes: nodes, edges: edges)";
    let parts =
        "export fn docblockParts(parsed: Net<any, map>): list => [parsed.nodes, parsed.edges]";
    assert!(LIB.contains(of) && LIB.contains(parts));
    let source = format!("{HEAD}let net: roads.Net<City, Road> = ```roads\n  London\n```\n");
    for (from, to) in [
        (
            of,
            "export fn docblockOf(parsed: Net<any, map>, nodes: list, edges: list): any => parsed",
        ),
        (
            of,
            "export fn docblockOf<N, E>(parsed: Net<any, map>, nodes: list<N>, edges: list<E>): any => parsed",
        ),
        (
            of,
            "export fn docblockOf<N, E>(parsed: Net<any, map>, nodes: list<N>): Net<N, E> => Net(nodes: nodes, edges: [])",
        ),
        (
            of,
            "export fn docblockOf<N, E>(parsed: City, nodes: list<N>, edges: list<E>): Net<N, E> => Net(nodes: nodes, edges: edges)",
        ),
        (
            parts,
            "export fn docblockParts(parsed: Net<any, map>, more: int): list => [parsed.nodes, parsed.edges]",
        ),
    ] {
        let library = LIB.replace(from, to).replace(
            "export struct Net",
            "export enum City { X }\nexport struct Net",
        );
        fs::write(p.0.join("roads.kscript"), library).unwrap();
        let answer = p.run(&["check", "main.kscript"], &source);
        assert_eq!(
            answer["diagnostics"][0]["code"], "KS_SIGNATURE",
            "{to}: {answer}"
        );
    }
}

// The body of a generic function proves nothing about `N` and `E`, so the whole
// result is checked, as after any call of one.
#[test]
fn what_the_library_builds_is_checked_against_the_wanted_type() {
    let p = Project::new();
    let of = "Net<N, E> => Net(nodes: nodes, edges: edges)";
    assert!(LIB.contains(of));
    let lock = "struct Road { code: string with { min: 3 }, note: private set string = 'own' }\n";
    let source = format!(
        "import './roads.kscript' as roads\n{lock}let net: roads.Net<string, Road> = ```roads\n  a\n```\necho net\n"
    );
    for (body, code) in [
        (
            "Net<N, E> {\n    let other: any = [{code: \"x\"}]\n    return Net(nodes: nodes, edges: other)\n}",
            "KS_REFINEMENT",
        ),
        (
            "Net<N, E> {\n    let other: any = [{code: \"abcd\", note: \"forged\"}]\n    return Net(nodes: nodes, edges: other)\n}",
            "KS_PRIVATE",
        ),
        (
            "Net<N, E> {\n    let other: any = [1]\n    return Net(nodes: other, edges: edges)\n}",
            "KS_TYPE",
        ),
    ] {
        fs::write(p.0.join("roads.kscript"), LIB.replace(of, body)).unwrap();
        let answer = p.run(&["run", "main.kscript"], &source);
        assert_eq!(answer["diagnostics"][0]["code"], code, "{body}: {answer}");
        // A built program holds the same check.
        let binary = p.0.join(format!(
            "app-{code}-{}{}",
            body.len(),
            std::env::consts::EXE_SUFFIX
        ));
        let out = binary.to_str().unwrap();
        let answer = p.run(&["build", "main.kscript", "--out", out], &source);
        assert!(answer["diagnostics"].is_null(), "{body}: {answer}");
        let built = Command::new(&binary).output().unwrap();
        let said = [built.stdout, built.stderr].concat();
        let said = String::from_utf8_lossy(&said);
        assert!(
            !built.status.success() && said.contains(code),
            "{body}: {said}"
        );
    }
}

// Flags are given to every edge, so a block with very many stays quick.
#[test]
fn a_block_of_very_many_flags_is_checked_quickly() {
    let p = Project::new();
    let lines: String = (0..1500)
        .map(|i| format!("  London -> Bath: f{i}\n"))
        .collect();
    let source = format!("{HEAD}let net: roads.Net<City, Road> = ```roads\n{lines}  Paris\n```\n");
    let started = std::time::Instant::now();
    let answer = p.run(&["check", "main.kscript"], &source);
    assert_eq!(answer["diagnostics"][0]["code"], "KS_ENUM", "{answer}");
    assert!(started.elapsed().as_secs() < 10);
}

#[cfg(feature = "lsp")]
#[test]
fn a_block_completes_nodes_and_value_names() {
    let p = Project::new();
    for (line, expected) in [
        ("Lo", json!(["London"])),
        ("London -> ", json!(["London", "Bath"])),
        ("London -> Bath: ", json!(["length"])),
        ("London -> Bath: length 5, le", json!(["length"])),
        ("London -> Bath: length ", json!([])),
    ] {
        let before = format!("{HEAD}let net: roads.Net<City, Road> = ```roads\n  {line}");
        let source = format!("{before}\n```\n");
        let at = before.len().to_string();
        let answer = p.run(&["complete", "main.kscript", &at], &source);
        assert_eq!(answer["result"]["items"], expected, "{line}: {answer}");
    }
}
