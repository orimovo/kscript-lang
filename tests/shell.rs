//! `kscript shell`. Each test types lines on standard input, as a pipe does.
//! The shell itself is in no built program, so the first test runs the same
//! lines in the shell, on the VM and as a program of its own.
#![cfg(all(feature = "host", feature = "ide"))]
use crate::edit_files::Project;
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
};

struct Typed {
    code: Option<i32>,
    lines: Vec<String>,
    errors: Vec<Value>,
    all: String,
}

impl Typed {
    fn codes(&self) -> Vec<&str> {
        let codes = self.errors.iter().map(|e| e["code"].as_str().unwrap());
        codes.collect()
    }

    /// No line failed. Returns what was printed.
    fn ok(&self) -> Vec<&str> {
        assert_eq!((self.code, self.codes()), (Some(0), vec![]), "{}", self.all);
        self.lines.iter().map(String::as_str).collect()
    }
}

/// A project whose lock has the rights of its package.
fn locked(label: &str) -> Project {
    let project = Project::new(label);
    project.main("echo 1");
    project
}

fn shell(project: &Project, flags: &[&str]) -> Command {
    shell_in(&project.0, flags)
}

fn shell_in(folder: &Path, flags: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
    command
        .current_dir(folder)
        .env_remove("KSCRIPT_ENV")
        .arg("shell")
        .args(flags)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn give(mut command: Command, lines: &str) -> Typed {
    let mut child = command.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let text = lines.to_owned();
    // The shell may end before it has read everything.
    let writer = std::thread::spawn(move || input.write_all(text.as_bytes()));
    let output = child.wait_with_output().unwrap();
    let _ = writer.join().unwrap();
    let out = String::from_utf8(output.stdout).unwrap();
    let err = String::from_utf8(output.stderr).unwrap();
    let errors = err.lines().flat_map(|line| {
        let report: Value = serde_json::from_str(line).unwrap_or_else(|_| panic!("{err}"));
        report["diagnostics"].as_array().unwrap().clone()
    });
    Typed {
        code: output.status.code(),
        errors: errors.collect(),
        lines: out.lines().map(str::to_owned).collect(),
        all: format!("{out}\n{err}"),
    }
}

fn typed(project: &Project, flags: &[&str], lines: &str) -> Typed {
    give(shell(project, flags), lines)
}

/// One result for each way to run the lines. Only the shell has them apart.
const PROGRAM: &str = r#"import "acme/files" as files
const RATE = 0.2
type Count with [int] { min: 1 }
enum Mood { good, bad }
enum Shape { round(size: Count), flat }
struct User { name: string, age: Count, password: hidden string? = null }
struct Page<T> { items: list<T>, total: int }
fn older(u: User): User { return User(name: u.name, age: u.age + 1) }
fn tax(n: float): float => n * RATE
let price = 7.75
var user = User(name: "Ada", age: 36, password: "s3cret")
user = older(user)
let page: Page<User> = Page(items: [user, user], total: 2)
let mood: Mood = "good"
let shape = Shape.round(size: 3)
let both = parallel { a: page.total, b: page.items[0].name }
var words = ["a"]
words->push("b")
let nested = {list: [1, 2], when: 5m, none: null}
echo tax(price)
echo page.items[1].age + both.a
echo both
echo match mood { good => "yes", bad => "no" }
echo match shape { Shape.round(size) => size, Shape.flat => 0 }
echo words
echo nested
echo user
echo files.text("size")
"#;

#[test]
fn the_same_lines_give_the_same_in_the_shell_on_the_vm_and_built() {
    let project = locked("shell-same");
    project.write("data", "");
    fs::remove_file(project.0.join("data")).unwrap();
    let size = |data: &std::path::Path| fs::write(data.join("size"), "40x40").unwrap();
    let main = PROGRAM.split_once('\n').unwrap().1;
    let seen = std::cell::RefCell::new(vec![]);
    project.both(main, &["--read", "data"], size, |result, _| {
        seen.borrow_mut().push(result.unwrap());
    });
    let seen = seen.into_inner();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0], seen[1]);
    let shell = typed(&project, &["--read", "data"], PROGRAM);
    assert_eq!(shell.ok(), seen[0]);
}

