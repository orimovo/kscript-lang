//! `temp:` names: a folder of the run's own, which needs no grant, takes no
//! part in the granted folders and is gone when the run ends.
#![cfg(feature = "host")]
use crate::support::program::Program;
use serde_json::json;
use std::{path::Path, process::Command, process::Output};

const LIBRARY: &str = r#"export fn write(name: string, text: string) { hostWrite(name, text) }
export fn append(name: string, text: string) { hostAppend(name, text) }
export fn read(name: string): string => hostRead(name)
export fn list(): map => hostList("temp:", true)
export fn folder(name: string) { hostCreateFolder(name) }
export fn copy(from: string, to: string) { hostCopy(from, to) }
export fn move(from: string, to: string) { hostMove(from, to) }
export fn delete(name: string) { hostDelete(name, true) }
export fn head(): string => hostReceive("\r\n\r\n")
export fn reply(text: string) { hostSend(text) }
"#;

fn program(source: &str) -> Program {
    let library = json!({"schemaVersion": 1, "name": "acme/disk", "kind": "library",
        "version": "1.0.0", "exports": {".": "index.kscript"}, "capabilities": [],
        "dependencies": {}});
    let own = json!({"schemaVersion": 1, "dependencies": {
        "acme/disk": {"path": "disk", "host": ["read", "write", "edit", "listen"]}}});
    Program::new(&format!("import \"acme/disk\" as disk\n{source}"))
        .file("kscript.json", &own.to_string())
        .file("disk/kscript.json", &library.to_string())
        .file("disk/index.kscript", LIBRARY)
        .file("kept.txt", "kept")
}

/// The run and the built program, each with a folder for temporary files that
/// has to be empty again afterwards.
fn both(program: &Program, args: &[&str]) -> [Output; 2] {
    let binary = program
        .0
        .join(format!("app{}", std::env::consts::EXE_SUFFIX));
    if !binary.exists() {
        program.invoke("lock", &[], 0);
        program.invoke("build", &["--out", binary.to_str().unwrap()], 0);
    }
    let started = |command: &mut Command, name: &str| {
        let temp = program.0.join(name);
        let _ = std::fs::create_dir(&temp);
        let output = command
            .args(args)
            .current_dir(&program.0)
            .env("TMPDIR", &temp)
            .env("TMP", &temp)
            .env("TEMP", &temp)
            .output()
            .unwrap();
        assert_eq!(left(&temp), 0, "{output:?}");
        output
    };
    let mut run = Command::new(env!("CARGO_BIN_EXE_kscript"));
    run.arg("run").arg(program.0.join("main.kscript"));
    [
        started(&mut run, "run-temp"),
        started(&mut Command::new(&binary), "built-temp"),
    ]
}

fn left(folder: &Path) -> usize {
    std::fs::read_dir(folder).unwrap().count()
}

#[test]
fn a_temp_name_needs_no_grant_and_its_folder_goes_with_the_run() {
    let program = program(
        r#"disk.folder("temp:sub")
disk.write("temp:a.txt", "one")
disk.copy("temp:a.txt", "temp:sub/b.txt")
disk.append("temp:sub/b.txt", " two")
disk.move("temp:a.txt", "temp:c.txt")
echo disk.read("temp:sub/b.txt")
echo disk.list().items.length
disk.delete("temp:sub")
"#,
    );
    for output in both(&program, &[]) {
        assert!(output.status.success(), "{output:?}");
        // `run` gives it as JSON to a pipe, a built program as it is.
        let shown = String::from_utf8_lossy(&output.stdout).replace("\\n", "\n");
        assert!(shown.contains("one two\n3"), "{shown}");
    }
}

