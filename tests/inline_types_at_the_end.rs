//! A type written inside a declaration, such as `set<int>`, belongs to its file,
//! also when the declaration is the last one there.
use std::{fs, process::Command};

const DECLARATIONS: [(&str, &str, &str); 4] = [
    (
        "export interface Bag {\n    seen: set<int>\n}\n",
        "let b: m.Bag = {seen: [1]}\necho b.seen\n",
        "[1]\n",
    ),
    (
        "export struct Bag {\n    mail: email(domains: [\"a.com\"])\n}\n",
        "let b: m.Bag = {mail: \"x@a.com\"}\necho b.mail\n",
        "x@a.com\n",
    ),
    (
        "export interface Bag {\n    size: int\n    fn used(): int {\n        var seen: set<int> = []\n        seen = seen->add(this.size)\n        return seen.length\n    }\n}\n",
        "let b: m.Bag = {size: 1}\necho b->used()\n",
        "1\n",
    ),
    (
        "export struct Bag {\n    seen: set<string> = []\n}\n",
        "let b: m.Bag = {}\necho b.seen.length\n",
        "0\n",
    ),
];

#[test]
fn an_imported_file_keeps_the_types_made_in_its_last_declaration() {
    let root = std::env::temp_dir().join(format!("ks-inline-end-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    for (declaration, used, printed) in DECLARATIONS {
        fs::write(root.join("m.kscript"), declaration).unwrap();
        let main = format!("import './m.kscript' as m\n{used}");
        fs::write(root.join("main.kscript"), main).unwrap();
        // The file by itself, and through the import.
        for args in [&["check", "m.kscript"][..], &["main.kscript"][..]] {
            let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
                .current_dir(&root)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{declaration} {out:?}");
            if args.len() == 1 {
                assert_eq!(
                    String::from_utf8_lossy(&out.stdout),
                    printed,
                    "{declaration}"
                );
            }
        }
    }
    fs::remove_dir_all(root).unwrap();
}
