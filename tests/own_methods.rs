//! A type's own method is never replaced by a built-in of the same name, from
//! the same file, another file or a package, whether or not the type of the
//! value is written. Run on the VM, as a built program and as native code.
use crate::support::program::Program;
use serde_json::Value;
use std::{fs, process::Command, sync::OnceLock};

/// `reveal` and its like are the compiler's, not in the table of methods.
const CORE: [&str; 4] = ["hide", "isHidden", "reveal", "withHidden"];

/// `describe` without a file: what the compiler itself lists.
fn described() -> &'static Value {
    static LISTED: OnceLock<Value> = OnceLock::new();
    LISTED.get_or_init(|| {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg("describe")
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let mut json: Value = serde_json::from_slice(&out.stdout).unwrap();
        json["result"].take()
    })
}

/// Every name that some value takes as a built-in method, from the table that
/// `describe` lists, so that a new one is covered without a change here.
fn built_ins() -> Vec<String> {
    let catalog = described();
    let listed = catalog["methods"].as_array().unwrap();
    let mut names: Vec<String> = listed
        .iter()
        .map(|method| method[1].as_str().unwrap().to_owned())
        .chain(CORE.map(String::from))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The fewest arguments that the built-in of a name takes.
fn fewest(name: &str) -> usize {
    let catalog = described();
    let listed = catalog["methods"].as_array().unwrap();
    let counts = listed.iter().filter(|method| method[1] == name);
    let fewest = counts.filter_map(|method| method[2].as_u64()).min();
    fewest.unwrap_or_default() as usize
}

/// A struct with a method of every built-in name, and a call of each.
fn everything() -> (String, String, String) {
    let (mut methods, mut calls, mut expected) = (String::new(), String::new(), vec![]);
    for name in built_ins() {
        methods.push_str(&format!(
            "    fn {name}(a: any = null, b: any = null, c: any = null): string => \"own {name}\"\n"
        ));
        let given = vec!["'k'"; fewest(&name)].join(", ");
        calls.push_str(&format!("echo b->{name}({given})\n"));
        expected.push(format!("own {name}"));
    }
    let shape = format!("export struct Box {{\n    size: int\n{methods}}}\n");
    let open = "export fn open(): Box => Box(size: 1)\n";
    (format!("{shape}{open}"), calls, expected.join("\n"))
}

#[test]
fn every_built_in_name_runs_the_method_of_a_type_of_the_same_file() {
    let (library, calls, expected) = everything();
    Program::new(&format!("{library}let b = open()\n{calls}")).prints(&expected);
}

#[test]
fn every_built_in_name_runs_the_method_of_a_type_of_another_file() {
    let (library, calls, expected) = everything();
    let main = format!("import './box.kscript' as box\nlet b = box.open()\n{calls}");
    Program::new(&main)
        .file("box.kscript", &library)
        .prints(&expected);
}

#[test]
fn every_built_in_name_runs_the_method_of_a_type_of_a_package() {
    let (library, calls, expected) = everything();
    let main = format!("import 'acme/box' as box\nlet b = box.open()\n{calls}");
    let program = Program::new(&main);
    fs::create_dir(program.0.join("box")).unwrap();
    let program = program
        .file(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"acme/box":{"path":"box"}}}"#,
        )
        .file(
            "box/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/box","kind":"library","version":"1.0.0","exports":{".":"index.kscript"}}"#,
        )
        .file("box/index.kscript", &library);
    program.invoke("lock", &[], 0);
    program.prints(&expected);
}

