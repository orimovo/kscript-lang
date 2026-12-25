//! `kscript make type NAME --sample FILE`: the written types read the very
//! sample, on the VM and as a built program, and show nothing of its values.
#![cfg(feature = "host")]
use crate::make_fields::Work;
use serde_json::{Value, json};
use std::{fs, process::Command};

const REPO: &str = r#"[
  {"name": "Topsecret One", "stargazers_count": 12, "score": 1, "owner": {"login": "topsecret", "site_admin": true, "URL": null},
   "top-topics": ["topsecret"], "app.version": "topsecret 1", "odd{\"key\\": 1, "labels": [{"id": 1, "is_new": false}], "parent": {"id": 4},
   "type": "topsecret", "empty": {}, "none": null, "list": [], "both": 1, "grid": [[1, 2], []], "closed": null, "2fa": true},
  {"name": "two", "stargazers_count": 3, "score": 1.5, "owner": {"login": "b", "site_admin": false, "URL": "https://topsecret.test"},
   "top-topics": [], "app.version": "2", "odd{\"key\\": 2, "labels": [{"id": 2, "is_new": true, "note": "topsecret"}], "extra": "topsecret",
   "type": "x", "empty": {}, "none": null, "list": [], "both": "topsecret", "grid": [], "closed": "topsecret", "2fa": false}
]"#;

fn sample(name: &str, text: &str) -> (Work, Value) {
    let work = Work::new();
    work.put("data/sample.json", text);
    let made = work.make(&["type", name, "--sample", "data/sample.json"]);
    assert!(!made.to_string().contains("opsecret"), "{made}");
    work.check(&made);
    (work, made)
}

