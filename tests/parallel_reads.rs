//! Plan step 11: a `parallel` entry may read through the host, and only read.
//! Entries still run in order. Rules: docs/language.md, "Parallel blocks".
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(label: &str, grants: &[&str], library: &str, main: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-parallel-reads-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("lib")).unwrap();
        fs::create_dir(root.join("data")).unwrap();
        fs::create_dir(root.join("provider")).unwrap();
        let project = Self(root);
        project.write("data/note.txt", "héllo");
        project.write(
            "lib/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/lib","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
        );
        let manifest = json!({"schemaVersion":1,"dependencies":{
            "acme/lib":{"path":"lib","host":grants}}});
        project.write("kscript.json", &manifest.to_string());
        project.sources(library, main);
        project
    }

    fn sources(&self, library: &str, main: &str) {
        self.write("lib/index.kscript", library);
        let named = if library.contains("modifier cache") {
            " { cache }"
        } else {
            ""
        };
        self.write(
            "main.kscript",
            &format!("import \"acme/lib\" as lib{named}\n{main}"),
        );
    }

    fn write(&self, file: &str, contents: &str) {
        fs::write(self.0.join(file), contents).unwrap();
    }

    fn run(&self, program: &str, args: &[&str]) -> Output {
        Command::new(program)
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap()
    }

    fn cli(&self, args: &[&str]) -> Output {
        self.run(env!("CARGO_BIN_EXE_kscript"), args)
    }

    fn lock_code(&self) -> String {
        failure(&self.cli(&["lock", "main.kscript"]))
    }
}

fn failure(output: &Output) -> String {
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    match serde_json::from_slice::<Value>(&output.stdout) {
        Ok(result) => result["diagnostics"][0]["code"].as_str().unwrap().into(),
        Err(_) => String::from_utf8_lossy(&output.stderr)
            .split_whitespace()
            .next()
            .unwrap()
            .into(),
    }
}

// A build without `host` has no host operation at all, so there is nothing to
// admit: the delegation is not accepted and the name is unknown.
#[cfg(not(feature = "host"))]
#[test]
fn the_production_build_has_no_provider_or_redis_read() {
    for (label, grant, call) in [
        ("omitted", "service", "hostServiceRead([\"sql.query\"])"),
        ("no-redis", "connect", "hostRedisRead([\"PING\"])"),
    ] {
        let library = format!("export fn row(): any => {call}\n");
        let main = "let r = parallel { a: lib.row() }\n";
        let project = Project::new(label, &[grant], &library, main);
        assert_eq!(project.lock_code(), "KS_MANIFEST", "{call}");
        fs::remove_file(project.0.join("kscript.json")).unwrap();
        project.write("alone.kscript", &format!("echo {call}\n"));
        let output = project.cli(&["check", "alone.kscript"]);
        assert_eq!(failure(&output), "KS_CALL", "{call}");
    }
}

#[cfg(feature = "host")]
mod host {
    use super::*;

    const LIBRARY: &str = r#"
export fn text(name: string): string => hostRead(name)
export fn size(text: string): int => hostByteLength(text)
export fn ask(fields: list<string>): any => hostServiceRead(fields)
export fn send(fields: list<string>): any => hostService(fields)
"#;

    #[test]
    fn everything_but_a_listed_read_is_refused() {
        let grants = [
            "read",
            "write",
            "connect",
            "listen",
            "exec",
            "service",
            "clock",
            "env:APP_TOKEN",
        ];
        let project = Project::new("refused", &grants, LIBRARY, "");
        for call in [
            "hostWrite(\"a\", \"b\")",
            "hostExchange(\"a\", \"b\")",
            "hostProcess([\"a\"])",
            // The name of a read does not make this operation one.
            "hostService([\"sql.query\", \"SELECT 1\", \"0\"])",
            "hostClock()",
            "hostEnv(\"APP_TOKEN\")",
            "hostReceive(\"a\")",
            "hostReceiveBytes(1)",
            "hostSend(\"a\")",
            "hostSocket({ op: \"next\" })",
        ] {
            let library = format!(
                "fn deep(n: int): any => {call}\nexport fn go(n: int): any => deep(n)\n\
                 export fn both(n: int): any => [hostRead(\"note.txt\"), deep(n)]\n"
            );
            for entry in [
                "lib.go(1)",
                "lib.both(1)",
                "[1]->map(lib.go)",
                "[1]->map(fn(n) => lib.go(n))",
                "parallel { b: lib.go(1) }",
            ] {
                project.sources(&library, &format!("let r = parallel {{ a: {entry} }}\n"));
                assert_eq!(project.lock_code(), "KS_PARALLEL", "{call} {entry}");
            }
            // Outside a block the same call is allowed.
            project.sources(&library, "let r = lib.go(1)\n");
            let output = project.cli(&["lock", "main.kscript"]);
            assert!(output.status.success(), "{call}: {output:?}");
        }
        // A target known only at run time could be any function, so it is
        // refused whatever it holds.
        for main in [
            "let all = [lib.send]\nlet r = parallel { a: all[0]([\"sql.query\"]) }\n",
            "let all = [lib.text]\nlet r = parallel { a: all[0](\"note.txt\") }\n",
            "fn run(f: fn(string): string): string => f(\"note.txt\")\n\
             let r = parallel { a: run(lib.text) }\n",
        ] {
            project.sources(LIBRARY, main);
            assert_eq!(project.lock_code(), "KS_PARALLEL", "{main}");
        }
    }