#[test]
fn a_line_shows_its_value_and_type_and_a_statement_nothing() {
    let project = Project::new("shell-values");
    let lines = r#"let price = 7.75
price * 2
fn twice(n: int): int {

    return n * 2
}
twice(4)
"a \"quote\"\t{twice(1)}"
{name: "Ada", sizes: [1, 2.0], when: 5m, none: null, "odd key": true}
null
let nothing: int? = null
nothing
var n = 1
n = n + 1
n += 3
n
if n == 5 { echo "five" }
// a comment

struct User { name: string, age: int? }
let users: list<User> = [User(name: "Ada", age: null)]
users
users[0]
let first: int? = 5
first + 1
[]
"#;
    assert_eq!(
        typed(&project, &[], lines).ok(),
        [
            "15.5  float",
            "8  int",
            "\"a \\\"quote\\\"\\t2\"  string",
            "{name: \"Ada\", sizes: [1, 2.0], when: 5m, none: null, odd key: true}  map",
            "5  int",
            "five",
            "[{name: \"Ada\", age: null}]  list<User>",
            "{name: \"Ada\", age: null}  any",
            "6  int",
            "[]  list",
        ]
        .map(|line| line.to_owned()),
    );
}

#[test]
fn a_failed_line_changes_no_variable_and_the_shell_goes_on() {
    let project = locked("shell-failure");
    let run = typed(
        &project,
        &["--read", ".", "--edit", "."],
        r#"import "acme/files" as files
var a = 1
var b: list<int> = [1]
fn half(n: int): int { return 10 - n }
half("x")
if true { a = 2
b->push(2)
let gone = files.create("kept.txt", "x")
throw Broken "no" }
a
b
gone
let c = [1][4]
c
files.text("kept.txt")
let = 3
a = 7
a
"#,
    );
    assert_eq!(run.code, Some(1));
    assert_eq!(
        run.lines,
        ["1  int", "[1]  list<int>", "\"x\"  string", "7  int"]
    );
    let codes = [
        "KS_TYPE",
        "KS_THROW",
        "KS_NAME",
        "KS_INDEX",
        "KS_NAME",
        "KS_SYNTAX",
    ];
    assert_eq!(run.codes(), codes);
    // A place is where it stands in all that was typed.
    assert_eq!(run.errors[0]["span"]["line"], 5);
    assert_eq!(run.errors[0]["file"], "shell");
    assert_eq!(run.errors[1]["span"]["line"], 9);
}

#[test]
fn a_right_is_only_a_flag_of_the_start() {
    let project = locked("shell-rights");
    project.write("a.txt", "hi");
    let lines = "import \"acme/files\" as files\nfiles.text(\"a.txt\")\n";
    let run = typed(&project, &[], lines);
    assert_eq!(run.codes(), ["KS_GRANT"]);
    assert_eq!(run.errors[0]["flag"], "--read");
    assert_eq!(
        typed(&project, &["--read", "."], lines).ok(),
        ["\"hi\"  string"]
    );
    for (call, flag) in [
        ("create(\"b\", \"x\")", "--write"),
        ("append(\"a.txt\", \"x\")", "--edit"),
        ("delete(\"a.txt\", false)", "--edit"),
    ] {
        let lines = format!("import \"acme/files\" as files\nfiles.{call}\n");
        let run = typed(&project, &["--read", "."], &lines);
        assert!(["KS_GRANT", "KS_EDIT"].contains(&run.codes()[0]), "{call}");
        assert_eq!(run.errors[0]["flag"], flag);
    }
    // Neither a package nor the project itself may do more than in a program.
    let raw = typed(&project, &["--read", "."], "hostRead(\"a.txt\")\n");
    assert_eq!(raw.codes().len(), 1);
    project.grant(serde_json::json!(["edit"]));
    let refused = typed(&project, &["--read", "."], lines);
    assert_eq!(refused.codes()[0], "KS_GRANT");
    assert!(refused.lines.is_empty());
    for flags in [
        &["--listen", "127.0.0.1:0"][..],
        &["--serve"],
        &["--env", "missing"],
        &["words"],
        &["--read"],
        &["--read", "missing"],
    ] {
        let run = typed(&project, flags, "echo 1\n");
        assert!([Some(2), Some(3)].contains(&run.code), "{flags:?}");
        assert!(!run.lines.contains(&"1".to_owned()), "{flags:?}");
    }
}