/// What `source` prints, on the VM and as a built program.
fn printed(work: &Work, source: &str) -> String {
    work.put("main.kscript", source);
    let (done, data) = work.call(&["lock", "main.kscript"]);
    assert!(done, "{data}");
    let run = |program: &str, args: &[&str]| {
        let out = Command::new(program)
            .current_dir(&work.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
    };
    let vm = run(env!("CARGO_BIN_EXE_kscript"), &["main.kscript"]);
    let name = format!("program{}", std::env::consts::EXE_SUFFIX);
    let (done, data) = work.call(&["build", "main.kscript", "--out", &name]);
    assert!(done, "{data}");
    let built = run(work.0.join(&name).to_str().unwrap(), &[]);
    assert_eq!(vm, built);
    vm
}

#[test]
fn the_types_of_a_sample_read_it() {
    let (work, made) = sample("Repo", REPO);
    assert_eq!(made["files"], json!(["types/repo.kscript"]));
    let source = work.read("types/repo.kscript");
    for line in [
        "stargazersCount: int",
        "score: float",
        "owner: RepoOwner",
        "url: string?",
        "topTopics: list<string>",
        "appVersion: string",
        "labels: list<RepoLabels>",
        "note?: string",
        "parent?: RepoParent",
        "extra?: string",
        "empty: map",
        "none: any",
        "list: list<any>",
        "both: any",
        "grid: list<list<int>>",
        "closed: string?",
        "labels: RepoLabelsApi",
        "url: \"URL\"",
        "appVersion: [\"app.version\"]",
        "field2fa: \"2fa\"",
    ] {
        let line = format!("    {line}\n");
        assert!(source.contains(&line), "{line} {source}");
    }
    // A struct whose keys fit needs no mapping.
    assert!(!source.contains("RepoParentApi"), "{source}");
    assert!(!source.contains("opsecret"), "{source}");
    let found = &made["sample"];
    assert_eq!(found["read"], "parseJson([RepoApi])");
    assert_eq!(found["any"], json!(["[].none", "[].list[]", "[].both"]));
    assert_eq!(found["leftOut"], json!([]));
    let program = format!(
        "import \"./types/repo.kscript\" {{ Repo, RepoApi }}\nlet repos: list<Repo> = '{}'->parseJson([RepoApi])\nlet again: list<Repo> = repos->toJson([RepoApi])->parseJson([RepoApi])\necho repos == again\necho repos->map(fn(r) => \"{{r.stargazersCount}} {{r.score}} {{r.field2fa}} {{r.owner.siteAdmin}} {{r.labels.length}} {{r.parent == null}}\")->join(\", \")\n",
        REPO.replace('\\', "\\\\").replace('\n', " ")
    );
    assert_eq!(
        printed(&work, &program),
        "true\n12 1.0 true true 1 false, 3 1.5 false false 1 true\n"
    );
}

#[test]
fn one_object_gives_one_struct_and_a_mapping_to_name() {
    let (work, made) = sample("Point", r#"{"x": 1, "y": -2.5}"#);
    assert_eq!(made["sample"]["read"], "parseJson(PointApi)");
    let program = "import \"./types/point.kscript\" { Point, PointApi }\nlet p: Point = '{\"x\": 3, \"y\": 1}'->parseJson(PointApi)\necho p\n";
    assert_eq!(printed(&work, program), "{x: 3, y: 1.0}\n");
}

/// Two keys, or two structs, that would share one name.
#[test]
fn a_name_is_used_once() {
    let text = r#"{"user_name": 1, "user-name": 2, "userName": 3, "_": 4, "--": 5, "fn": 6, "api": {"a_b": 1},
        "owner": {"name": {"x": 1}}, "owner_name": {"y": 1}, "ownerName": {"z_z": 1}}"#;
    let (work, made) = sample("Shop", text);
    let source = work.read("types/shop.kscript");
    for line in [
        "userName: int",
        "userName2: int",
        "userName3: int",
        "field: int",
        "field2: int",
    ] {
        assert!(source.contains(&format!("    {line}\n")), "{line} {source}");
    }
    assert_eq!(source.matches("export struct ShopOwnerName").count(), 3);
    assert_eq!(made["sample"]["numbered"].as_array().unwrap().len(), 6);
    let program = format!(
        "import \"./types/shop.kscript\" {{ Shop, ShopApi }}\nlet s: Shop = '{}'->parseJson(ShopApi)\necho \"{{s.userName}} {{s.userName2}} {{s.userName3}} {{s.owner.name.x}}\"\n",
        text.replace('\n', " ")
    );
    assert_eq!(printed(&work, &program), "3 1 2 1\n");
}

#[test]
fn a_key_that_no_mapping_can_name_is_left_out_and_told() {
    let long = "k".repeat(300);
    let text =
        json!({"": 1, "a\u{1}b": 2, "c\u{202e}d": 5, long.as_str(): 3, "good": 4, "in": {"": 1}})
            .to_string();
    let (work, made) = sample("Odd", &text);
    assert_eq!(made["sample"]["leftOut"].as_array().unwrap().len(), 5);
    assert!(work.read("types/odd.kscript").contains("good: int"));
}

/// An object with one key for each customer is no struct.
#[test]
fn more_keys_than_a_struct_has_make_a_map() {
    let each = |n: usize| (0..n).map(|i| format!("\"k{i}\": {{\"a_b\": {i}}}"));
    let all = |n| each(n).collect::<Vec<_>>().join(",");
    let text = format!(
        "[{{\"few\": {{{}}}, \"many\": {{{}}}}}, {{\"few\": {{}}, \"many\": {{\"k\": 1}}}}]",
        all(256),
        all(9_000)
    );
    let (work, made) = sample("Book", &text);
    let source = work.read("types/book.kscript");
    assert!(source.contains("    many: map\n"));
    assert!(source.contains("    k255?: BookFewK255\n"));
    assert_eq!(made["sample"]["any"], json!(["[].many"]));
}

#[test]
fn a_sample_that_shows_no_object_writes_nothing() {
    let work = Work::new();
    let deep = |n: usize| format!("{{\"a\": {}1{}}}", "[".repeat(n), "]".repeat(n));
    let many: Vec<_> = (0..257).map(|i| format!("\"k{i}\": 1")).collect();
    let items = format!("[{}]", vec!["{\"a\": 1}"; 10_001].join(","));
    for (text, line) in [
        ("", Some(1)),
        ("{}", None),
        ("[]", None),
        ("[{}, {}]", None),
        ("null", None),
        ("\"topsecret\"", None),
        ("[1, 2]", None),
        ("[{\"a\": 1}, null]", None),
        ("[{\"a\": 1}, \"topsecret\"]", None),
        ("{\"a\": 1} topsecret", Some(1)),
        ("{\"a\": 1,\n\"b\": topsecret}", Some(2)),
        ("{\"a\": 1,\n\n\"a\": 2}", Some(3)),
        ("{\"a\": 1,}", Some(1)),
        ("{\"a\": 12345678901234567890}", Some(1)),
        ("{\"a\": 1e999}", Some(1)),
        ("{\"\": 1}", None),
        (&deep(32), Some(1)),
        (&format!("{{{}}}", many.join(",")), None),
        (&items, None),
    ] {
        work.put("sample.json", text);
        let e = work.refuse(&["type", "Repo", "--sample", "sample.json"]);
        let short: String = text.chars().take(80).collect();
        assert_eq!(e["code"], "KS_MAKE", "{short} {e}");
        assert_eq!(e["line"].as_u64(), line, "{short} {e}");
        assert!(!e.to_string().contains("opsecret"), "{e}");
    }
    for text in [deep(31), format!("{{{}}}", many[1..].join(","))] {
        work.put("sample.json", &text);
        work.make(&["type", "Repo", "--sample", "sample.json", "--dry-run"]);
    }
}

#[test]
fn the_sample_is_a_small_file_of_the_project() {
    let work = Work::new();
    let good = r#"{"a_b": 1}"#;
    work.put("data/good.json", good);
    let near = format!("{{\"a\": \"{}\"}}", "x".repeat((1 << 20) - 9));
    assert_eq!(near.len(), 1 << 20);
    work.put("near.json", &near);
    work.put("over.json", &format!("{near} "));
    work.put("latin.json", "");
    fs::write(work.0.join("latin.json"), b"{\"a\": \"\xe9\"}").unwrap();
    let out = work.0.with_extension("json");
    fs::write(&out, good).unwrap();
    let name = out.file_name().unwrap().to_str().unwrap();
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut refused = vec![
        out.to_str().unwrap().to_owned(),
        format!("../{name}"),
        format!("data/../../{name}"),
        "data".into(),
        "missing.json".into(),
        "over.json".into(),
        "latin.json".into(),
    ];
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(&out, work.0.join("link.json")).unwrap();
        symlink("data/good.json", work.0.join("near-link.json")).unwrap();
        symlink("data", work.0.join("folder")).unwrap();
        refused.extend(["link.json", "near-link.json", "folder/good.json"].map(str::to_owned));
    }
    for file in &refused {
        let e = work.refuse(&["type", "Repo", "--sample", file]);
        assert_eq!(e["code"], "KS_MAKE", "{file} {e}");
    }
    work.refuse(&["type", "Repo", "a:int", "--sample", "data/good.json"]);
    work.refuse(&["type", "Repo", "--sample"]);
    work.refuse(&["request", "Repo", "--sample", "data/good.json"]);
    let own = work.0.canonicalize().unwrap().join("data/good.json");
    for file in ["near.json", "./data/good.json", own.to_str().unwrap()] {
        work.make(&["type", "Repo", "--sample", file, "--dry-run"]);
    }
    work.make(&["type", "Repo", "--sample", "data/good.json"]);
    work.refuse(&["type", "Repo", "--sample", "data/good.json"]);
    fs::remove_file(out).unwrap();
}

/// The sample, the command and the file of the guide.
#[test]
fn the_sample_of_the_guide_gives_its_file() {
    let guide = include_str!("../docs/scaffolding.md").replace("\r\n", "\n");
    let part = guide.split("## Make a type from JSON\n").nth(1).unwrap();
    let block = |kind: &str| {
        let text = part.split(&format!("```{kind}\n")).nth(1).unwrap();
        text.split("```").next().unwrap()
    };
    let work = Work::new();
    work.put("data/repo.json", block("json"));
    let words: Vec<_> = block("sh").split_whitespace().skip(2).collect();
    work.check(&work.make(&words));
    assert_eq!(work.read("types/repo.kscript"), block("kscript"));
}
