// What a script takes from the command line, the exit code its `main`
// chooses, and what the person who runs it is told when it throws. Each case
// runs as `kscript FILE`, as `kscript run FILE` and in a standalone program.
use serde_json::Value;
use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// How one run ended: its exit code, what it printed, and its first diagnostic.
struct Ran {
    status: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Ran {
    fn new(output: Output) -> Self {
        Self {
            status: output.status.code(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }

    /// The diagnostic of a `kscript` run whose output is JSON.
    fn diagnostic(&self) -> Value {
        let text = if self.stderr.is_empty() {
            &self.stdout
        } else {
            &self.stderr
        };
        let line = text.lines().last().unwrap_or_default();
        let mut reply: Value = serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {text}"));
        reply["diagnostics"].take()[0].take()
    }
}

impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = env::temp_dir().canonicalize().unwrap().join(format!(
            "ks-arguments-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let script = Self(root);
        script.write("tool.kscript", source);
        script
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn cli(&self, args: &[&str]) -> Ran {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        Ran::new(output)
    }

    /// The error that stops it from compiling, or null.
    fn check(&self) -> Value {
        let ran = self.cli(&["check", "tool.kscript"]);
        match ran.status {
            Some(0) => Value::Null,
            _ => ran.diagnostic(),
        }
    }

    fn build(&self, flags: &[&str]) -> PathBuf {
        let binary = self.0.join(format!("tool{}", env::consts::EXE_SUFFIX));
        let _ = fs::remove_file(&binary);
        let out = binary.to_str().unwrap();
        let built = self.cli(&[&["build", "tool.kscript", "--out", out], flags].concat());
        assert_eq!(built.status, Some(0), "{}", built.stdout);
        binary
    }

    /// The same words in a standalone program and both ways to run a file.
    fn everywhere(&self, binary: &PathBuf, words: &[&str]) -> [Ran; 3] {
        let standalone = Command::new(binary)
            .current_dir(&self.0)
            .args(words)
            .output()
            .unwrap();
        [
            self.cli(&[&["tool.kscript"], words].concat()),
            self.cli(&[&["run", "tool.kscript"], words].concat()),
            Ran::new(standalone),
        ]
    }

    /// Every run prints this and succeeds.
    fn prints(&self, binary: &PathBuf, words: &[&str], expected: &str) {
        let [short, run, standalone] = self.everywhere(binary, words);
        for (ran, how) in [(&short, "FILE"), (&run, "run"), (&standalone, "built")] {
            assert_eq!(ran.status, Some(0), "{how} {words:?} {}", ran.stderr);
        }
        assert_eq!(short.stdout, format!("{expected}\n"), "{words:?}");
        assert_eq!(standalone.stdout, format!("{expected}\n"), "{words:?}");
        let reply: Value = serde_json::from_str(&run.stdout).unwrap();
        assert_eq!(reply["result"]["output"], expected, "{words:?}");
    }

    /// Every run refuses the words before the program prints anything, and
    /// the diagnostic names the argument and why.
    fn refuses(&self, binary: &PathBuf, words: &[&str], argument: Option<&str>, reason: &str) {
        let [short, run, standalone] = self.everywhere(binary, words);
        for ran in [&short, &run] {
            assert_eq!(
                ran.status,
                Some(2),
                "{words:?} {} {}",
                ran.stdout,
                ran.stderr
            );
            let error = ran.diagnostic();
            assert_eq!(error["code"], "KS_USAGE", "{words:?} {error}");
            assert_eq!(error["reason"], reason, "{words:?} {error}");
            assert_eq!(error["argument"].as_str(), argument, "{words:?} {error}");
            assert!(!ran.stdout.contains("began"), "{words:?}");
        }
        assert_eq!(
            standalone.status,
            Some(2),
            "{words:?} {}",
            standalone.stderr
        );
        assert!(standalone.stderr.starts_with("KS_USAGE "), "{words:?}");
        assert_eq!(standalone.stdout, "", "{words:?}");
        if let Some(argument) = argument {
            assert!(
                standalone.stderr.contains(argument),
                "{}",
                standalone.stderr
            );
        }
    }
}

const GREET: &str = "echo 'began'
fn main(name: string, times: int = 1, loud: bool = false) {
    echo \"{name} {times} {loud}\"
}
";

#[test]
fn words_reach_main_in_order_and_by_name() {
    let script = Script::new(GREET);
    let binary = script.build(&[]);
    for (words, expected) in [
        (&["Joan"][..], "Joan 1 false"),
        (&["Joan", "--times", "2", "--loud"], "Joan 2 true"),
        (&["--loud", "--times=2", "Joan"], "Joan 2 true"),
        (&["--times", "-3", "--name", "Joan"], "Joan -3 false"),
        (&["--loud=false", "Joan"], "Joan 1 false"),
        (&["--loud=true", "--name=--loud"], "--loud 1 true"),
        (&["--loud", "--", "--times"], "--times 1 true"),
        (&["--", "--"], "-- 1 false"),
        (&[""], " 1 false"),
        (&["-"], "- 1 false"),
        (&["a b; $(x) *"], "a b; $(x) * 1 false"),
    ] {
        script.prints(&binary, words, &format!("began\n{expected}"));
    }
}

#[test]
fn a_wrong_word_is_refused_before_any_code_runs() {
    let script = Script::new(GREET);
    let binary = script.build(&[]);
    for (words, argument, reason) in [
        (&[][..], Some("name"), "missing"),
        (&["Joan", "--times", "many"], Some("times"), "value"),
        (&["Joan", "--times", "007"], Some("times"), "value"),
        (&["Joan", "--times", "1.5"], Some("times"), "value"),
        (&["Joan", "--times="], Some("times"), "value"),
        (&["Joan", "--times"], Some("times"), "missing"),
        (&["--name", "--loud"], Some("name"), "dash"),
        (&["Joan", "--loud=yes"], Some("loud"), "value"),
        (&["Joan", "--loud", "false"], None, "extra"),
        (&["Joan", "2"], None, "extra"),
        (
            &["Joan", "--times", "1", "--times", "2"],
            Some("times"),
            "repeated",
        ),
        (&["Joan", "--tims", "2"], Some("tims"), "unknown"),
        (&["Joan", "-t", "2"], Some("t"), "unknown"),
        (&["Joan", "--Times", "2"], Some("Times"), "unknown"),
    ] {
        script.refuses(&binary, words, argument, reason);
    }
}

#[test]
fn one_language_for_generated_rust_too() {
    let script = Script::new(
        "echo 'began'
fn main(name: string, wait: duration = 90s, files?: list<string>): int {
    if name == 'x' { stop() }
    echo \"{name} {wait} {files}\"
    return 4
}
fn stop() { throw \"No scores yet\" }
",
    );
    let binary = script.build(&["--native"]);
    let run = |words: &[&str]| {
        let output = Command::new(&binary).args(words).output().unwrap();
        Ran::new(output)
    };
    let ran = run(&["Joan", "--wait", "2m", "a", "b"]);
    assert_eq!(ran.status, Some(4), "{}", ran.stderr);
    assert_eq!(ran.stdout, "began\nJoan 2m [a, b]\n");
    let ran = run(&["Joan"]);
    assert_eq!(ran.stdout, "began\nJoan 1m30s null\n");
    let ran = run(&["Joan", "--wait", "soon"]);
    assert_eq!((ran.status, ran.stdout.as_str()), (Some(2), ""));
    assert!(ran.stderr.starts_with("KS_USAGE "), "{}", ran.stderr);
    let ran = run(&["--help"]);
    assert_eq!(ran.status, Some(0));
    assert!(ran.stdout.contains("--wait") && !ran.stdout.contains("began"));
    let ran = run(&["x"]);
    assert_eq!(ran.status, Some(3));
    assert!(ran.stderr.starts_with("KS_THROW "), "{}", ran.stderr);
    for place in ["tool.kscript:7", "tool.kscript:3"] {
        assert!(ran.stderr.contains(place), "{}", ran.stderr);
    }
    assert!(!ran.stderr.contains(script.0.to_str().unwrap()));
}

#[test]
fn every_kind_of_value_is_checked_by_its_own_type() {
    let script = Script::new(
        "enum Colour { Red, Green }
type Seat with [int] { min: 1, max: 9 }
type Name with [string] { min: 2, max: 5 }
fn main(at: Colour, seat: Seat, who: Name, wait: duration, price: money, to: email, share: float, sure: bool) {
    echo \"{at} {seat} {who} {wait} {price} {to} {share} {sure}\"
}
",
    );
    let binary = script.build(&[]);
    let good = [
        "Red", "3", "Joan", "2m", "-GBP1.50", "a@b.co", "0.5", "true",
    ];
    let named = |change: Option<(usize, &str)>| -> Vec<String> {
        let names = ["at", "seat", "who", "wait", "price", "to", "share", "sure"];
        let pairs = names.iter().zip(good).enumerate();
        pairs
            .map(|(i, (name, value))| {
                let value = change.filter(|c| c.0 == i).map_or(value, |c| c.1);
                format!("--{name}={value}")
            })
            .collect()
    };
    let words = named(None);
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    script.prints(&binary, &words, "Red 3 Joan 2m -GBP1.50 a@b.co 0.5 true");
    for (at, value, argument) in [
        (0, "Blue", "at"),
        (1, "10", "seat"),
        (2, "J", "who"),
        (3, "2", "wait"),
        (4, "1.50", "price"),
        (5, "nobody", "to"),
        (6, "nan", "share"),
        (7, "1", "sure"),
    ] {
        let words = named(Some((at, value)));
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        script.refuses(&binary, &words, Some(argument), "value");
    }
}

#[test]
fn a_list_takes_the_words_that_are_left() {
    let script = Script::new(
        "fn main(first: string, counts: list<int>, loud: bool = false) { echo \"{first} {counts} {loud}\" }",
    );
    let binary = script.build(&[]);
    script.prints(
        &binary,
        &["a", "1", "--loud", "2", "-3"],
        "a [1, 2, -3] true",
    );
    script.prints(
        &binary,
        &["--counts", "1", "a", "--counts=2"],
        "a [1, 2] false",
    );
    script.refuses(&binary, &["a"], Some("counts"), "missing");
    script.refuses(&binary, &["a", "1", "b"], Some("counts"), "value");

    let script = Script::new(
        "fn main(name?: string, files?: list<string>) { echo name ?? 'nobody'\necho files ?? 'none' }",
    );
    let binary = script.build(&[]);
    script.prints(&binary, &[], "nobody\nnone");
    script.prints(&binary, &["--files", "a"], "nobody\n[a]");
    script.prints(&binary, &["Joan", "b"], "Joan\n[b]");
}

#[test]
fn what_must_be_given_is_filled_before_what_is_optional() {
    let script = Script::new("fn main(from?: string, to: string) { echo \"{from} {to}\" }");
    let binary = script.build(&[]);
    script.prints(&binary, &["a"], "null a");
    script.prints(&binary, &["a", "b"], "b a");

    let script = Script::new(
        "fn main(to: string, price?: money, files: list<string>) { echo \"{to} {price} {files}\" }",
    );
    let binary = script.build(&[]);
    script.prints(&binary, &["a", "b", "c"], "a null [b, c]");
    script.prints(&binary, &["a", "b", "--price=GBP2.50"], "a GBP2.50 [b]");
}

#[test]
fn named_alternatives_are_given_by_name_and_only_one_of_them() {
    let script = Script::new(
        "fn main(text: string, (email: email | phone: string)) { echo \"{text} {email} {phone}\" }",
    );
    let binary = script.build(&[]);
    script.prints(&binary, &["hi", "--phone", "12"], "hi null 12");
    script.refuses(&binary, &["hi"], Some("email"), "choice");
    script.refuses(
        &binary,
        &["hi", "--phone", "12", "--email", "a@b.co"],
        Some("email"),
        "choice",
    );
    script.refuses(&binary, &["hi", "12"], None, "extra");

    let script = Script::new("fn main((loud: bool | calls: int)?) { echo \"{loud} {calls}\" }");
    let binary = script.build(&[]);
    script.prints(&binary, &[], "null null");
    script.prints(&binary, &["--loud"], "true null");
    script.refuses(&binary, &["--loud", "--calls=2"], Some("loud"), "choice");
}

#[test]
fn options_of_kscript_never_become_words_of_the_script() {
    let script = Script::new(GREET);
    let binary = script.build(&[]);
    // `--gc-stats` and `--memory` are KScript's own wherever they stand.
    script.prints(
        &binary,
        &["Joan", "--memory", "64MB"],
        "began\nJoan 1 false",
    );
    // A grant with `=` or a misspelled one is refused, never passed on.
    script.refuses(&binary, &["Joan", "--read=data"], Some("read"), "form");
    script.refuses(&binary, &["--raed", "data"], Some("raed"), "unknown");
    // An option takes its value before the script sees a word.
    let ran = script.cli(&["tool.kscript", "--read", "Joan"]);
    assert_ne!(ran.status, Some(0));
    assert!(!ran.stdout.contains("Joan"), "{}", ran.stdout);
    // After `--` the same text is only text.
    script.prints(&binary, &["--", "--read"], "began\n--read 1 false");
}

/// A name in another case is the same name in every alphabet.
#[test]
fn a_name_in_another_case_is_found_in_every_language() {
    let script = Script::new("fn main(имя: string, größe: int = 1) { echo \"{имя} {größe}\" }");
    for flags in [&[][..], &["--native"]] {
        let binary = script.build(flags);
        script.prints(&binary, &["--größe=2", "--имя", "Ada"], "Ada 2");
        for (word, typed, meant) in [
            ("--ИМЯ=Ada", "ИМЯ", "имя"),
            ("--GRÖSSE", "GRÖSSE", "größe"),
            // The Kelvin sign is a k in another case.
            ("--loc\u{212a}ed", "loc\u{212a}ed", "locked"),
        ] {
            script.refuses(&binary, &["Ada", word], Some(typed), "unknown");
            let [short, _, standalone] = script.everywhere(&binary, &["Ada", word]);
            assert_eq!(short.diagnostic()["needs"], meant);
            let told = format!("--{meant}");
            assert!(standalone.stderr.contains(&told), "{}", standalone.stderr);
        }
    }
}

#[test]
fn a_parameter_cannot_have_the_name_of_an_option() {
    for name in [
        "read", "exec", "env", "json", "locked", "help", "gcStats", "readEnv", "port",
    ] {
        let source = format!("fn main({name}: string) {{ echo {name} }}");
        let script = Script::new(&source);
        let error = script.check();
        assert_eq!(error["code"], "KS_SIGNATURE", "{name} {error}");
        assert_eq!(error["start"], source.find(name).unwrap(), "{error}");
        assert!(error["help"].is_string());
    }
}

/// An option that is added to KScript and its help, but not to `words`, would
/// be a word of the script.
#[test]
fn every_option_in_the_help_is_kept_from_scripts() {
    let script = Script::new("fn main(words: list<string>) { echo words }");
    let mut options = std::collections::BTreeSet::new();
    for topic in ["run", "serve"] {
        // A command this build leaves out has no help.
        let help = script.cli(&["help", topic]).stdout;
        for part in help.split("--").skip(1) {
            let name = part.split(|c: char| !(c.is_ascii_lowercase() || c == '-'));
            options.extend(name.take(1).filter(|s| !s.is_empty()).map(str::to_owned));
        }
    }
    assert!(options.contains("read"), "{options:?}");
    for option in options {
        let mut name = String::new();
        for (i, part) in option.split('-').enumerate() {
            name += &match i {
                0 => part.to_owned(),
                _ => part[..1].to_uppercase() + &part[1..],
            };
        }
        let script = Script::new(&format!("fn main({name}: string) {{}}"));
        assert_eq!(script.check()["code"], "KS_SIGNATURE", "{option}");
    }
}

#[test]
fn a_main_that_words_cannot_fill_does_not_compile() {
    let declared = "interface Shape { size: int }\nsealed type Token with [string] {}\n";
    for (params, at) in [
        ("x: any", "x"),
        ("x: map", "x"),
        ("x: list", "x"),
        ("x: bytes", "x"),
        ("x: int|string", "x"),
        ("x: Shape", "x"),
        ("x: Token", "x"),
        ("x: fn(int): int", "x"),
        ("x: list<Shape>", "x"),
        ("files: list<string>, out: string", "files"),
        ("a?: list<string>, b?: int", "a"),
    ] {
        let source = format!("{declared}fn main({params}) {{}}");
        let error = Script::new(&source).check();
        assert_eq!(error["code"], "KS_SIGNATURE", "{params} {error}");
        let start = source.find("main(").unwrap() + 5;
        assert_eq!(error["start"], start, "{params} {error}");
        assert!(source[start..].starts_with(at));
    }
}

#[test]
fn a_script_without_parameters_takes_no_words() {
    for source in [
        "echo 'began'",
        "fn main() { echo 'began' }",
        "import './lib.kscript' as lib\nfn main() { lib.main('began') }",
    ] {
        let script = Script::new(source);
        script.write("lib.kscript", "export fn main(text: string) { echo text }");
        // A built program has a refusal of its own for this.
        for flags in [&[][..], &["--native"]] {
            let binary = script.build(flags);
            script.prints(&binary, &[], "began");
            script.prints(&binary, &["--"], "began");
            script.prints(&binary, &["--memory", "64MB"], "began");
            for words in [&["Joan"][..], &["--", "--loud"], &[""], &["-5"]] {
                script.refuses(&binary, words, None, "extra");
            }
            for words in [&["--loud"][..], &["Joan", "--loud=1"], &["-loud", "--"]] {
                script.refuses(&binary, words, Some("loud"), "unknown");
            }
            script.refuses(&binary, &["--memory=64MB"], Some("memory"), "form");
            script.refuses(&binary, &vec!["x"; 10_001], None, "limit");
        }
    }
}

#[test]
fn words_need_the_file_before_them() {
    let script = Script::new(GREET);
    script.write("main.kscript", "echo 'project'");
    for args in [&["run", "--", "Joan"][..], &["run", "--loud"]] {
        let ran = script.cli(args);
        assert_eq!(ran.status, Some(2), "{}", ran.stdout);
        assert_eq!(ran.diagnostic()["reason"], "file");
    }
    // `--env NAME` is the one option that may stand before the file.
    let ran = script.cli(&["run", "--env", "dev", "tool.kscript", "Joan", "--loud"]);
    assert_eq!(ran.status, Some(0), "{}", ran.stdout);
    assert!(ran.stdout.contains("Joan 1 true"), "{}", ran.stdout);
    // Other commands take no words.
    for args in [
        &["check", "tool.kscript", "Joan"][..],
        &["bench", "tool.kscript", "Joan"],
        &["build", "tool.kscript", "Joan"],
    ] {
        assert_eq!(script.cli(args).diagnostic()["code"], "KS_USAGE");
    }
    // Nor can a benchmark run a script that needs one.
    let ran = script.cli(&["bench", "tool.kscript"]);
    assert_eq!(ran.diagnostic()["argument"], "name");
}

#[test]
fn help_is_made_from_the_signature_and_runs_nothing() {
    let script = Script::new(
        "enum Colour { Red, Green }
echo 'began'
fn main(name: string, at: Colour = Red, key?: hidden string, times: int = 7) {}
",
    );
    let binary = script.build(&[]);
    for flag in ["--help", "-h"] {
        let [short, run, standalone] = script.everywhere(&binary, &["Joan", flag]);
        let reply: Value = serde_json::from_str(&run.stdout).unwrap();
        let text = reply["result"]["help"].as_str().unwrap();
        for (help, status) in [
            (short.stdout.as_str(), short.status),
            (text, run.status),
            (standalone.stdout.as_str(), standalone.status),
        ] {
            assert_eq!(status, Some(0));
            for part in ["<name>", "--at", "Green", "Red", "--key", "--times", "7"] {
                assert!(help.contains(part), "{part}: {help}");
            }
            assert!(!help.contains("began"), "{help}");
        }
    }
    // The command's own help is still its own.
    let ran = script.cli(&["run", "--help"]);
    assert!(ran.stdout.contains("--read-env"));
    let script = Script::new("echo 'began'");
    let binary = script.build(&[]);
    for ran in script.everywhere(&binary, &["--help"]) {
        assert_eq!(ran.status, Some(0));
        assert!(!ran.stdout.contains("began"));
    }
}

#[test]
fn a_hidden_word_is_covered_and_never_repeated() {
    let script = Script::new(
        "type Pin with [int] { min: 1000, max: 9999 }
fn main(key: hidden string, pin: hidden Pin = 1234) { echo key }
",
    );
    let binary = script.build(&[]);
    let secret = "s3cret77";
    // Its name holds a process id, which may spell the default.
    let folder = script.0.file_name().unwrap().to_str().unwrap();
    for words in [
        &[secret][..],
        &["--key", secret],
        &["ok", secret],
        &["--pin", secret, "ok"],
        &["ok", "--pin", "s3cret77"],
        &["--s3cret77"],
        &["--key", "--s3cret77"],
        &["ok", "--help"],
    ] {
        for ran in script.everywhere(&binary, words) {
            let all = format!("{}{}", ran.stdout, ran.stderr).replace(folder, "");
            assert!(!all.contains(secret), "{words:?} {all}");
            assert!(!all.contains("1234"), "{words:?} {all}");
        }
    }
}

#[test]
fn what_a_value_may_be_is_told_unless_it_is_hidden() {
    // A rule's own values are the script's text: a terminal never obeys them.
    let script = Script::new(
        "type Mark with [string] { oneOf: [\"a\\u{1b}[31m\", \"b\"] }
type Free with [int] { not: [13] }
fn main(mark: Mark, free: Free = 7) { echo mark }
",
    );
    let binary = script.build(&[]);
    for ran in script.everywhere(&binary, &["c"]) {
        let all = format!("{}{}", ran.stdout, ran.stderr);
        assert_eq!(ran.status, Some(2), "{all}");
        assert!(all.contains("[31m"), "{all}");
        assert!(!all.contains('\u{1b}') && !all.contains("\\u001b"), "{all}");
    }
    for ran in script.everywhere(&binary, &["--help"]) {
        assert_eq!(ran.status, Some(0));
        assert!(!ran.stdout.contains('\u{1b}'), "{}", ran.stdout);
        assert!(!ran.stdout.contains("\\u001b"), "{}", ran.stdout);
        assert!(ran.stdout.contains("13"), "{}", ran.stdout);
    }
    // A whole number was given, so the message must say which it cannot be.
    let error = script
        .cli(&["tool.kscript", "b", "--free", "13"])
        .diagnostic();
    assert_eq!(error["argument"], "free");
    assert!(error["needs"].as_str().unwrap().contains("13"), "{error}");

    // The values that a hidden parameter may have are as secret as its own.
    let script = Script::new(
        "type Pin with [string] { oneOf: [\"s3cret77\", \"s3cret78\"] }
type Safe with [int] { not: [77123] }
fn main(pin: hidden Pin, safe: hidden Safe = 1) { echo pin }
",
    );
    let binary = script.build(&[]);
    for words in [&["no"][..], &["s3cret77", "--safe=77123"], &[], &["-h"]] {
        for ran in script.everywhere(&binary, words) {
            let all = format!("{}{}", ran.stdout, ran.stderr);
            assert!(!all.contains("s3cret"), "{words:?} {all}");
            assert!(!all.contains("77123"), "{words:?} {all}");
        }
    }
}

#[cfg(unix)]
#[test]
fn nobody_has_to_read_the_help_of_a_built_program() {
    let script = Script::new(GREET);
    let program = script.build(&[]);
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let ran = Command::new(&program)
        .arg("--help")
        .stdout(writer)
        .output()
        .unwrap();
    assert_eq!(ran.status.code(), Some(0), "{ran:?}");
}

#[test]
fn words_are_bounded_in_size_and_number() {
    let script = Script::new("fn main(words: list<string>) { echo words.length }");
    let binary = script.build(&[]);
    let many = vec!["x"; 10_001];
    script.refuses(&binary, &many, None, "limit");
    script.prints(&binary, &many[..10_000], "10000");
}

#[cfg(unix)]
#[test]
fn a_word_that_is_no_text_is_refused() {
    use std::os::unix::ffi::OsStrExt;
    let script = Script::new(GREET);
    let binary = script.build(&[]);
    let raw = std::ffi::OsStr::from_bytes(b"Jo\xffan");
    let cli = Command::new(env!("CARGO_BIN_EXE_kscript"))
        .current_dir(&script.0)
        .arg("tool.kscript")
        .arg(raw)
        .output()
        .unwrap();
    // Some systems refuse such a word before the program begins.
    let cli = Ran::new(cli);
    assert_eq!(cli.status, Some(2), "{}", cli.stderr);
    assert_eq!(cli.diagnostic()["reason"], "text");
    let built = Ran::new(Command::new(&binary).arg(raw).output().unwrap());
    assert_eq!(built.status, Some(2), "{}", built.stderr);
}

#[test]
fn main_chooses_the_exit_code() {
    let script = Script::new(
        "type Code with [int] { min: 0, max: 900 }
fn main(code: Code = 0): Code { echo 'done'\nreturn code }
",
    );
    let binary = script.build(&[]);
    script.prints(&binary, &[], "done");
    for code in [1, 7, 255] {
        let word = format!("--code={code}");
        let [short, run, standalone] = script.everywhere(&binary, &[&word]);
        for ran in [&short, &run, &standalone] {
            assert_eq!(ran.status, Some(code), "{} {}", ran.stdout, ran.stderr);
        }
        assert_eq!(short.stdout, "done\n");
        assert_eq!(standalone.stdout, "done\n");
        let reply: Value = serde_json::from_str(&run.stdout).unwrap();
        assert_eq!(reply["result"]["output"], "done");
        assert_eq!(reply["result"]["exitCode"], code);
    }
    let [short, run, standalone] = script.everywhere(&binary, &["--code", "256"]);
    for ran in [&short, &run] {
        assert_eq!(ran.status, Some(3));
        assert_eq!(ran.diagnostic()["code"], "KS_EXIT");
    }
    assert_eq!(standalone.status, Some(3));
    assert!(standalone.stderr.starts_with("KS_EXIT "));

    // A benchmark says how the benchmark went.
    let bench = Script::new("fn main(): int => 7").cli(&["bench", "tool.kscript"]);
    assert_eq!(bench.status, Some(0), "{}", bench.stdout);

    // Only an int is a code. Any other result is ignored, as before.
    // Each signature needs its own entry point. Build at most two at a
    // time in separate directories, checking all three invocation forms.
    let sources = [
        "fn main(): string => 'x'",
        "fn main(): int? => null",
        "fn main() => 5",
        "export fn main(): bool => false",
    ];
    let check = |part: &[&str]| {
        for &source in part {
            let script = Script::new(source);
            let binary = script.build(&[]);
            for ran in script.everywhere(&binary, &[]) {
                assert_eq!(ran.status, Some(0), "{source} {}", ran.stderr);
            }
        }
    };
    if crate::support::batch_native() {
        let (first, second) = sources.split_at(sources.len() / 2);
        std::thread::scope(|scope| {
            scope.spawn(|| check(first));
            check(second);
        });
    } else {
        check(&sources);
    }
}

/// The lines a diagnostic names, from the throw to the outermost call.
fn lines(error: &Value) -> Vec<u64> {
    let calls = error["calls"].as_array().cloned().unwrap_or_default();
    std::iter::once(error)
        .chain(&calls)
        .map(|at| at["span"]["line"].as_u64().unwrap())
        .collect()
}

#[test]
fn an_uncaught_throw_tells_its_message_place_and_callers() {
    let script = Script::new(
        "import './lib.kscript' as lib
fn main() {
    best()
}
fn best(): int {
    return lib.first([])
}
",
    );
    script.write(
        "lib.kscript",
        "export fn first(xs: list): any {\n    throw \"No scores yet\"\n}\n",
    );
    let binary = script.build(&[]);
    let [short, run, standalone] = script.everywhere(&binary, &[]);
    for ran in [&short, &run] {
        assert_eq!(ran.status, Some(3));
        let error = ran.diagnostic();
        assert_eq!(error["code"], "KS_THROW");
        assert_eq!(error["message"], "No scores yet");
        assert_eq!(lines(&error), [2, 6, 3]);
        assert!(error["file"].as_str().unwrap().ends_with("lib.kscript"));
        assert_eq!(error["calls"][0]["function"], "best");
        assert_eq!(error["calls"][1]["function"], "main");
    }
    assert_eq!(standalone.status, Some(3));
    let stderr = &standalone.stderr;
    let first = stderr.lines().next().unwrap();
    assert!(first.starts_with("KS_THROW ") && first.ends_with("No scores yet"));
    let places: Vec<_> = ["lib.kscript:2", "tool.kscript:6", "tool.kscript:3"]
        .iter()
        .map(|place| stderr.find(place).unwrap_or_else(|| panic!("{stderr}")))
        .collect();
    assert!(places.is_sorted(), "{stderr}");
    // A built program names no path of the machine that built it.
    let bytes = fs::read(&binary).unwrap();
    let root = script.0.to_str().unwrap().as_bytes();
    assert!(!bytes.windows(root.len()).any(|part| part == root));
}

#[test]
fn every_failure_names_what_called_the_function() {
    let script = Script::new(
        "import './lib.kscript' as lib
fn main() {
    echo share(0)
}
fn share(people: int): int {
    return lib.split(people)
}
",
    );
    script.write(
        "lib.kscript",
        "export fn split(people: int): int {\n    return [12][people + 1]\n}\n",
    );
    for ran in [
        script.cli(&["tool.kscript"]),
        script.cli(&["run", "tool.kscript"]),
    ] {
        let error = ran.diagnostic();
        assert_ne!(error["code"], "KS_THROW");
        assert_eq!(lines(&error), [2, 6, 3], "{error}");
        assert_eq!(error["calls"][0]["function"], "share");
        assert_eq!(error["calls"][1]["function"], "main");
    }
    // A failure that nothing called has nothing to list.
    let script = Script::new("let people = 0\necho 12 / people\n");
    let error = script.cli(&["tool.kscript"]).diagnostic();
    assert!(error.get("calls").is_none(), "{error}");
}

#[test]
fn a_passed_on_exception_keeps_its_place() {
    for source in [
        "fn f() {\n    throw Bad \"no\"\n}\ntry { f() } finally { echo 'x' }",
        "fn f() {\n    throw Bad \"no\"\n}\ntry { f() } catch e { throw }",
        "fn f() {\n    throw Bad \"no\"\n}\ntry { f() } catch Other as e { echo 'x' }",
        "fn f() {\n    throw Bad \"no\"\n}\ntry { f() } catch e { throw e }",
    ] {
        let script = Script::new(source);
        let binary = script.build(&[]);
        let [short, _, standalone] = script.everywhere(&binary, &[]);
        assert_eq!(lines(&short.diagnostic()), [2, 4], "{source}");
        assert!(standalone.stderr.contains("tool.kscript:2"), "{source}");
    }
    // A new one has its own.
    let script = Script::new(
        "fn f() { throw Bad \"old\" }\ntry { f() } catch e {\n    throw Worse \"new\"\n}",
    );
    let error = script.cli(&["tool.kscript"]).diagnostic();
    assert_eq!(error["message"], "new");
    assert_eq!(lines(&error), [3]);
}

/// The function and the line of its call, for each call that a program names
/// when it stops, and the place of the failure first.
fn told(ran: &Ran) -> Vec<String> {
    let mut lines = ran.stderr.lines();
    let first = lines.next().unwrap().split("  ").next().unwrap();
    let place = |text: &str| text.rsplit_once(':').unwrap().0.to_owned();
    std::iter::once(place(first))
        .chain(lines.map(|line| place(line.trim_start().strip_prefix("in ").unwrap())))
        .collect()
}

#[test]
fn every_program_names_the_same_functions_and_callers() {
    // Functions that nothing calls are left out of a program, which must not
    // give their names to others. An exception that a handler hands to another
    // function is not called twice by the first.
    let script = Script::new(
        "import './lib.kscript' as lib
fn idle(): int => 1
fn main() {
    try { best() } catch e { again(e) }
}
fn spare(): int => 2
fn again(e: any) {
    throw e
}
fn best(): int {
    return lib.first([])
}
",
    );
    script.write(
        "lib.kscript",
        "export fn other(): int => 3\nexport fn first(xs: list): any {\n    throw \"No\"\n}\n",
    );
    let expected = [
        "KS_THROW lib.kscript:3",
        "first, called at tool.kscript:11",
        "best, called at tool.kscript:4",
    ];
    let error = script.cli(&["tool.kscript"]).diagnostic();
    assert_eq!(lines(&error), [3, 11, 4]);
    assert_eq!(error["calls"][0]["function"], "best");
    assert_eq!(error["calls"][1]["function"], "main");
    for flags in [&[][..], &["--native"]] {
        let binary = script.build(flags);
        let ran = Ran::new(Command::new(&binary).output().unwrap());
        assert_eq!(ran.status, Some(3));
        assert_eq!(told(&ran), expected, "{flags:?} {}", ran.stderr);
    }
}

#[test]
fn thrown_text_is_an_exception_like_any_other() {
    let script = Script::new("try { throw \"gone\" } catch e { echo \"{e.type} {e.message}\" }");
    let binary = script.build(&[]);
    script.prints(&binary, &[], "Error gone");
    // Anything else still is none, and an earlier message is not its own.
    let script = Script::new("try { throw \"earl1er\" } catch e { echo 'x' }\nthrow 5");
    let binary = script.build(&[]);
    for ran in script.everywhere(&binary, &[]) {
        assert_eq!(ran.status, Some(3));
        assert!(!format!("{}{}", ran.stdout, ran.stderr).contains("earl1er"));
    }
}

#[test]
fn a_thrown_message_is_harmless_bounded_and_the_only_part_told() {
    // Escapes, line breaks and direction marks cannot reach a terminal.
    let script = Script::new(
        "fn main(text: string) { throw { type: \"Bad\", message: text, note: \"p4yload\" } }",
    );
    let binary = script.build(&[]);
    let hostile = "a\u{1b}[31mb\r\nerror: c\u{7}\u{9b}d\u{202e}e";
    for ran in script.everywhere(&binary, &[hostile]) {
        assert_eq!(ran.status, Some(3));
        let all = format!("{}{}", ran.stdout, ran.stderr);
        assert!(!all.contains("p4yload"), "{all}");
        // JSON escapes a line break. A path on Windows can hold the same `\r`,
        // so look for the one after the text.
        for bad in [
            "\u{1b}", "\\u001b", "\r", "[31mb\\r", "\u{7}", "\u{9b}", "\u{202e}",
        ] {
            assert!(!all.contains(bad), "{bad:?} {all}");
        }
        assert!(all.contains("[31mb"), "{all}");
        let message = all.lines().find(|line| line.contains("[31mb")).unwrap();
        assert!(message.contains("error: c"), "{all}");
    }
    let long = "x".repeat(5000);
    for ran in script.everywhere(&binary, &[&long]) {
        let all = format!("{}{}", ran.stdout, ran.stderr);
        assert!(all.contains(&long[..500]) && !all.contains(&long[..1500]));
    }
}

#[test]
fn a_hidden_value_stays_hidden_in_a_thrown_message() {
    for body in [
        "throw Bad \"key {key}\"",
        "throw { type: \"Bad\", message: key }",
        "throw key",
    ] {
        let script = Script::new(&format!("fn main(key: hidden string) {{ {body} }}"));
        // Refused while compiling is as good.
        if script.check().is_object() {
            continue;
        }
        let binary = script.build(&[]);
        for ran in script.everywhere(&binary, &["s3cret77"]) {
            let all = format!("{}{}", ran.stdout, ran.stderr);
            assert_eq!(ran.status, Some(3), "{all}");
            assert!(!all.contains("s3cret77"), "{body} {all}");
        }
    }
}