/// A right that the project gives a package has to be in the lock, as for a
/// program.
#[test]
fn a_new_right_of_a_package_needs_the_lock() {
    let project = Project::new("shell-lock");
    let library = "export fn text(name: string): string => hostRead(name)\n";
    project.write("files/index.kscript", library);
    project.grant(serde_json::json!(["read"]));
    project.main("echo 1");
    let lines = "import \"acme/files\" as files\n1\n";
    assert_eq!(typed(&project, &[], lines).ok(), ["1  int"]);
    let lock = fs::read(project.0.join("kscript.lock")).unwrap();
    project.grant(serde_json::json!(["read", "edit"]));
    let run = typed(&project, &[], lines);
    assert_eq!(run.codes(), ["KS_LOCK_DRIFT"]);
    assert_eq!(run.lines, ["1  int"]);
    assert_eq!(fs::read(project.0.join("kscript.lock")).unwrap(), lock);
}

#[test]
fn production_has_no_shell() {
    let project = Project::new("shell-prod");
    let mut command = shell(&project, &[]);
    command.env("KSCRIPT_ENV", "prod");
    let run = give(command, "echo 1\n");
    assert_eq!(run.code, Some(3));
    assert!(run.all.contains("KS_TOOL_ENVIRONMENT") && !run.lines.contains(&"1".to_owned()));
}

#[test]
fn a_hidden_value_is_never_shown() {
    let project = Project::new("shell-hidden");
    let run = typed(
        &project,
        &[],
        r#"let key: hidden string = "s3cret"
key
[key]
{a: {b: [key]}}
type Secret with [string] { hidden: true }
struct User { name: string, password: hidden string?, keys: list<Secret> }
let user = User(name: "Ada", password: "s3cret", keys: ["s3cret"])
user
User(name: "Ada", password: null, keys: [])
let kept = {inner: user}
kept
kept.inner.password
user.password
let one: Secret = "s3cret"
one
[one]
echo user
"{key}"
key + "x"
key == "s3cret"
let shown: string = key
key.length
throw Broken "{user}"
type Pin with [string] { hidden: true, max: 3 }
struct Card { digits: Pin }
let card = Card(digits: "s3cret")
let raw: any = {digits: "s3cret"}
let card: Card = raw
"#,
    );
    assert!(!run.all.contains("s3cret"), "{}", run.all);
    assert_eq!(run.lines[0], "<hidden>  hidden string");
    assert_eq!(
        run.lines[3],
        "{name: \"Ada\", password: <hidden>, keys: [<hidden>]}  User"
    );
    assert!(run.lines[4].contains("password: null"));
    assert!(
        run.lines
            .iter()
            .all(|line| line.contains("<hidden>") || line.contains("null"))
    );
    assert!(run.errors.len() >= 6, "{}", run.all);
}

/// A private field stays with the file that declares the type, also when a
/// later line has other numbers for its types.
#[test]
fn a_struct_keeps_its_proof_and_a_look_alike_gets_none() {
    let project = Project::new("shell-private");
    project.write(
        "account.kscript",
        r#"export struct Account { name: string, pin: private int = 0 }
export fn open(name: string): Account => Account(name: name, pin: 42)
export fn check(a: Account, pin: int): bool => a.pin->reveal() == pin
"#,
    );
    let run = typed(
        &project,
        &[],
        r#"import "./account.kscript" as bank
let mine = bank.open("Ada")
struct First { a: int }
struct Second { b: int }
type Third with [int] { min: 1 }
let box = {inside: mine, more: [mine]}
bank.check(mine, 42)
struct Fourth { c: int }
bank.check(box.more[0], 42)
let fake: any = {name: "Eve", pin: 42}
bank.check(fake, 42)
mine.pin
"#,
    );
    assert_eq!(run.lines[..2], ["true  bool", "true  bool"]);
    assert_eq!(run.codes(), ["KS_PRIVATE", "KS_PRIVATE"]);
    assert!(!run.lines.iter().any(|line| line.contains("42")));
}