    #[test]
    fn a_read_needs_the_same_permission_inside_a_block() {
        for (grants, main) in [
            (&["service"][..], "let r = parallel { a: lib.go() }\n"),
            (&["write", "service"], "let r = parallel { a: lib.go() }\n"),
        ] {
            let library = "export fn go(): string => hostRead(\"note.txt\")\n";
            let project = Project::new("read", grants, library, main);
            assert_eq!(project.lock_code(), "KS_GRANT", "{grants:?}");
        }
        for grants in [&["read"][..], &["exec", "connect"]] {
            let library = "export fn go(): any => hostServiceRead([\"sql.query\"])\n";
            let main = "let r = parallel { a: lib.go() }\n";
            let project = Project::new("service", grants, library, main);
            assert_eq!(project.lock_code(), "KS_GRANT", "{grants:?}");
        }
        for grants in [&["read"][..], &["exec", "service"]] {
            let library = "export fn go(): any => hostRedisRead([\"PING\"])\n";
            let main = "let r = parallel { a: lib.go() }\n";
            let project = Project::new("redis-grant", grants, library, main);
            assert_eq!(project.lock_code(), "KS_GRANT", "{grants:?}");
        }
        // Application code holds no host operation, in a block or out.
        let main = "let r = parallel { a: hostServiceRead([\"sql.query\"]) }\n";
        let project = Project::new("app", &["service"], LIBRARY, main);
        assert_eq!(project.lock_code(), "KS_CALL");
    }

    /// The VM and every standalone backend this CLI can produce.
    fn programs(project: &Project) -> Vec<String> {
        let locked = project.cli(&["lock", "main.kscript"]);
        assert!(locked.status.success(), "{locked:?}");
        let mut all = vec![String::new()];
        let mut modes = vec!["--native"];
        if cfg!(feature = "fast-build") {
            modes.push("--fast");
        }
        for mode in modes {
            let app = project
                .0
                .join(format!("app{mode}{}", std::env::consts::EXE_SUFFIX));
            let app = app.to_str().unwrap().to_owned();
            let built = project.cli(&["build", "main.kscript", "--out", &app, mode]);
            assert!(built.status.success(), "{mode}: {built:?}");
            all.push(app);
        }
        all
    }

    fn start(project: &Project, program: &str, flags: &[&str]) -> Output {
        if program.is_empty() {
            project.cli(&[&["run", "main.kscript"], flags].concat())
        } else {
            project.run(program, flags)
        }
    }

    fn printed(output: &Output, program: &str) -> String {
        assert!(output.status.success(), "{program}: {output:?}");
        if program.is_empty() {
            let result: Value = serde_json::from_slice(&output.stdout).unwrap();
            result["result"]["output"]
                .as_str()
                .unwrap()
                .trim_end()
                .into()
        } else {
            String::from_utf8_lossy(&output.stdout).trim_end().into()
        }
    }

