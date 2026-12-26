//! `hostTalk` keeps one connection for the calls of a run, and each request of
//! a server has its own. Rules: docs/security.md, "Kept connections". Row 05-058.
#![cfg(feature = "host")]
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn project(label: &str, main: &str) -> Project {
    let root = std::env::temp_dir().canonicalize().unwrap();
    let project = Project(root.join(format!("ks-talk-{label}-{}", std::process::id())));
    let _ = fs::remove_dir_all(&project.0);
    fs::create_dir_all(project.0.join("lib")).unwrap();
    let put = |file: &str, text: &str| fs::write(project.0.join(file), text).unwrap();
    put(
        "lib/kscript.json",
        r#"{"schemaVersion":1,"name":"acme/lib","kind":"library","version":"1.0.0",
        "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
    );
    put(
        "lib/index.kscript",
        "export fn talk(line: string): string => hostTalk(\"{line}\\n\", \"\\n\")\n\
         export fn next(): string => hostReceive(\"\\n\")\n\
         export fn reply(text: string): bool => hostSend(text)\n",
    );
    put(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/lib":{"path":"lib","host":["connect","listen"]}}}"#,
    );
    put(
        "main.kscript",
        &format!("import \"acme/lib\" as lib\n{main}\n"),
    );
    let locked = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&project.0)
        .args(["lock", "main.kscript"])
        .output()
        .unwrap();
    assert!(locked.status.success(), "{locked:?}");
    project
}

/// Answers each line with the number of its connection and the line.
fn echo() -> (String, Arc<AtomicUsize>) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap().to_string();
    let count = Arc::new(AtomicUsize::new(0));
    let accepted = Arc::clone(&count);
    thread::spawn(move || {
        for peer in server.incoming().flatten() {
            let number = accepted.fetch_add(1, Ordering::SeqCst) + 1;
            thread::spawn(move || {
                let mut writer = peer.try_clone().unwrap();
                for line in BufReader::new(peer).lines().map_while(Result::ok) {
                    if writeln!(writer, "{number}:{line}").is_err() {
                        break;
                    }
                }
            });
        }
    });
    (address, count)
}

#[test]
fn the_next_message_can_depend_on_the_answer() {
    let (address, count) = echo();
    let project = project(
        "run",
        "let first = lib.talk(\"a\")\necho lib.talk(first->trim())",
    );
    let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&project.0)
        .args(["main.kscript", "--connect", &address])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(said.contains("1:1:a"), "{said}");
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn a_request_of_a_server_gets_a_connection_of_its_own() {
    let (address, count) = echo();
    let project = project(
        "serve",
        "let name = lib.next()\nlib.reply(\"{lib.talk(\"a\")}{lib.talk(name->trim())}\")",
    );
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let listen = free.local_addr().unwrap().to_string();
    drop(free);
    let mut server = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&project.0)
        .args(["main.kscript", "--serve", "--workers", "1"])
        .args(["--listen", &listen, "--connect", &address])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let ask = |name: &str| {
        let mut stream = (0..1500)
            .find_map(|_| {
                thread::sleep(Duration::from_millis(10));
                TcpStream::connect(&listen).ok()
            })
            .expect("the server does not listen");
        writeln!(stream, "{name}").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    };
    let (first, second) = (ask("b"), ask("c"));
    let _ = server.kill();
    let _ = server.wait();
    assert_eq!(first, "1:a\n1:b\n");
    assert_eq!(second, "2:a\n2:c\n");
    assert_eq!(count.load(Ordering::SeqCst), 2);
}
