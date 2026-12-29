//! `--native` leaves out functions nothing can call. What a program prints,
//! where it stops and which flags it takes must not show it.
use serde_json::Value;
use std::{
    env::consts::EXE_SUFFIX,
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
    fn new(label: &str, files: &[(&str, &str)]) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-unreachable-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        for (name, source) in files {
            project.write(name, source);
        }
        project
    }

    fn write(&self, name: &str, source: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap()
    }

    fn result(&self, args: &[&str]) -> Value {
        let output = self.cli(args);
        assert!(output.status.success(), "{output:?}");
        let mut reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        reply["result"].take()
    }

    fn rust(&self) -> String {
        self.result(&["emit-rust", "main.kscript"])["source"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// The number a failure in this function prints.
    fn number(&self, name: &str) -> u64 {
        let known = self.result(&["explain", "main.kscript"]);
        let all = known["functions"].as_array().unwrap();
        all.iter().find(|f| f["name"] == name).unwrap()["id"]
            .as_u64()
            .unwrap()
    }

    fn build(&self) -> PathBuf {
        let app = self.0.join(format!("app{EXE_SUFFIX}"));
        let _ = fs::remove_file(&app);
        self.result(&[
            "build",
            "main.kscript",
            "--out",
            app.to_str().unwrap(),
            "--native",
            // Then a failure names the number of its function.
            "--no-places",
        ]);
        app
    }

    fn start(&self, args: &[&str]) -> Output {
        Command::new(self.0.join(format!("app{EXE_SUFFIX}")))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }
}

fn stopped(output: &Output) -> String {
    let text = String::from_utf8(output.stderr.clone()).unwrap();
    let code = if text.starts_with("KS_USAGE") { 2 } else { 3 };
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    text
}

fn printed(output: &Output) -> &str {
    assert!(output.status.success(), "{output:?}");
    std::str::from_utf8(&output.stdout).unwrap()
}

#[test]
fn a_failure_names_the_function_it_would_with_every_function_present() {
    let library = "export fn first(n: int): int => n + 1
export fn second(n: int): int => first(n) * 2
export fn fails(n: int): int {
    let m = n * 2
    return m * 9223372036854775807
}
export fn last(n: int): int => n\n";
    let main = |calls: &str| {
        format!(
            "import './lib.kscript' as lib\nfn run(n: int): int => {calls}lib.fails(n)\necho run(4)\n"
        )
    };
    // The second program calls everything, so nothing is left out of it.
    let mut stops = Vec::new();
    for (calls, kept) in [("", false), ("lib.second(n) * 0 + lib.last(0) + ", true)] {
        let project = Project::new(
            if kept { "all" } else { "some" },
            &[("lib.kscript", library), ("main.kscript", &main(calls))],
        );
        let source = project.rust();
        for name in ["first", "second", "last"] {
            let body = format!("fn f{}(", project.number(name));
            assert_eq!(source.contains(&body), kept, "{name}");
        }
        let number = project.number("fails");
        assert!(source.contains(&format!("fn f{number}(")));
        project.build();
        let stop = stopped(&project.start(&[]));
        assert!(stop.starts_with("KS_OVERFLOW "), "{stop}");
        assert!(stop.contains(&format!("function {number},")), "{stop}");
        stops.push((number, stop));
    }
    // The same number, and the same instruction in it.
    assert_eq!(stops[0], stops[1]);
}

#[test]
fn a_program_has_only_the_code_for_what_it_uses() {
    // The value of `WANTS` is one of the constants in src/words.rs.
    for (label, main, wants, throws) in [
        ("none", "echo 1 < 2", 0, false),
        ("no-words", "fn main() { throw 'x' }", 0, true),
        // Nothing reaches the only `throw`.
        ("unused", "fn f() { throw 'x' }\necho [1] == [2]", 0, false),
        (
            "simple",
            "fn main(a: string, b?: hidden int, c: list<float>, d: bool = true) { echo a }",
            1,
            false,
        ),
        (
            "native-type",
            "fn main(a: list<duration>) { echo a }",
            2,
            false,
        ),
        (
            "rule",
            "type Seat with [int] { min: 1 }\nfn main(a: string, b: Seat) { echo 'a' in [a] }",
            2,
            false,
        ),
    ] {
        let source = Project::new(label, &[("main.kscript", main)]).rust();
        for constant in [
            format!("const WANTS: u8 = {wants};"),
            format!("const LISTS: bool = {throws};"),
        ] {
            assert!(source.contains(&constant), "{label} {constant}");
        }
        // It names the part of an operator that it needs. All of them together
        // bring every method of every type.
        assert!(!source.contains(".binary("), "{label}");
    }
}

/// `**` is the one thing that needs the system's maths library, and loading that
/// costs a tenth of a program's start.
#[test]
fn only_a_program_with_a_power_carries_it() {
    let plain = "fn main(n: int = 3) { echo n * n\necho 2.5 * 2.0 }\n";
    let powers = "fn grow(a: int, b: float) => a ** b
fn main(n: int = 2) {
    echo 2 ** n
    echo 2 ** -1
    echo 2.0 ** 0.5
    echo grow(n, 2.0)
    var total = n
    total = total ** 2
    echo total
    echo 2 ** (n * 21)
}\n";
    for (label, main, wants) in [("no-power", plain, false), ("power", powers, true)] {
        let project = Project::new(label, &[("main.kscript", main)]);
        assert_eq!(project.rust().contains("?.power("), wants, "{label}");
        let app = project.build();
        // The system's maths library is a file of its own only on Linux.
        if cfg!(target_os = "linux") {
            let loads = fs::read(&app)
                .unwrap()
                .windows(7)
                .any(|bytes| bytes == b"libm.so");
            assert_eq!(loads, wants, "{label}");
        }
        if wants {
            // A built program and `run` give the same powers.
            let built = project.start(&[]);
            let run = project.result(&["run", "main.kscript"]);
            for lines in [printed(&built), run["output"].as_str().unwrap()] {
                assert_eq!(
                    lines.lines().collect::<Vec<_>>(),
                    ["4", "0.5", "1.4142135623731", "4.0", "4", "4398046511104"],
                );
            }
            // 2 to the power of 63 does not fit a whole number.
            let stop = stopped(&project.start(&["--n", "3"]));
            assert!(stop.starts_with("KS_OVERFLOW "), "{stop}");
        }
    }
}

#[test]
fn functions_reached_without_a_direct_call_stay() {
    let project = Project::new(
        "indirect",
        &[
            (
                "main.kscript",
                "import './lib.kscript' as lib
import './schema.kscript' as schema
fn unused(n: int): int => n
fn apply(f: function, n: int) => f(n)
let f = lib.twice
echo apply(f, 2)
echo apply(fn(n: int) => lib.thrice(n), 2)
let box = lib.Box(size: 5)
echo box->grown()
echo lib.run(3)
schema User {
    label: name,
    fn key() => lib.word()
}
echo User->shown()
schema Plain { label: name }
echo Plain->shown()
",
            ),
            (
                "lib.kscript",
                "export fn unused(): int => 0
export fn twice(n: int): int => n * 2
export fn thrice(n: int): int => n * 3
export fn word(): string => \"key\"
export fn run(n: int): int {
    let add = fn(m: int) => twice(m) + 1
    return add(n)
}
export interface Box {
    size: int
    fn grown(): int => twice(this.size)
    fn never(): int => this.size
}
",
            ),
            (
                "schema.kscript",
                "export enum Kind { name }
export interface Schema { name: string }
export fn unused(): int => 0
export fn block(name: string): Schema => { name: name }
export fn field(self: Schema, name: string, kind: Kind): Schema => self
export fn optionalKey(self: Schema): string => fallback()
export fn shown(self: Schema): string => \"{self.name} {self->key()}\"
fn fallback(): string => \"none\"
",
            ),
        ],
    );
    let source = project.rust();
    for part in [
        "fn invoke(",
        "fn apply(",
        "methods.attach(",
        "methods.closure(",
    ] {
        assert!(source.contains(part), "{part}");
    }
    let bodies = source.matches("(s:&mut State,base:usize)").count();
    let known = project.result(&["bytecode", "main.kscript"]);
    let all = known["bodies"].as_array().unwrap().len();
    assert!(bodies < all, "{bodies} of {all}");
    let expected = project.result(&["run", "main.kscript"])["output"].clone();
    assert_eq!(expected, "4\n6\n10\n7\nUser key\nPlain none");
    project.build();
    let output = project.start(&[]);
    assert_eq!(printed(&output).trim_end(), expected);
}

/// A program without host calls takes `--memory` and ignores the other
/// options of KScript. A word the script does not take is refused.
#[test]
fn a_program_without_host_calls_reads_the_same_flags() {
    let project = Project::new(
        "plain",
        &[("main.kscript", "fn unused(): int => 1\necho 'on'\n")],
    );
    project.build();
    for args in [&[][..], &["--read", "data"], &["--memory", "64MB"]] {
        assert_eq!(printed(&project.start(args)).trim_end(), "on", "{args:?}");
    }
    for (args, code) in [
        (&["--memory", "1KB"][..], "KS_"),
        (&["--unknown"], "KS_USAGE"),
        (&["word"], "KS_USAGE"),
    ] {
        let refused = stopped(&project.start(args));
        assert!(refused.starts_with(code), "{refused}");
    }
}

#[cfg(feature = "host")]
mod host {
    use super::*;

    const LIBRARY: &str = "export fn unused(): int => 1
export fn text(name: string): string => hostRead(name)
export fn send(data: string): string => hostExchange(data, \"\")
export fn start(args: list<string>): any => hostProcess(args)
export fn ask(fields: list<string>): any => hostService(fields)
export fn next(): any => hostSocket({ op: \"next\" })
export fn work(n: int): int {
    var total = 0
    for i in 0..n { total += [i].length }
    return total
}
export fn both(): string {
    let r = parallel { a: text(\"a.txt\"), b: text(\"b.txt\") }
    return \"{r.a}{r.b}\"
}
";

    fn project(label: &str, main: &str) -> Project {
        let project = Project::new(
            label,
            &[
                (
                    "main.kscript",
                    &format!("import \"acme/lib\" as lib\n{main}"),
                ),
                (
                    "kscript.json",
                    r#"{"schemaVersion":1,"dependencies":{"acme/lib":{"path":"lib","host":["read","connect","exec","service","listen"]}}}"#,
                ),
                (
                    "lib/kscript.json",
                    r#"{"schemaVersion":1,"name":"acme/lib","kind":"library","version":"1.0.0",
                    "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
                ),
                ("lib/index.kscript", LIBRARY),
                ("data/a.txt", "one"),
                ("data/b.txt", "two"),
            ],
        );
        project.result(&["lock", "main.kscript"]);
        project.build();
        project
    }

    #[test]
    fn parallel_reads_run_and_still_need_their_grant() {
        let project = project("reads", "echo lib.both()\n");
        let source = project.rust();
        let both = project.number("both");
        assert!(source.contains(&format!("fn e{both}(")));
        assert!(source.contains(&format!("{both}=>e{both}(s,0,pc)")));
        assert!(!source.contains(&format!("fn f{}(", project.number("send"))));
        assert_eq!(
            printed(&project.start(&["--read", "data"])).trim_end(),
            "onetwo"
        );
        for args in [&[][..], &["--connect", "127.0.0.1:1"]] {
            let stop = stopped(&project.start(args));
            assert!(stop.starts_with("KS_GRANT "), "{args:?} {stop}");
            // The read itself is refused, not the flags.
            let text = format!("function {},", project.number("text"));
            assert!(stop.contains(&text), "{args:?} {stop}");
        }
    }

    /// Nothing here can reach a host call. The program still takes, and still
    /// refuses, what it did when the unused calls were in it.
    #[test]
    fn unused_host_calls_leave_flags_and_budgets_as_they_were() {
        let project = project("budgets", "echo lib.work(2000)\n");
        let source = project.rust();
        for name in ["text", "send", "start", "ask", "next", "both", "unused"] {
            let body = format!("fn f{}(", project.number(name));
            assert!(!source.contains(&body), "{name}");
        }
        let program = project.0.join(format!("app{EXE_SUFFIX}"));
        let program = program.to_str().unwrap();
        for args in [
            &[][..],
            &["--read", "data"],
            &["--connect", "127.0.0.1:1"],
            &["--exec", program],
            &["--service", program],
            &["--public", "data"],
            &["--deadline", "60", "--steps", "1000000"],
            &["--memory", "64MB"],
        ] {
            let output = project.start(args);
            assert_eq!(printed(&output).trim_end(), "2000", "{args:?}");
        }
        for (args, code) in [
            (&["--deadline", "60", "--steps", "100"][..], "KS_STEP_LIMIT"),
            (&["--steps", "100"], "KS_STEP_LIMIT"),
            (&["--unknown", "1"], "KS_USAGE"),
            (&["--exec", "missing"], "KS_"),
            (&["--service", "missing"], "KS_"),
            (&["--connect", "nowhere"], "KS_"),
            (&["--public", "missing"], "KS_"),
            (&["--read", "missing"], "KS_"),
            (&["--memory", "1KB"], "KS_"),
        ] {
            // Why a program of `--exec` is refused comes before the code.
            let stop = stopped(&project.start(args));
            assert!(
                stop.lines().any(|line| line.starts_with(code)),
                "{args:?} {stop}"
            );
        }
    }
}

/// kscript/http keeps the cookies of a site on http://localhost under names of
/// their own. Nobody develops a built program, so it must not carry that code.
/// With an address in kscript.json the program reads them, so there it stays.
#[cfg(feature = "host")]
#[test]
fn a_program_without_an_address_carries_no_code_for_localhost() {
    let Some((_, catalogue)) = crate::support::catalogue().filter(|_| crate::support::released())
    else {
        eprintln!("skipped: needs the released library catalogue");
        return;
    };
    let p = Project::new(
        "localhost",
        &[(
            "main.kscript",
            "import \"kscript/http\" as http\nif not http.respond(http.receive(), http.ok, \"ok\") => throw HttpWrite \"unsent\"\n",
        )],
    );
    for (path, text) in catalogue["files"].as_object().unwrap() {
        if let Some(file) = path.strip_prefix("kscript-http/")
            && (file == "kscript.json" || file.starts_with("src/"))
        {
            p.write(&format!("http/{file}"), text.as_str().unwrap());
        }
    }
    // The start of the name under which `localName` keeps such a cookie.
    let marker = r#"literal("local-")"#;
    let built = |settings: &str| {
        p.write(
            "kscript.json",
            &format!(
                r#"{{"schemaVersion":1,{settings}"dependencies":{{"kscript/http":{{"path":"http","listen":true}}}}}}"#
            ),
        );
        p.result(&["lock", "main.kscript"]);
        p.rust()
    };
    let no_policy = built("");
    assert!(!no_policy.contains(marker));
    // A literal policy lookup is gone only when there is no policy.
    // Even an environment-specific header keeps these lookups.
    let key = r#"literal("corsOrigins")"#;
    assert!(!no_policy.contains(key));
    assert!(built(r#""environments":{"dev":{"headers":{"X-App":"test"}}},"#).contains(key));
    assert!(built(r#""http":{"origin":"https://shop.example"},"#).contains(marker));
    if catalogue["files"]["kscript-http/src/index.kscript"]
        .as_str()
        .is_some_and(|source| source.contains("fn errorPage()"))
    {
        let error = r#"literal("errorPage")"#;
        p.write("errors/500.html", "Our error page");
        assert!(!no_policy.contains(error));
        assert!(built(r#""http":{"errorPage":"errors/500.html"},"#).contains(error));
    }
}

#[cfg(feature = "host")]
#[test]
fn other_libraries_keep_their_own_policy_functions() {
    let p = Project::new(
        "listed",
        &[
            (
                "main.kscript",
                "import \"acme/lib\" as lib\necho lib.answer()\n",
            ),
            (
                "kscript.json",
                r#"{"schemaVersion":1,"dependencies":{"acme/lib":{"path":"lib"}}}"#,
            ),
            (
                "lib/kscript.json",
                r#"{"schemaVersion":1,"name":"acme/lib","kind":"library","version":"1.0.0","exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
            ),
            (
                "lib/index.kscript",
                r#"
fn listed(key: string): list<string> => [key]
fn errorPage(): string => "page"
export fn answer(): string => listed("own")[0] + errorPage()
"#,
            ),
        ],
    );
    p.result(&["lock", "main.kscript"]);
    assert_eq!(
        p.result(&["run", "main.kscript"])["output"]
            .as_str()
            .unwrap()
            .trim(),
        "ownpage"
    );
}