    #[test]
    fn file_reads_agree_on_every_backend_and_need_the_run_grant() {
        let main = "let r = parallel { text: lib.text(\"note.txt\"), size: lib.size(\"é\"), n: 1 }\n\
                    echo \"{r.text} {r.size} {r.n}\"\n";
        let project = Project::new("files", &["read"], LIBRARY_FILES, main);
        for program in programs(&project) {
            let output = start(&project, &program, &["--read", "data"]);
            assert_eq!(printed(&output, &program), "héllo 2 1");
            assert_eq!(failure(&start(&project, &program, &[])), "KS_GRANT");
            assert_eq!(
                failure(&start(&project, &program, &["--write", "data"])),
                "KS_GRANT"
            );
        }
    }

    // Text read in an entry is untyped data, so its literal field names the
    // struct. A union made in an entry keeps its struct in the block's result.
    #[test]
    fn a_union_read_or_made_in_an_entry_keeps_its_struct() {
        const TYPES: &str = "struct Cat { name: string }\nstruct Dog { name: string }\ntype Pet = Cat | Dog\n\
             struct Usa { country: \"US\", zip: string }\nstruct Gb { country: \"GB\", postcode: string }\ntype Any = Usa | Gb\n\
             fn pet(dog: bool): Pet {\n    if dog { return Dog(name: \"x\") }\n    return Cat(name: \"x\")\n}\n\
             fn say(p: Pet): string => match p { Cat => \"cat\", Dog => \"dog\" }\n\
             fn area(m: Any): string => match m { Usa => m.zip, Gb => m.postcode }\n";
        let main = format!(
            "{TYPES}fn load(name: string): Any => lib.text(name)->parseJson()\n\
             let r = parallel {{ cat: pet(false), dog: pet(true), said: say(pet(true)), gb: load(\"gb.json\") }}\n\
             echo \"{{say(r.cat)}} {{say(r.dog)}} {{r.said}} {{area(r.gb)}}\"\n"
        );
        let project = Project::new("unions", &["read"], LIBRARY_FILES, &main);
        project.write("data/gb.json", r#"{"country":"GB","postcode":"N1"}"#);
        for program in programs(&project) {
            let output = start(&project, &program, &["--read", "data"]);
            assert_eq!(printed(&output, &program), "cat dog dog N1");
        }
        let main = format!(
            "{TYPES}fn load(name: string): Pet => lib.text(name)->parseJson()\n\
             let r = parallel {{ a: load(\"gb.json\") }}\n"
        );
        project.sources(LIBRARY_FILES, &main);
        assert_eq!(project.lock_code(), "KS_TYPE");
    }

    const LIBRARY_FILES: &str = "export fn text(name: string): string => hostRead(name)\n\
                                 export fn size(text: string): int => hostByteLength(text)\n";

    const LIBRARY_REDIS: &str = "export fn ask(args: list<string>): string => hostRedisRead(args)\n\
                                 export fn send(data: string): string => hostExchange(data, \"\")\n";

    /// Answers one connection for each reply, in order, and returns what each sent.
    fn redis(replies: &'static [&'static str]) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let server = std::thread::spawn(move || {
            let answer = |reply: &&str| {
                let (mut client, _) = listener.accept().unwrap();
                let mut sent = String::new();
                client.read_to_string(&mut sent).unwrap();
                client.write_all(reply.as_bytes()).unwrap();
                sent
            };
            let sent = replies.iter().map(answer).collect();
            listener.set_nonblocking(true).unwrap();
            assert!(listener.accept().is_err(), "a read was sent twice");
            sent
        });
        (addr, server)
    }

    #[test]
    fn redis_reads_agree_on_every_backend_and_need_the_same_grant() {
        let main = "let r = parallel {\n\
             name: lib.ask([\"GET\", \"né\"]),\n\
             there: lib.ask([\"EXISTS\", \"n\"]),\n\
             up: lib.ask([\"PING\"])\n}\n\
             echo r.name->contains(\"Ann\") and r.there->contains(\":1\") and r.up->contains(\"PONG\")\n\
             lib.send(\"SET\")\n";
        let project = Project::new("redis", &["connect"], LIBRARY_REDIS, main);
        let quit = "*1\r\n$4\r\nQUIT\r\n";
        let expected = [
            format!("*2\r\n$3\r\nGET\r\n$3\r\nné\r\n{quit}"),
            format!("*2\r\n$6\r\nEXISTS\r\n$1\r\nn\r\n{quit}"),
            format!("*1\r\n$4\r\nPING\r\n{quit}"),
            // An ordinary exchange is unchanged.
            "SET".into(),
        ];
        for program in programs(&project) {
            let (addr, server) = redis(&[
                "$3\r\nAnn\r\n+OK\r\n",
                ":1\r\n+OK\r\n",
                "+PONG\r\n+OK\r\n",
                "+OK",
            ]);
            let output = start(&project, &program, &["--connect", &addr]);
            assert_eq!(printed(&output, &program), "true", "{program}");
            assert_eq!(server.join().unwrap(), expected, "{program}");
            assert_eq!(failure(&start(&project, &program, &[])), "KS_GRANT");
        }
        // The first failure stops the block: the later entry is never sent.
        let main = "let r = parallel { a: lib.ask([\"PING\"]), b: lib.ask([\"SET\", \"n\", \"1\"]), c: lib.ask([\"PING\"]) }\n";
        let project = Project::new("redis-stop", &["connect"], LIBRARY_REDIS, main);
        for program in programs(&project) {
            let (addr, server) = redis(&["+PONG\r\n+OK\r\n"]);
            let output = start(&project, &program, &["--connect", &addr]);
            assert_eq!(failure(&output), "KS_READ_ONLY", "{program}");
            assert_eq!(server.join().unwrap().len(), 1, "{program}");
        }
    }

    // A program whose only network call is the read still carries it.
    #[test]
    fn a_redis_read_alone_works_in_a_standalone_program() {
        let library = "export fn ask(args: list<string>): string => hostRedisRead(args)\n";
        let main = "echo lib.ask([\"PING\"])->contains(\"PONG\")\n";
        let project = Project::new("redis-only", &["connect"], library, main);
        for program in programs(&project) {
            let (addr, server) = redis(&["+PONG\r\n+OK\r\n"]);
            let output = start(&project, &program, &["--connect", &addr]);
            assert_eq!(printed(&output, &program), "true", "{program}");
            server.join().unwrap();
        }
    }

    // Answers every frame with one value and keeps the frames it was sent.
    #[cfg(unix)]
    const PROVIDER: &str = r#"#!/bin/sh