#[test]
fn a_name_may_be_given_again_but_no_value_keeps_an_old_type() {
    let project = Project::new("shell-again");
    let run = typed(
        &project,
        &[],
        r#"let x = 1
let x = x + 1
x
let x = "text {x}"
x
fn f(): int => 1
fn g(): int => f() + 1
fn f(): int => 10
g()
let f = 3
f
struct User { name: string }
struct Team { lead: User }
let team = Team(lead: User(name: "Ada"))
struct User { name: string }
struct User { name: string, age: int }
let team = null
struct User { name: string, age: int }
User(name: "Ada", age: 3).age
"#,
    );
    assert_eq!(
        run.lines,
        [
            "2  int",
            "\"text 2\"  string",
            "11  int",
            "<function>  function",
            "3  int"
        ]
    );
    // `g` still needs `f`, then the refusal names the variable in the way.
    let codes = run.codes();
    assert_eq!(codes, ["KS_CALL", "KS_SHELL_TYPE"]);
    assert_eq!(run.errors[1]["variables"], serde_json::json!(["team"]));
}

#[test]
fn a_model_brings_the_type_of_its_rows() {
    let library = crate::model_records::Project::new();
    let model = "orm Note { id: orm.Id, title: string, pin: hidden string }\n";
    let lines = format!(
        "import \"./orm.kscript\" as orm\n{model}\
        let rows: list<Note> = [Note->stored({{id: 1, title: \"Ada\", pin: \"s3cret\"}})]\n\
        rows\n{model}rows[0].title\n\
        orm Note {{ id: orm.Id, title: string }}\n\
        let rows = null\n\
        orm Note {{ id: orm.Id, title: string }}\n\
        Note->stored({{id: 2, title: \"Eve\"}})\n"
    );
    let run = give(shell_in(&library.0, &[]), &lines);
    assert_eq!(run.codes(), ["KS_SHELL_TYPE"], "{}", run.all);
    assert_eq!(run.errors[0]["variables"], serde_json::json!(["rows"]));
    assert_eq!(
        run.lines,
        [
            "[{id: 1, title: \"Ada\", pin: <hidden>}]  list<Note>",
            "\"Ada\"  any",
            "{id: 2, title: \"Eve\"}  Note"
        ]
    );
    assert!(!run.all.contains("s3cret"));
}

#[test]
fn a_function_value_is_not_kept() {
    let project = Project::new("shell-functions");
    let run = typed(
        &project,
        &[],
        r#"var n = 1
let add = fn(a: int): int => a + 1
let all = [fn(a: int): int => a + 1]
let map = {f: fn(a: int): int => a + 1}
if true { n = 2
let inside = fn(a: int): int => a + n
echo inside(1) }
n
add
fn apply(f: fn(int): int): int => f(1)
apply(fn(a) => a + n)
[1, 2]->map(fn(a) => a * n)
let doubled = [1, 2]->map(fn(a) => a * n)
doubled
"#,
    );
    let codes = run.codes();
    assert_eq!(codes[..3], ["KS_SHELL_FUNCTION"; 3]);
    assert_eq!(codes.len(), 4);
    assert_eq!(run.errors[1]["variables"], serde_json::json!(["all"]));
    assert_eq!(run.lines[..3], ["3", "2  int", "3  int"]);
    assert!(run.lines[3].starts_with("[2, 4]") && run.lines[4].starts_with("[2, 4]"));
}

/// A file is read when a line imports it, and earlier lines never run again.
#[test]
fn a_file_is_read_once_and_a_line_runs_once() {
    let project = locked("shell-once");
    project.write("log", "");
    project.write("lib.kscript", "export fn n(): int => 1\n");
    let mut child = shell(&project, &["--read", ".", "--edit", "."])
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |line: &str| {
        writeln!(input, "{line}").unwrap();
        let mut answer = String::new();
        output.read_line(&mut answer).unwrap();
        answer.trim().to_owned()
    };
    ask(
        "import \"acme/files\" as files\nimport \"./lib.kscript\" as lib\nfiles.append(\"log\", \"x\")",
    );
    assert_eq!(ask("lib.n()"), "1  int");
    project.write("lib.kscript", "export fn n(): string => \"new\"\n");
    assert_eq!(ask("lib.n()"), "1  int");
    fs::remove_file(project.0.join("lib.kscript")).unwrap();
    project.write("lib.kscript", "broken");
    assert_eq!(ask("fn again(): int => lib.n()\nagain()"), "1  int");
    assert_eq!(ask("files.text(\"log\")"), "\"x\"  string");
    drop(input);
    assert_eq!(child.wait().unwrap().code(), Some(0));
    let new = typed(&project, &[], "import \"./lib.kscript\" as lib\n");
    assert_eq!(new.code, Some(1));
}