/// A value of a type that is not written picks the method when it runs: the
/// file that calls need not import the type. JSON alone is written by the static
/// type.
#[test]
fn every_built_in_name_runs_the_method_on_a_value_of_no_written_type() {
    let (library, _, _) = everything();
    let (mut calls, mut expected) = (String::new(), vec![]);
    for name in built_ins().into_iter().filter(|name| name != "toJson") {
        let given = vec!["'k'"; fewest(&name)].join(", ");
        calls.push_str(&format!("echo b->{name}({given})\n"));
        expected.push(format!("own {name}"));
    }
    let expected = expected.join("\n");
    Program::new(
        "import './box.kscript' as box\nimport './help.kscript' as help\nhelp.all(box.open())\n",
    )
    .file("box.kscript", &library)
    .file(
        "help.kscript",
        &format!("export fn all(b: any) {{\n{calls}}}\n"),
    )
    .prints(&expected);
}

const SHAPES: &str = "export struct Box {
    size: int
    note: string = 'n'
    fn get(key: string): string => 'own get'
    fn count(): string => 'own count'
    fn replace(a: string, b: string): string => 'own replace'
}
export struct Tin {
    size: int
    fn get(key: string): string => 'tin get'
}
export fn open(): Box => Box(size: 1)
export type Either = Box | Tin
export struct Shelf {
    inner: Box
}
";

const HELP: &str = "export fn read(x: any) => x->get('size')
export fn swap(x: any) => x->replace('-', '+')
export fn many(x: any) => x->count()
";

/// Each line of `echo` in `main` and what it prints, on the VM, as a built
/// program and as native code.
fn everywhere(files: &[(&str, &str)], main: &str, expected: &[&str]) {
    let mut program = Program::new(main);
    for (name, source) in files {
        program = program.file(name, source);
    }
    let expected = expected.join("\n");
    program.prints(&expected);
    let binary = program
        .0
        .join(format!("native{}", std::env::consts::EXE_SUFFIX));
    program.invoke("build", &["--out", binary.to_str().unwrap(), "--native"], 0);
    let ran = Command::new(binary).output().unwrap();
    assert!(ran.status.success(), "{ran:?}");
    assert_eq!(ran.stdout, format!("{expected}\n").as_bytes());
}

/// The same answers in all three, for what does and does not stay a struct.
#[test]
fn a_struct_keeps_its_methods_until_it_is_another_value() {
    let main = "import './box.kscript' as box
import './help.kscript' as help
let made = box.open()
let typed: box.Box = {size: 2}
let read: box.Box = '{\"size\": 3, \"note\": \"n\"}'->parseJson()
let plain: any = '{\"size\": 4}'->parseJson()
echo help.read(made)
echo help.read(typed)
echo help.read(read)
let shelf: box.Shelf = '{\"inner\": {\"size\": 8, \"note\": \"n\"}}'->parseJson()
echo help.read(shelf.inner)
echo help.read(plain)
echo help.read({size: 5, get: 'a key'})
echo help.read(box.Tin(size: 1))
echo help.swap(made)
let both = parallel {
a: help.read(made),
b: help.read(box.open()),
}
echo both.a
echo both.b
echo help.swap('a-b')
echo help.many(made)
let items: list<box.Box> = [made]
echo items[0]->get('size')
for item in items { echo item->get('size') }
let either: box.Either = box.Tin(size: 1)
echo either->get('size')
var held: any = box.open()
held.size = 6
echo help.read(held)
echo help.read(held->set('size', 7))
echo help.read(held->merge({note: 'm'}))
echo help.read(held->set('other', 7))
echo help.read(held->merge({other: 7}))
let seen: any = box.open()
let same: map = {size: 1, note: 'n'}
echo seen == same
echo seen
echo seen->toJson()
echo seen->keys()
echo seen.length
";
    let expected = [
        // Made, typed literal, typed JSON, nested in typed JSON, then plain data.
        "own get",
        "own get",
        "own get",
        "own get",
        "4",
        "5",
        "tin get",
        // A built-in name on the struct and on a text, then a method of no built-in type.
        "own replace",
        "own get",
        "own get",
        "a+b",
        "own count",
        // Declared items of a list and a union.
        "own get",
        "own get",
        "tin get",
        // A field written, set and merged; a new field gives a plain map.
        "own get",
        "own get",
        "own get",
        "6",
        "6",
        // The type shows nowhere else.
        "true",
        "{note: n, size: 1}",
        r#"{"note":"n","size":1}"#,
        "[note, size]",
        "2",
    ];
    everywhere(
        &[("box.kscript", SHAPES), ("help.kscript", HELP)],
        main,
        &expected,
    );
}

