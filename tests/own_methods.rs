//! A type's own method is never replaced by a built-in of the same name, from
//! the same file, another file or a package. Run on the VM and as built code.
use crate::support::program::{Program, rejects};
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

/// A value of a type that is not written may be a `Box`, so no name may pick
/// the built-in for it. JSON alone is written by the static type.
#[test]
fn every_built_in_name_is_refused_on_a_value_of_no_written_type() {
    let (library, _, _) = everything();
    for name in built_ins() {
        let given = vec!["'k'"; fewest(&name)].join(", ");
        let call = format!("b->{name}({given})");
        for main in [
            format!("import './box.kscript' as box\nlet b: any = box.open()\necho {call}\n"),
            format!("import './mid.kscript' as mid\nlet b = mid.open()\necho {call}\n"),
        ] {
            let program = Program::new(&main).file("box.kscript", &library).file(
                "mid.kscript",
                "import './box.kscript' as box\nexport fn open() => box.open()\n",
            );
            if name == "toJson" {
                continue;
            }
            let found = program.invoke("check", &[], 3);
            assert_eq!(found["code"], "KS_METHOD", "{name}: {found}");
        }
    }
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
    rejects(
        "struct Box {\n    size: int\n    fn get(key: string): string => 'own'\n}\nlet seen: any = {k: 1}\necho seen->get('k')\n",
        "KS_METHOD",
        "seen->get('k')",
    );
}