/// A file that did not load is read again by the line that tries again.
#[test]
fn a_file_can_be_repaired() {
    let project = Project::new("shell-repair");
    project.write("lib.kscript", "export fn n(): int => \"x\"\n");
    let mut child = shell(&project, &[]).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut errors = BufReader::new(child.stderr.take().unwrap());
    writeln!(input, "import \"./lib.kscript\" as lib").unwrap();
    errors.read_line(&mut String::new()).unwrap();
    project.write("lib.kscript", "export fn n(): int => 5\n");
    writeln!(input, "import \"./lib.kscript\" as lib\nlib.n()").unwrap();
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.stdout, b"5  int\n");
}

#[test]
fn a_block_waits_for_its_end() {
    let project = Project::new("shell-blocks");
    let run = typed(
        &project,
        &[],
        "let text = \"a } b\"\nlet long = ```\none {\ntwo\n```\nlong\n[\n1, // ]\n2\n]\n/* a\nb */ 3\nlet sum = 1 +\n2\nsum\n)\n4\nlet left = \"open\n5\n{\n",
    );
    assert_eq!(
        run.lines,
        [
            "\"one {\\ntwo\"  string",
            "[1, 2]  list",
            "3  int",
            "3  int",
            "4  int",
            "5  int"
        ]
    );
    assert_eq!(run.codes(), ["KS_SYNTAX"; 3]);
    assert_eq!(run.code, Some(1));
}

#[test]
fn exit_ends_the_shell() {
    let project = Project::new("shell-exit");
    assert_eq!(typed(&project, &[], "1\nexit\n2\n").ok(), ["1  int"]);
    let run = typed(&project, &[], "nope\nexit\n2\n");
    assert_eq!((run.code, run.lines.len()), (Some(1), 0));
    assert!(typed(&project, &[], "").ok().is_empty());
    assert!(typed(&project, &[], "\n\n").ok().is_empty());
    assert_eq!(typed(&project, &[], "1 + 1").ok(), ["2  int"]);
    // Nothing that was typed is written down.
    let left: Vec<_> = fs::read_dir(&project.0).unwrap().collect();
    assert_eq!(left.len(), 2, "{left:?}");
}

#[test]
fn each_line_has_its_own_steps_and_all_share_the_memory() {
    let project = Project::new("shell-budget");
    let run = typed(
        &project,
        &[],
        "var i = 0\nwhile true { i = (i + 1) % 9 }\ni\n1\n",
    );
    assert_eq!(run.codes(), ["KS_STEP_LIMIT"]);
    assert_eq!(run.lines, ["0  int", "1  int"]);
    let mut lines = String::new();
    for n in 0..40 {
        lines += &format!("let v{n} = \"{n}x\"->repeat(300000)\n");
    }
    lines += "v0.length\n1 + 1\n";
    let run = typed(&project, &["--memory", "16MB"], &lines);
    let codes = run.codes();
    assert!(!codes.is_empty() && codes.iter().all(|c| *c == "KS_MEMORY"));
    assert_eq!(run.lines, ["600000  int", "2  int"]);
}

/// Text that no line should have to survive, and does.
#[test]
fn odd_input_is_an_error_and_no_end() {
    let project = Project::new("shell-odd");
    let deep = format!("{}1{}", "[".repeat(5000), "]".repeat(5000));
    let long = format!("\"{}\"", "a".repeat(200_000));
    let run = typed(
        &project,
        &[],
        &format!("{deep}\n{long}.length\n\u{1b}[2J\n\"\\u{{1b}}[2J\"\n\u{202e}\n2\n"),
    );
    assert_eq!(run.lines.last().unwrap(), "2  int");
    assert!(run.lines.contains(&"200000  int".to_owned()));
    assert!(!run.all.contains('\u{1b}'));
    let mut command = shell(&project, &[]);
    let mut child = command.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"1\n\xff\xfe\n2\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"1  int\n2  int\n");
    // A value of 4096 variables is as far as a script goes, too.
    let lines: String = (0..4100).map(|n| format!("let a{n} = {n}; ")).collect();
    let run = typed(&project, &[], &format!("{lines}\n7\n"));
    assert_eq!(run.codes(), ["KS_LIMIT"]);
    assert_eq!(run.lines, ["7  int"]);
}

