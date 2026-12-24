#![cfg(feature = "host")]
//! Files of any content under `--read`, `--write` and `--edit`, on the VM and
//! in a standalone program.
use crate::edit_files::{Project, names, result};
use serde_json::json;
use std::fs;

const LIBRARY: &str = r#"
export fn size(name: string): int {
    let found: map = hostStat(name) ?? {}
    return found->get("size", 0)
}
export fn text(name: string): string => hostRead(name)
export fn bytes(name: string, from: int = 0, length: int? = null): bytes => hostReadBytes(name, from, length)
export fn create(name: string, data: bytes): bool => hostWrite(name, data)
export fn replace(name: string, data: bytes): bool => hostReplace(name, data)
export fn append(name: string, data: bytes): bool => hostAppend(name, data)
"#;

const MIB: usize = 1 << 20;

/// Every byte value, which is no text in any encoding this project knows.
fn all() -> Vec<u8> {
    (0..=255).cycle().take(1000).collect()
}

fn project(label: &str) -> Project {
    let project = Project::new(label);
    project.write("files/index.kscript", LIBRARY);
    project
}

fn flags(second: &'static str) -> [&'static str; 4] {
    ["--read", "data", second, "data"]
}

fn words(all: &[&str]) -> Result<Vec<String>, String> {
    Ok(all.iter().map(|word| (*word).to_owned()).collect())
}

#[test]
fn bytes_go_in_and_out_unchanged() {
    let project = project("bytes");
    project.both(
        r#"let picture = files.bytes("in.png")
echo picture.length
echo files.create("copy.png", picture)
echo files.bytes("copy.png") == picture
files.replace("old.bin", picture->slice(0, 3))
files.append("old.bin", picture->slice(3, 5))
echo files.bytes("old.bin")->toBase64()
echo files.bytes("in.png", 255, 3)->toBase64()
echo files.bytes("in.png", 998, 100)->toBase64()
echo files.bytes("in.png", 998)->toBase64()
echo files.bytes("in.png", 1000).length
echo files.bytes("in.png", 5000, 10).length
echo files.bytes("in.png", 0, 0).length
echo files.bytes("empty").length"#,
        &flags("--edit"),
        |data| {
            fs::write(data.join("in.png"), all()).unwrap();
            fs::write(data.join("old.bin"), "what was there").unwrap();
            fs::write(data.join("empty"), "").unwrap();
        },
        |found, data| {
            let expected = [
                "1000", "true", "true", "AAECAwQ=", "/wAB", "5uc=", "5uc=", "0", "0", "0", "0",
            ];
            assert_eq!(found, words(&expected));
            assert_eq!(fs::read(data.join("copy.png")).unwrap(), all());
            let left = ["copy.png", "empty", "in.png", "old.bin"];
            assert_eq!(names(data), left);
        },
    );
}

#[test]
fn a_large_file_is_read_in_pieces_and_never_whole() {
    let project = project("pieces");
    let large: Vec<u8> = all().into_iter().cycle().take(2 * MIB + 7).collect();
    let copy = r#"let size = files.size("big")
var from = 0
while from < size {
    files.append("copy", files.bytes("big", from, 1048576))
    from += 1048576
}
echo size"#;
    project.both(
        copy,
        &flags("--edit"),
        |data| fs::write(data.join("big"), &large).unwrap(),
        |found, data| {
            assert_eq!(found, words(&[&large.len().to_string()]));
            assert!(fs::read(data.join("copy")).unwrap() == large);
        },
    );
    for (call, code) in [
        ("files.bytes(\"big\")", "KS_VALUE_LIMIT"),
        ("files.bytes(\"big\", 0, 1048577)", "KS_VALUE_LIMIT"),
        ("files.bytes(\"big\", -1)", "KS_VALUE_LIMIT"),
        ("files.bytes(\"big\", 0, -1)", "KS_VALUE_LIMIT"),
        ("files.bytes(\"gone\")", "KS_FILE_MISSING"),
        ("files.bytes(\"folder\")", "KS_GRANT"),
        ("files.bytes(\"../data/big\")", "KS_GRANT"),
        // A text never comes from bytes that are none.
        ("files.text(\"small\")", "KS_UTF8"),
        ("files.create(\"small\", \"x\"->toBytes())", "KS_EXISTS"),
        ("files.replace(\"small\", \"x\"->toBytes())", "KS_EDIT"),
        ("files.append(\"small\", \"x\"->toBytes())", "KS_EDIT"),
    ] {
        project.main(&format!("let done = {call}"));
        let before = |data: &std::path::Path| {
            fs::write(data.join("big"), &large).unwrap();
            fs::write(data.join("small"), [0xff, 0xfe]).unwrap();
            fs::create_dir(data.join("folder")).unwrap();
        };
        project.run(None, &flags("--write"), before, |found, data| {
            assert_eq!(found, Err(code.to_owned()), "{call}");
            assert_eq!(names(data), ["big", "folder", "small"], "{call}");
            assert_eq!(fs::read(data.join("small")).unwrap(), [0xff, 0xfe]);
        });
    }
}

