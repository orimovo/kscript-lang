//! Every built-in method has a description and argument names in the editor,
//! and the examples of those descriptions run.
use std::{collections::BTreeSet, fs, process::Command};

const TABLE: &str = include_str!("../src/method_docs.tsv");

/// The methods that a library calls on its own values, with no example.
const NO_EXAMPLE: &[&str] = &[
    "jsonAs",
    "randomGenerator",
    "randomNext",
    "randomFloat",
    "randomInt",
    "randomPick",
    "randomShuffle",
];

fn temp_dir(label: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("ks-{label}-{}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}

fn run(args: &[&str], folder: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(folder)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn every_built_in_method_is_described() {
    let folder = temp_dir("method-docs");
    let out = run(&["describe"], &folder);
    let data: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let rows: BTreeSet<(String, u64)> = TABLE
        .lines()
        .map(|line| {
            let cells: Vec<_> = line.split('\t').collect();
            assert_eq!(cells.len(), 6, "{line}");
            let count: u64 = cells[1].parse().unwrap();
            let names = cells[2].split(',').filter(|n| !n.is_empty()).count();
            assert_eq!(names as u64, count, "{line}");
            assert!(!cells[3].is_empty(), "{line}");
            assert_eq!(
                cells[4].is_empty(),
                NO_EXAMPLE.contains(&cells[0]),
                "{line}"
            );
            (cells[0].to_owned(), count)
        })
        .collect();
    for method in data["result"]["methods"].as_array().unwrap() {
        let (receiver, name) = (method[0].as_str().unwrap(), method[1].as_str().unwrap());
        let count = method[2].as_u64().unwrap();
        assert!(
            rows.contains(&(format!("{receiver}.{name}"), count))
                || rows.contains(&(name.to_owned(), count)),
            "{receiver}->{name}/{count} has no row in src/method_docs.tsv"
        );
    }
}

#[test]
fn the_examples_of_built_in_methods_print_what_they_say() {
    let folder = temp_dir("method-examples");
    for line in TABLE.lines() {
        let cells: Vec<_> = line.split('\t').collect();
        // A build without the host has no clock to ask.
        let clock = cells[4].contains("->toDate()->is");
        if cells[4].is_empty() || clock && !cfg!(feature = "host") {
            continue;
        }
        fs::write(
            folder.join("a.kscript"),
            cells[4].replace("; ", "\n") + "\n",
        )
        .unwrap();
        let out = run(&["a.kscript"], &folder);
        assert!(out.status.success(), "{line}\n{out:?}");
        let printed = String::from_utf8(out.stdout).unwrap();
        assert_eq!(printed.trim_end().replace('\n', "\\n"), cells[5], "{line}");
    }
}