#[test]
fn a_temp_name_reaches_nothing_outside_its_folder() {
    for wrong in [
        r#"echo disk.read("temp:../kept.txt")"#,
        r#"echo disk.read("temp:/etc/hostname")"#,
        r#"echo disk.read("kept.txt")"#,
        r#"disk.copy("temp:a", "out.txt")"#,
        r#"disk.copy("kept.txt", "temp:a")"#,
        r#"disk.move("kept.txt", "temp:a")"#,
        r#"disk.delete("temp:")"#,
    ] {
        let program = program(&format!("disk.write(\"temp:a\", \"x\")\n{wrong}\n"));
        for output in both(&program, &[]) {
            assert!(!output.status.success(), "{wrong} {output:?}");
        }
        assert!(!program.0.join("out.txt").exists(), "{wrong}");
    }
    // A grant of the program's folder changes nothing about that.
    let program = program("disk.move(\"kept.txt\", \"temp:a\")\n");
    for output in both(&program, &["--edit", "."]) {
        assert!(!output.status.success(), "{output:?}");
    }
    assert!(program.0.join("kept.txt").exists());
}

#[test]
fn each_test_case_has_a_folder_of_its_own() {
    // A file is written only once, so a shared folder would fail the second.
    let program = program("").file(
        "a.test.kscript",
        "import \"acme/disk\" as disk\nfn testOne() { disk.write(\"temp:a\", \"x\") }\nfn testTwo() { disk.write(\"temp:a\", \"y\") }\n",
    );
    program.invoke("lock", &[], 0);
    let locked = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&program.0)
        .args(["lock", "--tests"])
        .output()
        .unwrap();
    assert!(locked.status.success(), "{locked:?}");
    let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&program.0)
        .args(["test", "a.test.kscript", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn each_request_of_a_site_has_a_folder_of_its_own() {
    use std::io::{Read, Write};
    let program = program(
        r#"let head = disk.head()
disk.write("temp:seen", head)
disk.reply("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
"#,
    );
    program.invoke("lock", &[], 0);
    let temp = program.0.join("site-temp");
    std::fs::create_dir(&temp).unwrap();
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = free.local_addr().unwrap();
    drop(free);
    let mut site = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&program.0)
        .args(["serve", "main.kscript", "--listen", &address.to_string()])
        .env("TMPDIR", &temp)
        .env("TMP", &temp)
        .env("TEMP", &temp)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let ask = || {
        for _ in 0..1000 {
            if let Ok(mut stream) = std::net::TcpStream::connect(address) {
                let _ = stream.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n");
                let mut answer = String::new();
                let _ = stream.read_to_string(&mut answer);
                return answer;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        String::new()
    };
    let answers = [ask(), ask()];
    // The folder goes with the request, soon after the answer is out.
    let mut held = left(&temp);
    for _ in 0..500 {
        if held == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        held = left(&temp);
    }
    site.kill().unwrap();
    site.wait().unwrap();
    for answer in answers {
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    }
    assert_eq!(held, 0);
}

#[test]
fn test_data_is_of_each_file_or_of_each_case() {
    // Without a catalogue there is no `kscript/io` to add.
    if crate::support::catalogue().is_none() {
        return;
    }
    // A file is written only once, so data that stays fails the second case.
    for (data, passed) in [("case", 2), ("file", 1)] {
        let program = Program::new("")
            .file(
                "kscript.json",
                &format!(r#"{{"schemaVersion":1,"name":"acme/kept","test":{{"data":"{data}"}}}}"#),
            )
            .file(
                "a.test.kscript",
                "import \"kscript/io\" as io\nfn testOne() { assert(io.app(\"data\")->write(\"a\", \"x\")) }\nfn testTwo() { assert(io.app(\"data\")->write(\"a\", \"x\")) }\n",
            );
        let run = |args: &[&str]| {
            Command::new(env!("CARGO_BIN_EXE_kscript"))
                .current_dir(&program.0)
                .args(args)
                .output()
                .unwrap()
        };
        let added = run(&["lib", "add", "kscript/io"]);
        assert!(added.status.success(), "{added:?}");
        let locked = run(&["lock", "--tests"]);
        assert!(locked.status.success(), "{locked:?}");
        let out = run(&["test", "a.test.kscript", "--app-data", "--json"]);
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(report["result"]["passed"], passed, "{data} {report}");
    }
}