/// A field that no longer holds its type stops the call: the method is checked
/// for the value as it is now.
#[test]
fn a_struct_with_a_broken_field_is_not_given_to_its_method() {
    for change in [
        "held.size = 'x'",
        "held = held->remove('size')",
        "held = held->remove('note')",
    ] {
        let main = format!(
            "import './box.kscript' as box\nimport './help.kscript' as help\nvar held: any = box.open()\n{change}\necho help.read(held)\n"
        );
        let program = Program::new(&main)
            .file("box.kscript", SHAPES)
            .file("help.kscript", HELP);
        program.invoke("check", &[], 0);
        let failed = program.invoke("run", &[], 3);
        assert!(
            failed["code"] == "KS_TYPE" || failed["code"] == "KS_FIELD",
            "{change}: {failed}"
        );
        assert!(!program.native().status.success(), "{change}");
    }
}

/// A type that its file keeps to itself keeps its methods there too. It does not
/// block the built-in for other values.
#[test]
fn a_method_of_a_type_that_is_not_exported_runs_only_in_its_file() {
    let hidden = "struct Secret {
    n: int
    fn keys(): string => 'secret'
}
export fn hidden(): any => Secret(n: 1)
export fn own(x: any) => x->keys()
";
    let files = [("box.kscript", hidden)];
    everywhere(
        &files,
        "import './box.kscript' as box\necho box.own(box.hidden())\nlet other: any = {a: 1}\necho other->keys()\n",
        &["secret", "[a]"],
    );
    let program = Program::new(
        "import './box.kscript' as box\nlet seen: any = box.hidden()\necho seen->keys()\n",
    )
    .file("box.kscript", hidden);
    program.stops("KS_PRIVATE");
}

/// Two files may each declare a `Box`. Each value runs the method of its own.
#[test]
fn types_of_the_same_name_in_two_files_are_two_types() {
    let left = "export struct Box {\n    size: int\n    fn count(): string => 'left'\n}\n";
    let right = left.replace("left", "right");
    everywhere(
        &[("left.kscript", left), ("right.kscript", &right)],
        "import './left.kscript' as left\nimport './right.kscript' as right\nlet all: list<any> = [left.Box(size: 1), right.Box(size: 1)]\nfor item in all { echo item->count() }\n",
        &["left", "right"],
    );
}

#[test]
fn a_type_that_this_file_does_not_import_is_not_given_the_built_in() {
    let main = "import './mid.kscript' as mid\necho mid.open()->get('k')\n";
    let program = Program::new(main)
        .file(
            "box.kscript",
            "export struct Box {\n    size: int\n    fn get(key: string): string => key\n}\n",
        )
        .file(
            "mid.kscript",
            "import './box.kscript' as box\nexport fn open(): box.Box => box.Box(size: 1)\n",
        );
    let found = program.invoke("check", &[], 3);
    assert_eq!(found["code"], "KS_METHOD", "{found}");
    assert_eq!(found["method"], "get", "{found}");
    // With the import, the method runs.
    let imported = format!("import './box.kscript' as box\n{main}");
    program.file("main.kscript", &imported).prints("k");
}

#[test]
fn a_written_map_or_list_keeps_the_built_in() {
    let shape = "export struct Box {\n    size: int\n    fn get(key: string): string => 'own'\n}\n";
    Program::new(
        "import './box.kscript' as box\nlet seen: map = {k: 'built'}\necho seen->get('k')\necho box.Box(size: 1)->get('k')\n",
    )
    .file("box.kscript", shape)
    .prints("built\nown");
    // With no such method anywhere, a value of no written type stays as before.
    Program::new("let seen: any = {k: 'built'}\necho seen->get('k')\n").prints("built");
}
