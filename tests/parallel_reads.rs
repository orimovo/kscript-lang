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
        let output = self.run(env!("CARGO_BIN_EXE_kscript"), args);
        crate::support::ended(args, &output);
        output
    }

    fn lock_code(&self) -> String {
        failure(&self.cli(&["lock", "main.kscript"]))
    }
}

fn failure(output: &Output) -> String {
    assert!(matches!(output.status.code(), Some(1 | 3)), "{output:?}");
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
            "edit",
            "ask",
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
            // Looking would be safe. No block has needed it yet.
            "hostStat(\"a\")",
            "hostList(\"\", true)",
            "hostCreateFolder(\"a\")",
            "hostCopy(\"a\", \"b\")",
            "hostReplace(\"a\", \"b\")",
            "hostAppend(\"a\", \"b\")",
            "hostMove(\"a\", \"b\")",
            "hostDelete(\"a\", true)",
            "hostAsk(\"a\")",
            "hostAskHidden(\"a\")",
            "hostTerminal()",
            "hostPrintError(\"a\")",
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
             let _ = lib.send(\"SET\")\n";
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
            // The reads may come in any order. The exchange after them may not.
            let (addr, server) = redis_until_quiet(|sent| {
                let reply = match sent.split("\r\n").nth(2) {
                    Some("GET") => "$3\r\nAnn\r\n+OK\r\n",
                    Some("EXISTS") => ":1\r\n+OK\r\n",
                    Some("PING") => "+PONG\r\n+OK\r\n",
                    _ => "+OK",
                };
                reply.into()
            });
            let output = start(&project, &program, &["--connect", &addr]);
            assert_eq!(printed(&output, &program), "true", "{program}");
            let mut sent = server();
            sent[..3].sort_by_key(|sent| expected.iter().position(|e| e == sent));
            assert_eq!(sent, expected, "{program}");
            assert_eq!(failure(&start(&project, &program, &[])), "KS_GRANT");
        }
        // The first failure ends the block. What is not a read is never sent.
        // The entry after it may have been, since reads can start early.
        let main = "let r = parallel { a: lib.ask([\"PING\"]), b: lib.ask([\"SET\", \"n\", \"1\"]), c: lib.ask([\"PING\"]) }\n";
        let project = Project::new("redis-stop", &["connect"], LIBRARY_REDIS, main);
        for program in programs(&project) {
            let (addr, server) = redis_until_quiet(|_| "+PONG\r\n+OK\r\n".into());
            let output = start(&project, &program, &["--connect", &addr]);
            assert_eq!(failure(&output), "KS_READ_ONLY", "{program}");
            let sent = server();
            assert!((1..=2).contains(&sent.len()), "{program}: {sent:?}");
            assert_only_sent(&sent, &[&expected[2]], &program);
        }
    }

    // Helper threads get copies of what an entry uses. A copy without its cover
    // would be sent from there, although the caller then refuses it. The first
    // reply comes late, so a helper has the time to do that.
    #[test]
    fn a_hidden_value_is_never_sent_by_a_helper() {
        let main = "let token: any = \"s3cret\"->hide()\n\
             let r = parallel { a: lib.ask([\"PING\"]), b: lib.ask([\"GET\", token]) }\n\
             echo r.b\n";
        let project = Project::new("redis-hidden", &["connect"], LIBRARY_REDIS, main);
        for program in programs(&project) {
            let (addr, server) = redis_until_quiet(|_| {
                std::thread::sleep(std::time::Duration::from_millis(300));
                "+PONG\r\n+OK\r\n".into()
            });
            let output = start(&project, &program, &["--connect", &addr]);
            assert_eq!(failure(&output), "KS_HIDDEN", "{program}");
            let ping = "*1\r\n$4\r\nPING\r\n*1\r\n$4\r\nQUIT\r\n";
            assert_only_sent(&server(), &[ping], &program);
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

    // Answers every frame with one value and keeps each frame it was sent, in
    // a file of its own: several of these can run at once.
    #[cfg(unix)]
    const PROVIDER: &str = r#"#!/bin/sh
echo start >> starts
n=0
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" 2>/dev/null > "frame.$$.$n"
    n=$((n + 1))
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

    /// How many providers started, and what they were asked, sorted. Each is
    /// first asked what it can do. Clears both.
    #[cfg(unix)]
    fn frames(project: &Project) -> (usize, Vec<Vec<u8>>) {
        let mut starts = 0;
        let mut asked = Vec::new();
        for file in fs::read_dir(project.0.join("provider")).unwrap() {
            let path = file.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            if name == "starts" {
                starts = fs::read_to_string(&path).unwrap().lines().count();
            } else if name.starts_with("frame.") {
                let sent = fs::read(&path).unwrap();
                // One stopped before its first byte leaves an empty file.
                if !sent.is_empty() && sent != frame(&["features"]) {
                    asked.push(sent);
                }
            } else {
                continue;
            }
            fs::remove_file(path).unwrap();
        }
        asked.sort();
        (starts, asked)
    }

    #[cfg(unix)]
    #[test]
    fn provider_reads_are_marked_and_run_once() {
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
        let mut expected = vec![
            frame(&["read", "sql.query", "SELECT 1", "0"]),
            frame(&["read", "http.request", "GET", "https://a.test"]),
            frame(&["read", "http.request", "HEAD", "https://a.test"]),
            frame(&["sql.query", "SELECT 1", "0"]),
        ];
        expected.sort();
        for program in programs(&project) {
            let output = start(&project, &program, &["--service", &path]);
            assert_eq!(printed(&output, &program), "true", "{program}");
            let (starts, frames) = frames(&project);
            // The caller's own, and at most one for each helper thread.
            assert!((1..=4).contains(&starts), "{program}: {starts}");
            assert_eq!(frames, expected, "{program}");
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
             fn row(n: int): int { let _ = work(n)\nlib.ask([\"sql.query\"])\nreturn work(n) }\n\
             fn outside(n: int): int => [work(n)][n]\n\
             let r = parallel { a: row(20000), b: outside(20000) }\n\
             echo r.a\n";
        let project = Project::new("once", &["read", "service"], LIBRARY, main);
        let path = provider(&project);
        for program in programs(&project) {
            let output = start(&project, &program, &["--service", &path]);
            assert_eq!(failure(&output), "KS_INDEX", "{program}");
            let once = (1, vec![frame(&["read", "sql.query"])]);
            assert_eq!(frames(&project), once, "{program}");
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
            let once = (1, vec![frame(&["read", "sql.query", "SELECT 1", "0"])]);
            assert_eq!(frames(&project), once, "{program}");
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

    /// Holds every reply until `together` connections have asked, so the
    /// block ends only if its reads overlap. Returns what each one sent.
    fn meeting(
        together: usize,
        total: usize,
        reply: fn(&str) -> String,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let server = std::thread::spawn(move || {
            let mut waiting = Vec::new();
            let mut sent = Vec::new();
            for n in 1..=total {
                let (mut client, _) = listener.accept().unwrap();
                let mut text = String::new();
                client.read_to_string(&mut text).unwrap();
                waiting.push((client, text));
                if n == total || waiting.len() == together {
                    // The last to ask is answered first.
                    while let Some((mut client, text)) = waiting.pop() {
                        // A stopped read has closed its connection.
                        let _ = client.write_all(reply(&text).as_bytes());
                        sent.push(text);
                    }
                }
            }
            sent.sort();
            sent
        });
        (addr, server)
    }

    /// The key of a `GET`, as its value.
    fn echoed(request: &str) -> String {
        let key = request.split("\r\n").nth(4).unwrap();
        format!("${}\r\n{key}\r\n+OK\r\n", key.len())
    }

    #[test]
    fn reads_of_one_block_overlap_on_every_backend_and_run_once() {
        let main = "fn get(prefix: string, n: int): string => lib.ask([\"GET\", \"{prefix}{n}\"])\n\
             let prefix = \"a longer key than fits inline: \"\nlet more = { n: 3 }\n\
             let r = parallel { a: get(prefix, 1), b: get(prefix, 2), c: get(prefix, more.n), d: get(prefix, 4) }\n\
             echo r.a->contains(\"inline: 1\") and r.b->contains(\"inline: 2\") and r.c->contains(\"inline: 3\") and r.d->contains(\"inline: 4\")\n";
        let project = Project::new("overlap", &["connect"], LIBRARY_REDIS, main);
        for program in programs(&project) {
            let (addr, server) = meeting(4, 4, echoed);
            let output = start(&project, &program, &["--connect", &addr]);
            assert_eq!(printed(&output, &program), "true", "{program}");
            let sent = server.join().unwrap();
            for (n, sent) in (1..).zip(&sent) {
                assert!(sent.contains(&format!("inline: {n}")), "{program}: {sent}");
            }
        }
    }

    // The second read of an entry depends on its first, and a loop decides how
    // many there are. Each is still asked for once.
    #[test]
    fn dependent_reads_in_an_entry_are_asked_for_once_each() {
        let main = "fn chain(name: string): int {\n var at = name\n var size = 0\n\
             for i in 0..3 { at = lib.ask([\"GET\", \"{at}{i}\"])->slice(4, 4 + name.length + i + 1)\n size += at.length }\n return size\n}\n\
             let r = parallel { a: chain(\"a\"), b: chain(\"b\"), c: chain(\"c\"), d: chain(\"d\"), e: chain(\"e\") }\n\
             echo r.a + r.b + r.c + r.d + r.e\n";
        let project = Project::new("chain", &["connect"], LIBRARY_REDIS, main);
        for program in programs(&project) {
            let (addr, server) = meeting(1, 15, echoed);
            let output = start(&project, &program, &["--connect", &addr]);
            assert_eq!(printed(&output, &program), "45", "{program}");
            let mut sent = server.join().unwrap();
            sent.dedup();
            assert_eq!(sent.len(), 15, "{program}");
        }
    }

    // Whatever finishes first, the failure is the one the written order meets,
    // at the same instruction as when nothing is read ahead.
    #[test]
    fn a_failure_is_the_first_in_the_order_written() {
        let main = "fn get(n: int): string => lib.ask([\"GET\", \"{n}\"])\n\
             fn odd(n: int): string => [get(n)][n]\n\
             let r = parallel { a: get(0), b: odd(5), c: lib.ask([\"SET\", \"x\", \"1\"]), d: get(3) }\n\
             echo r.a\n";
        let project = Project::new("first", &["connect"], LIBRARY_REDIS, main);
        for program in programs(&project) {
            let (addr, server) = redis_until_quiet(echoed);
            let output = start(&project, &program, &["--connect", &addr]);
            assert_eq!(failure(&output), "KS_INDEX", "{program}");
            let get = |n: u8| format!("*2\r\n$3\r\nGET\r\n$1\r\n{n}\r\n*1\r\n$4\r\nQUIT\r\n");
            assert_only_sent(&server(), &[&get(0), &get(5), &get(3)], &program);
        }
    }

    /// Answers any number of reads until told to stop.
    fn redis_until_quiet(reply: fn(&str) -> String) -> (String, impl FnOnce() -> Vec<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let mut all = Vec::new();
            loop {
                let (mut client, _) = listener.accept().unwrap();
                let mut sent = String::new();
                client.read_to_string(&mut sent).unwrap();
                if sent == "stop" {
                    return all;
                }
                all.push(sent.clone());
                // A slow reply does not hold up the others.
                if !sent.is_empty() {
                    std::thread::spawn(move || client.write_all(reply(&sent).as_bytes()));
                }
            }
        });
        let stop = move || {
            let mut client = std::net::TcpStream::connect(addr).unwrap();
            client.write_all(b"stop").unwrap();
            drop(client);
            server.join().unwrap()
        };
        (addr.to_string(), stop)
    }

    /// Every connection of a block that failed sent one of these reads, byte
    /// for byte, or nothing: a helper can be stopped once it has connected and
    /// before it writes. The first read is the caller's own, so it was sent.
    fn assert_only_sent(sent: &[String], reads: &[&str], program: &str) {
        assert!(sent.iter().any(|s| s == reads[0]), "{program}: {sent:?}");
        for one in sent {
            let known = one.is_empty() || reads.contains(&one.as_str());
            assert!(known, "{program}: {sent:?}");
        }
    }

    // This needs between 2 and 3 MiB: more than a thread has by default, and
    // less than a plain run has. Windows gives a plain run 1 MiB.
    #[cfg(not(windows))]
    #[test]
    fn an_entry_can_nest_calls_as_deep_as_outside_a_block() {
        let locals: String = (0..40)
            .map(|i| format!("let v{i} = [n + {i}, n * {i}]\n"))
            .collect();
        let main = format!(
            "fn deep(n: int): int {{\nif n == 0 {{ return lib.size(lib.text(\"note.txt\")) }}\n{locals}\
             let rest = deep(n - 1)\nreturn rest + 0 * (v0[0] + v8[0] + v16[0] + v24[0] + v32[0])\n}}\n\
             let r = parallel {{ a: deep(240), b: deep(240), c: deep(240), d: deep(240) }}\n\
             echo r.a + r.b + r.c + r.d\n"
        );
        let project = Project::new("deep", &["read"], LIBRARY_FILES, &main);
        assert!(project.cli(&["lock", "main.kscript"]).status.success());
        let app = project.0.join("app").to_str().unwrap().to_owned();
        // As users build it: CI builds other tests without optimisation,
        // which takes several times the stack.
        let built = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&project.0)
            .env_remove("KSCRIPT_ENV")
            .env_remove("KSCRIPT_TEST_NO_OPT")
            .args(["build", "main.kscript", "--out", &app, "--native"])
            .output()
            .unwrap();
        assert!(built.status.success(), "{built:?}");
        for program in [String::new(), app] {
            let output = start(&project, &program, &["--read", "data"]);
            assert_eq!(printed(&output, &program), "24", "{program}");
        }
    }

    // A handler outside the block ends it, and the next block starts clean.
    #[test]
    fn a_caught_failure_ends_the_block_and_the_next_one_reads_again() {
        let main = "fn get(n: int): string => lib.ask([\"GET\", \"{n}\"])\n\
             fn odd(n: int): string => [get(n)][n]\n\
             fn bad(n: int): string {\n let r = parallel { a: get(n), b: fail(n), c: get(n + 1), d: get(n + 2) }\n return r.a\n}\n\
             fn fail(n: int): string { get(n + 3)\n throw Validation(message: \"no\", value: \"no\") }\n\
             fn good(n: int): int {\n let r = parallel { a: get(n), b: get(n + 1), c: get(n + 2) }\n return r.a.length + r.b.length + r.c.length\n}\n\
             var total = 0\n\
             for i in 0..5 {\n try { bad(10) } catch Validation { total += 1000 }\n total += good(20)\n}\n\
             try {\n let r = parallel { a: get(30), b: fail(30), c: get(31) }\n total += r.a.length\n} catch Validation { total += good(40) }\n\
             echo total\n";
        let project = Project::new("caught", &["connect"], LIBRARY_REDIS, main);
        // "$2\r\n20\r\n+OK\r\n" is 13 long.
        let expected = (5 * (1000 + 3 * 13) + 3 * 13).to_string();
        for program in programs(&project) {
            let (addr, server) = redis_until_quiet(echoed);
            let output = start(&project, &program, &["--connect", &addr]);
            assert_eq!(printed(&output, &program), expected, "{program}");
            let sent = server();
            let count = |key: &str| {
                let part = format!("\r\n{key}\r\n");
                sent.iter().filter(|sent| sent.contains(&part)).count()
            };
            for key in ["20", "21", "22"] {
                assert_eq!(count(key), 5, "{program}");
            }
            for key in ["40", "41", "42"] {
                assert_eq!(count(key), 1, "{program}");
            }
        }
    }

    /// Answers `yes` and leaves every other read waiting.
    fn stuck() -> (String, std::sync::mpsc::Sender<()>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        listener.set_nonblocking(true).unwrap();
        let (stop, stopped) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            while stopped.try_recv() == Err(std::sync::mpsc::TryRecvError::Empty) {
                if let Ok((mut client, _)) = listener.accept() {
                    client.set_nonblocking(false).unwrap();
                    let mut sent = String::new();
                    client.read_to_string(&mut sent).unwrap();
                    if sent.contains("yes") {
                        client.write_all(echoed(&sent).as_bytes()).unwrap();
                    } else {
                        held.push(client);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        });
        (addr, stop)
    }

    #[test]
    fn a_failure_or_a_deadline_does_not_wait_for_reads_in_flight() {
        use std::time::{Duration, Instant};
        let get = "fn get(key: string): string => lib.ask([\"GET\", key])\n";
        let failing = format!(
            "{get}fn odd(): string => [get(\"yes\")][1]\n\
             let r = parallel {{ a: get(\"yes\"), b: odd(), c: get(\"no\"), d: get(\"no\") }}\n"
        );
        let waiting = format!(
            "{get}let r = parallel {{ a: get(\"yes\"), b: get(\"no\"), c: get(\"no\") }}\n"
        );
        for (main, flags, code) in [
            (failing, &[][..], "KS_INDEX"),
            (waiting, &["--deadline", "1"], "KS_TIMEOUT"),
        ] {
            let project = Project::new("stuck", &["connect"], LIBRARY_REDIS, &main);
            for program in programs(&project) {
                let (addr, _stop) = stuck();
                let started = Instant::now();
                let output = start(&project, &program, &[&["--connect", &addr], flags].concat());
                assert_eq!(failure(&output), code, "{program}");
                // A read outside a request may take 5 s.
                assert!(started.elapsed() < Duration::from_secs(4), "{program}");
            }
        }
    }

    /// Stops a server however its test ends.
    struct Running(std::process::Child);
    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    // A request that fails inside a block leaves nothing behind for the next.
    #[test]
    fn a_failed_request_does_not_affect_the_next_one() {
        use std::io::{Read, Write};
        let library = format!(
            "{LIBRARY_REDIS}export fn next(): string => hostReceive(\"\\n\")\n\
             export fn reply(text: string): bool => hostSend(text)\n"
        );
        let main = "fn get(key: string): string => lib.ask([\"GET\", key])\n\
             fn at(key: string, n: int): string => [get(key)][n]\n\
             fn go(name: string, n: int): int {\n\
             let r = parallel { a: get(\"yes{name}\"), b: at(\"yes\", n), c: get(\"yes c{name}\"), d: get(n == 0 ? \"yes\" : \"no\") }\n\
             return r.a.length + r.b.length + r.c.length + r.d.length\n}\n\
             let name = lib.next()\n\
             lib.reply(\"{go(name, name->startsWith(\"bad\") ? 1 : 0)}\")\n";
        let project = Project::new("serve", &["connect", "listen"], &library, main);
        for program in programs(&project) {
            let (addr, _stop) = stuck();
            let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let listen = port.local_addr().unwrap().to_string();
            drop(port);
            let flags = [
                "--serve",
                "--listen",
                &listen,
                "--workers",
                "2",
                "--connect",
                &addr,
            ];
            let mut command = if program.is_empty() {
                let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
                command.args(["run", "main.kscript"]);
                command
            } else {
                Command::new(&program)
            };
            let server = Running(
                command
                    .current_dir(&project.0)
                    .env_remove("KSCRIPT_ENV")
                    .args(flags)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .unwrap(),
            );
            let ask = |name: &str| {
                let mut client = (0..1500)
                    .find_map(|_| {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                        std::net::TcpStream::connect(&listen).ok()
                    })
                    .unwrap();
                client.write_all(format!("{name}\n").as_bytes()).unwrap();
                let mut reply = String::new();
                let _ = client.read_to_string(&mut reply);
                reply
            };
            let expected = ask("ok");
            assert!(!expected.is_empty(), "{program}");
            for _ in 0..6 {
                let (bad, good) = std::thread::scope(|scope| {
                    let bad = scope.spawn(|| ask("bad"));
                    (ask("ok"), bad.join().unwrap())
                });
                assert_eq!((bad, good), (expected.clone(), String::new()), "{program}");
            }
            drop(server);
        }
    }

    // What a helper sends early stays within the budget of the run.
    #[test]
    fn an_exhausted_step_budget_bounds_the_reads_sent_early() {
        let main = "fn get(k: string): string => lib.ask([\"GET\", k])\n\
             fn many(): int {\n var n = 0\n for i in 0..5000 { n += get(\"{i}\").length }\n return n\n}\n\
             let r = parallel { a: get(\"wait\"), b: many() }\n";
        let project = Project::new("steps", &["connect"], LIBRARY_REDIS, main);
        for program in programs(&project) {
            let (addr, server) = redis_until_quiet(|sent| {
                if sent.contains("wait") {
                    std::thread::sleep(std::time::Duration::from_millis(400));
                }
                echoed(sent)
            });
            let flags = ["--connect", &addr, "--steps", "1000", "--deadline", "20"];
            let output = start(&project, &program, &flags);
            assert_eq!(failure(&output), "KS_STEP_LIMIT", "{program}");
            // Each turn of the loop takes several steps.
            let sent = server().len();
            assert!(sent < 150, "{program}: {sent}");
        }
    }

    /// No provider that wrote its id is still running. Clears the ids.
    #[cfg(unix)]
    fn assert_ended(project: &Project, program: &str) {
        let pids = project.0.join("provider/pids");
        for pid in fs::read_to_string(&pids).unwrap_or_default().lines() {
            let state = Command::new("ps")
                .args(["-o", "stat=", "-p", pid])
                .output()
                .unwrap();
            let state = String::from_utf8_lossy(&state.stdout).trim().to_owned();
            assert!(
                state.is_empty() || state.starts_with('Z'),
                "{program}: {state}"
            );
        }
        let _ = fs::remove_file(pids);
    }

    #[cfg(unix)]
    #[test]
    fn a_provider_that_ignores_the_end_of_its_input_ends_with_the_run() {
        let main = "fn ask(): any => lib.ask([\"sql.query\", \"SELECT 1\", \"0\"])\n\
             let r = parallel { a: ask(), b: ask(), c: ask(), d: ask() }\necho r.d.ok\n";
        let project = Project::new("rest", &["read", "service"], LIBRARY, main);
        let path = provider(&project);
        let script = PROVIDER
            .replace("echo start >> starts", "echo $$ >> pids")
            .replace("|| exit 0", "|| sleep 60");
        project.write("provider/run", &script);
        for program in programs(&project) {
            let output = start(&project, &program, &["--service", &path]);
            assert_eq!(printed(&output, &program), "true", "{program}");
            assert_ended(&project, &program);
        }
    }

    // A silent provider is ended before the program is, and one that a refused
    // operation would need is never started.
    #[cfg(unix)]
    #[test]
    fn no_provider_outlives_a_failed_block_or_starts_for_a_refused_one() {
        use std::os::unix::fs::PermissionsExt;
        const SILENT: &str = r#"#!/bin/sh
echo $$ >> pids
printf '\016\000\000\000\000\000\000\000\006\000\000\000within'
n=0
while [ $n -lt 600 ]; do sleep 0.1; n=$((n + 1)); done
"#;
        let main = "fn ask(): any => lib.ask([\"sql.query\", \"SELECT 1\", \"0\"])\n\
             fn bad(): int {\n var n = 0\n for i in 0..40 { lib.redis([\"GET\", \"x\"]) }\n return [1][1 + 1]\n}\n\
             let r = parallel { b: bad(), c: ask(), d: ask() }\n";
        let library = format!(
            "{LIBRARY}export fn redis(args: list<string>): string => hostRedisRead(args)\n"
        );
        let project = Project::new("silent", &["read", "service", "connect"], &library, main);
        project.write("provider/run", SILENT);
        let path = project.0.join("provider/run");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let service = path.to_str().unwrap();
        for program in programs(&project) {
            let (addr, server) = redis_until_quiet(|_| {
                std::thread::sleep(std::time::Duration::from_millis(5));
                "$-1\r\n+OK\r\n".into()
            });
            let flags = ["--connect", &addr, "--service", service];
            let output = start(&project, &program, &flags);
            assert_eq!(failure(&output), "KS_INDEX", "{program}");
            server();
            assert_ended(&project, &program);
        }
        project.sources(
            &library,
            "let r = parallel { a: lib.redis([\"GET\", \"x\"]), b: lib.ask([\"sql.execute\", \"DELETE\"]) }\n",
        );
        assert!(project.cli(&["lock", "main.kscript"]).status.success());
        let (addr, server) = redis_until_quiet(|_| {
            std::thread::sleep(std::time::Duration::from_millis(300));
            "$-1\r\n+OK\r\n".into()
        });
        let output = start(&project, "", &["--connect", &addr, "--service", service]);
        assert_eq!(failure(&output), "KS_READ_ONLY");
        server();
        assert!(!project.0.join("provider/pids").exists());
    }
}