/// The example of the chapter, with a small package in the place of the real
/// `kscript/io`.
#[test]
fn the_example_of_the_chapter_is_true() {
    let project = Project::new("shell-chapter");
    project.write("a.txt", "hi");
    let library = "export fn readText(name: string): string => hostRead(name)\n";
    project.write("files/index.kscript", library);
    project.main("echo 1");

    let chapter = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/shell.md");
    // Git on Windows may write the file with other line ends.
    let chapter = fs::read_to_string(chapter).unwrap().replace('\r', "");
    let example = chapter.split("```text\n").nth(1).unwrap();
    let mut example = example.split("```").next().unwrap().lines();
    let start = example.next().unwrap().strip_prefix("$ kscript shell ");
    let flags: Vec<&str> = start.unwrap().split(' ').collect();
    let (mut lines, mut shown, mut codes) = (String::new(), vec![], vec![]);
    for line in example {
        let typed = ["ks> ", "... "].iter().find_map(|p| line.strip_prefix(p));
        if let Some(typed) = typed {
            lines += &format!("{typed}\n").replace("kscript/io", "acme/files");
        } else if let Some(error) = line.strip_prefix("error[") {
            codes.push(error.split(']').next().unwrap());
        } else {
            shown.push(line.to_owned());
        }
    }
    let run = typed(&project, &flags, &lines);
    assert!(shown.len() > 4 && !codes.is_empty());
    assert_eq!((run.codes(), &run.lines[..]), (codes, &shown[..]));
}

/// A pipe may never end its line, and what it sends is not kept without end.
#[test]
fn a_line_that_never_ends_ends_the_shell() {
    let project = Project::new("shell-endless");
    for piece in ["a", "\u{20ac}", "[\n"] {
        let mut child = shell(&project, &[]).spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        let chunk = piece.repeat(1 << 16);
        let mut sent = 0;
        // Far more than any file may have, unless the shell stops reading.
        while sent < 64 << 20 && input.write_all(chunk.as_bytes()).is_ok() {
            sent += chunk.len();
        }
        assert!(sent < 64 << 20, "{piece:?}");
        drop(input);
        let done = child.wait_with_output().unwrap();
        assert!(!done.status.success());
        // As the last word of any command.
        let error: Value = serde_json::from_slice(&done.stdout).unwrap();
        assert_eq!(error["diagnostics"][0]["code"], "KS_MODULE_LIMIT");
    }
}

/// Each token of a block is read once, however many lines it has.
#[test]
fn a_long_block_is_read_in_one_go() {
    let project = Project::new("shell-block");
    let block = |lines: usize| format!("let xs = [\n{}1]\nxs->last()\n", "1,\n".repeat(lines));
    let time = |lines: usize| {
        let from = std::time::Instant::now();
        assert_eq!(give(shell(&project, &[]), &block(lines)).ok().len(), 1);
        from.elapsed()
    };
    let (short, long) = (time(500), time(8_000));
    // Read again for each line it would take 256 times as long.
    assert!(long < short * 100, "{short:?} {long:?}");
}