echo start >> starts
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" 2>/dev/null >> frames
    printf '\011\000\000\000\000\000\000\000\001\000\000\000v'
done
"#;

    #[cfg(unix)]
    fn provider(project: &Project) -> String {
        use std::os::unix::fs::PermissionsExt;
        project.write("provider/run", PROVIDER);
        let path = project.0.join("provider/run");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path.to_str().unwrap().into()
    }

    #[cfg(unix)]
    fn frame(fields: &[&str]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for field in fields {
            bytes.extend(u32::try_from(field.len()).unwrap().to_le_bytes());
            bytes.extend(field.as_bytes());
        }
        bytes
    }

    #[cfg(unix)]
    #[test]
    fn provider_reads_are_marked_and_run_once_in_order() {
        let main = "let r = parallel {\n\
             row: lib.ask([\"sql.query\", \"SELECT 1\", \"0\"]),\n\
             page: lib.ask([\"http.request\", \"GET\", \"https://a.test\"]),\n\
             head: lib.ask([\"http.request\", \"HEAD\", \"https://a.test\"])\n}\n\
             echo r.row.ok and r.page.ok and r.head.ok\n\
             lib.send([\"sql.query\", \"SELECT 1\", \"0\"])\n";
        let project = Project::new("frames", &["read", "service"], LIBRARY, main);
        let path = provider(&project);
        // An ordinary call is not marked, so what it may do is unchanged.
        // This provider does not offer to stop a read, so it is not asked to.
        let expected = [
            frame(&["features"]),
            frame(&["read", "sql.query", "SELECT 1", "0"]),
            frame(&["read", "http.request", "GET", "https://a.test"]),
            frame(&["read", "http.request", "HEAD", "https://a.test"]),
            frame(&["sql.query", "SELECT 1", "0"]),
        ]
        .concat();
        for program in programs(&project) {
            let output = start(&project, &program, &["--service", &path]);
            assert_eq!(printed(&output, &program), "true", "{program}");
            let frames = project.0.join("provider/frames");
            assert_eq!(fs::read(&frames).unwrap(), expected, "{program}");
            fs::remove_file(frames).unwrap();
            assert_eq!(failure(&start(&project, &program, &[])), "KS_GRANT");
        }
    }

    // The experimental executor discards a failed attempt and runs the block
    // again. A block that reads must not be tried that way.
    #[cfg(unix)]
    #[test]
    fn a_failing_block_reads_once() {
        let main = "fn work(n: int): int {\n var total = 0\n\
             for i in 0..n { if i > total { total += 1 } }\n return total\n}\n\
             fn row(n: int): int { work(n)\nlib.ask([\"sql.query\"])\nreturn work(n) }\n\
             fn outside(n: int): int => [work(n)][n]\n\
             let r = parallel { a: row(20000), b: outside(20000) }\n\
             echo r.a\n";
        let project = Project::new("once", &["read", "service"], LIBRARY, main);
        let path = provider(&project);
        for program in programs(&project) {
            let output = start(&project, &program, &["--service", &path]);
            assert_eq!(failure(&output), "KS_INDEX", "{program}");
            for (file, once) in [
                (
                    "frames",
                    [frame(&["features"]), frame(&["read", "sql.query"])].concat(),
                ),
                ("starts", b"start\n".to_vec()),
            ] {
                let file = project.0.join("provider").join(file);
                assert_eq!(fs::read(&file).unwrap(), once, "{program}");
                fs::remove_file(file).unwrap();
            }
        }
    }

    // A kept function may read in a block: its value comes back without
    // asking again. The slot itself is state, so an entry cannot use it.
    #[cfg(unix)]
    #[test]
    fn a_kept_function_may_read_in_a_block_but_not_be_an_entry() {
        let library = format!(
            "{LIBRARY}
export modifier cache<T> on fn(..): T {{
    let kept = slot.get(call.key)
    if kept != null {{ return kept }}
    let value = next()
    slot.put(call.key, value, 1h)
    return value
}}
"
        );
        let kept = "fn row(id: int): string->cache() {\n\
             let r = parallel { row: lib.ask([\"sql.query\", \"SELECT 1\", \"0\"]), n: id }\n\
             return \"{r.row.ok} {r.n}\"\n}\n";
        let main = format!("{kept}echo row(1)\necho row(1)\n");
        let project = Project::new("kept", &["read", "service"], &library, &main);
        let path = provider(&project);
        for program in programs(&project) {
            let output = start(&project, &program, &["--service", &path]);
            assert_eq!(printed(&output, &program), "true 1\ntrue 1", "{program}");
            let frames = project.0.join("provider/frames");
            let once = [
                frame(&["features"]),
                frame(&["read", "sql.query", "SELECT 1", "0"]),
            ]
            .concat();
            assert_eq!(fs::read(&frames).unwrap(), once, "{program}");
            fs::remove_file(frames).unwrap();
        }
        project.sources(
            &library,
            &format!("{kept}let r = parallel {{ a: row(1) }}\n"),
        );
        assert_eq!(project.lock_code(), "KS_PARALLEL");
    }

    #[cfg(unix)]
    #[test]
    fn an_operation_that_is_not_a_read_never_starts_the_provider() {
        let main = "let r = parallel { a: lib.ask([\"sql.query\"]) }\n";
        let project = Project::new("writes", &["read", "service"], LIBRARY, main);
        let path = provider(&project);
        for (index, fields) in [
            "[\"sql.execute\", \"DELETE FROM a\", \"0\"]",
            "[\"sql.transaction\", \"DELETE FROM a\", \"0\"]",
            "[\"http.request\", \"POST\", \"https://a.test\"]",
            "[\"http.request\", \"get\", \"https://a.test\"]",
            "[\"SQL.query\", \"SELECT 1\", \"0\"]",
            // The mark is the host's to add.
            "[\"read\", \"sql.query\", \"SELECT 1\", \"0\"]",
            // Not visible in the source.
            "[\"sql.\" + (r.n == 1 ? \"execute\" : \"query\")]",
        ]
        .into_iter()
        .enumerate()
        {
            let main = format!(
                "let r = {{ n: 1 }}\nlet fields = {fields}\n\
                 let done = parallel {{ a: lib.ask(fields) }}\n"
            );
            project.sources(LIBRARY, &main);
            // One standalone build is enough to show parity, and each is slow.
            let all = if index == 0 {
                programs(&project)
            } else {
                let locked = project.cli(&["lock", "main.kscript"]);
                assert!(locked.status.success(), "{fields}: {locked:?}");
                vec![String::new()]
            };
            for program in all {
                let output = start(&project, &program, &["--service", &path]);
                assert_eq!(failure(&output), "KS_READ_ONLY", "{fields} {program}");
            }
        }
        assert!(!project.0.join("provider/starts").exists());
    }
}