/// A name the host uses for what is not finished belongs to nobody else.
#[test]
fn unfinished_files_of_the_host_cannot_be_reached() {
    let project = project("unfinished");
    let left = ".kscript-12-34.tmp";
    let library = format!(
        "{LIBRARY}export fn found(): list => hostList(\"\", true)->get(\"items\", [])\n\
         export fn delete(name: string): bool => hostDelete(name, false)\n"
    );
    project.write("files/index.kscript", &library);
    let before = |data: &std::path::Path| {
        fs::write(data.join(left), "half").unwrap();
        fs::write(data.join(".kscript-notes"), "a file like others").unwrap();
    };
    project.main("echo files.found()->map(.name)->join(\" \")");
    project.run(None, &flags("--edit"), before, |found, _| {
        assert_eq!(found, words(&[".kscript-notes"]));
    });
    for call in [
        format!("files.text(\"{left}\")"),
        format!("files.bytes(\"{left}\")"),
        format!("files.size(\"{left}\")"),
        format!("files.delete(\"{left}\")"),
        format!(
            "files.replace(\"{}\", \"x\"->toBytes())",
            left.to_uppercase()
        ),
        format!("files.append(\"{left}/x\", \"x\"->toBytes())"),
    ] {
        project.main(&format!("let done = {call}"));
        project.run(None, &flags("--edit"), before, |found, data| {
            assert_eq!(found, Err("KS_GRANT".to_owned()), "{call}");
            assert_eq!(fs::read(data.join(left)).unwrap(), b"half", "{call}");
        });
    }
}

#[test]
fn reading_bytes_is_a_read_and_text_is_not_bytes() {
    let project = project("types");
    project.write(
        "main.kscript",
        "import \"acme/files\" as files\nfiles.go()\n",
    );
    project.write(
        "files/index.kscript",
        "export fn go(): any => hostReadBytes(\"a\", 0, null)\n",
    );
    project.grant(json!(["write", "edit"]));
    let output = project.cli(&["lock", "main.kscript"]);
    assert_eq!(result(&output, true), Err("KS_GRANT".into()));
    project.grant(json!(["read"]));
    project.ok(&["lock", "main.kscript"]);

    project.write("files/index.kscript", LIBRARY);
    project.grant(json!(["read", "write", "edit"]));
    for (main, code) in [
        ("let text: string = files.bytes(\"a\")", "KS_TYPE"),
        ("files.create(\"a\", \"text\")", "KS_TYPE"),
        ("files.bytes(\"a\", \"0\")", "KS_TYPE"),
    ] {
        project.write(
            "main.kscript",
            &format!("import \"acme/files\" as files\n{main}\n"),
        );
        let output = project.cli(&["lock", "main.kscript"]);
        assert_eq!(result(&output, true), Err(code.into()), "{main}");
    }
}

/// A `parallel` entry may read bytes early, and the block's answer is the same.
#[test]
fn a_parallel_block_reads_bytes() {
    let project = project("parallel");
    project.both(
        r#"let both = parallel {
    first: files.bytes("a"),
    second: files.bytes("b", 1, 2)
}
echo both.first->toBase64()
echo both.second->toBase64()"#,
        &["--read", "data"],
        |data| {
            fs::write(data.join("a"), [0xff, 0]).unwrap();
            fs::write(data.join("b"), [1, 0xfe, 3]).unwrap();
        },
        |found, _| assert_eq!(found, words(&["/wA=", "/gM="])),
    );
}

#[cfg(feature = "fast-build")]
#[test]
fn a_fast_build_has_the_same_files() {
    let project = project("fast");
    project.main("files.create(\"b\", files.bytes(\"a\", 1))\necho files.size(\"b\")");
    let app = project
        .0
        .join(format!("app{}", std::env::consts::EXE_SUFFIX));
    let out = app.to_str().unwrap();
    let mut args = vec!["build", "main.kscript", "--out", out, "--fast"];
    if cfg!(fast_musl) {
        args.extend(["--target", "x86_64-unknown-linux-musl"]);
    }
    project.ok(&args);
    project.run(
        Some(&app),
        &flags("--write"),
        |data| fs::write(data.join("a"), all()).unwrap(),
        |found, data| {
            assert_eq!(found, words(&["999"]));
            assert_eq!(fs::read(data.join("b")).unwrap(), all()[1..]);
        },
    );
}