/// The environment of the project gives a line its settings. Production is
/// refused, also when only a `.env` file names it.
#[test]
fn the_shell_has_the_environment_of_the_project_and_never_production() {
    let project = Project::new("shell-environment");
    let library = include_str!("support/stand_ins/settings.kscript");
    project.write("files/index.kscript", library);
    let manifest = project.0.join("kscript.json");
    let grant = |more: Value| {
        project.grant(serde_json::json!(["settings"]));
        let mut all: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
        for (key, value) in more.as_object().unwrap() {
            all[key] = value.clone();
        }
        fs::write(&manifest, all.to_string()).unwrap();
    };
    let staged = |name: &str| serde_json::json!({"environments":{name:{"settings":{"name":"from kscript.json"}},"other":{}}});
    grant(staged("staging"));
    project.main("echo 1");
    let lines = "import \"acme/files\" as files\nfiles App { name: string }\necho App.name\n";
    let run = typed(&project, &["--env", "staging"], lines);
    assert_eq!(run.ok(), ["from kscript.json"]);
    grant(staged("production"));
    project.write(".env", "KSCRIPT_ENV=production\n");
    // It does not start, and then no line runs.
    for flags in [&["--env", "production"][..], &[]] {
        let run = typed(&project, flags, lines);
        assert_ne!(run.code, Some(0), "{flags:?}");
        assert!(run.all.contains("KS_TOOL_ENVIRONMENT"), "{flags:?}");
        let ran = |line: &String| line == "from kscript.json";
        assert!(!run.lines.iter().any(ran), "{flags:?}");
    }
}

#[test]
fn a_line_runs_the_functions_of_a_type() {
    let project = locked("shell-vets");
    let run = typed(
        &project,
        &[],
        r#"fn free(value: string): bool => value != "admin"
type Name with [string] { check: free }
let name: Name = "ada"
name
"#,
    );
    assert_eq!(run.ok().len(), 1);
}

#[test]
fn code_from_the_command_line_runs_like_a_file_with_its_words() {
    let project = locked("command-line");
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&project.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .arg("--json")
            .output()
            .unwrap();
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let greets = "fn main(name: string) { echo \"Hi {name}\" }";
    assert_eq!(run(&["-r", greets, "Joan"])["result"]["output"], "Hi Joan");
    assert_eq!(run(&["run", "-r", "echo 1 + 2"])["result"]["output"], "3");
    // A mistake in the code has its code, as in a file.
    assert_eq!(run(&["-r", "echo x"])["diagnostics"][0]["code"], "KS_NAME");
    // Without code there is nothing to run.
    assert_eq!(run(&["-r"])["diagnostics"][0]["code"], "KS_USAGE");
    assert!(!project.0.join(".shell.kscript").exists());
}

/// `script` of util-linux gives the shell a terminal. Each key is sent once
/// the prompt is there, as typing is.
#[cfg(target_os = "linux")]
#[test]
fn a_terminal_completes_a_name_and_recalls_the_lines_of_an_earlier_shell() {
    use std::io::Read;
    let project = locked("keys");
    let home = project.0.join("kept");
    let at_terminal = |keys: &[&str]| {
        let run = format!("{} shell", env!("CARGO_BIN_EXE_kscript"));
        let mut child = Command::new("script")
            .args(["-qec", &run, "/dev/null"])
            .current_dir(&project.0)
            .env_remove("KSCRIPT_ENV")
            .env("KSCRIPT_HOME", &home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut out = child.stdout.take().unwrap();
        let mut seen = Vec::new();
        let mut byte = [0];
        // An empty prompt: one that is drawn again holds what was typed.
        let empty = b"\rks> \x1b[K";
        for line in keys {
            let before = seen.len();
            while !seen[before..].windows(empty.len()).any(|at| at == empty) {
                assert_eq!(out.read(&mut byte).unwrap(), 1);
                seen.push(byte[0]);
            }
            input.write_all(line.as_bytes()).unwrap();
        }
        out.read_to_end(&mut seen).unwrap();
        child.wait().unwrap();
        String::from_utf8_lossy(&seen).into_owned()
    };
    let first = at_terminal(&[
        "let total = 40\r",
        // Tab finishes the name, and Left puts the cursor before the last digit.
        "tot\t + 13\x1b[D\x7f\r",
        " let kept = 9\r",
        "exit\r",
    ]);
    assert!(first.contains("43  int"), "{first:?}");
    let history = fs::read_to_string(home.join("shell_history")).unwrap();
    assert_eq!(history, "let total = 40\ntotal + 3\nexit\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(home.join("shell_history")).unwrap();
        assert_eq!(mode.permissions().mode() & 0o777, 0o600);
    }
    // Up past `exit` and the sum to the first line, in a new shell.
    let second = at_terminal(&["\x1b[A\x1b[A\x1b[A\r", "total\r", "\x04"]);
    assert!(second.contains("40  int"), "{second:?}");
}
