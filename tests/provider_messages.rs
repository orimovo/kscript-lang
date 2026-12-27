//! A provider's note beside a reply is for a person who sits at a developer
//! command. A pipe, CI, production and a program that runs never get it, and
//! nothing a provider prints is shown.
#![cfg(all(unix, feature = "ide"))]

use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

// Prints to its errors, and answers each frame with the value `v` and a note
// that holds what it was told, hostile characters and 5000 more.
const PROVIDER: &str = r#"#!/bin/sh
echo PRINTED >&2
le32() {
    for bits in 0 8 16 24; do printf "\\$(printf '%03o' $((($1 >> bits) & 255)))"; done
}
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    dd bs=1 count="$size" 2>/dev/null >/dev/null
    {
        printf 'told=%s \033[2J\r\342\200\256\342\200\250\342\201\246\nFORGED ' "${KSCRIPT_DEVELOPING:-no}"
        head -c 5000 /dev/zero | tr '\0' z
    } > note
    n=$(wc -c < note | tr -d ' ')
    le32 $((13 + n))
    le32 0
    le32 1
    printf v
    le32 $((n + 1073741824))
    cat note
done
"#;

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("kscript-note-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("tool")).unwrap();
        let project = Self(root.canonicalize().unwrap());
        let manifest = json!({"schemaVersion": 1,
            "dependencies": {"acme/tool": {"path": "tool", "host": ["service"]}}});
        project.put("kscript.json", &manifest.to_string());
        let tool = json!({"schemaVersion": 1, "kind": "library", "name": "acme/tool",
            "version": "1.0.0", "exports": {".": "index.kscript"},
            "commands": {"tool": {"program": "command"}}});
        project.put("tool/kscript.json", &tool.to_string());
        project.put(
            "tool/index.kscript",
            "export fn ask(): any => hostService([\"sql.query\"])\n\
             export fn command(words: list<string>): map {\n    let reply = ask()\n    \
             return {text: \"values={reply.values.length}\"}\n}\n",
        );
        project.put(
            "main.kscript",
            "import \"acme/tool\" as tool\nlet reply = tool.ask()\necho reply.values.length\n",
        );
        project.put("provider", PROVIDER);
        let provider = project.0.join("provider");
        fs::set_permissions(provider, fs::Permissions::from_mode(0o700)).unwrap();
        for flags in [&[][..], &["--env", "dev"]] {
            let words = [&["lock", "main.kscript"], flags].concat();
            let output = project.command(&words, &[]).output().unwrap();
            assert!(output.status.success(), "{output:?}");
        }
        project
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn command(&self, words: &[&str], shell: &[(&str, &str)]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        command.args(words);
        self.surround(&mut command, shell);
        command
    }

    fn surround(&self, command: &mut Command, shell: &[(&str, &str)]) {
        command
            .current_dir(&self.0)
            .env_remove("CI")
            .env_remove("KSCRIPT_ENV")
            // The host decides this, not the shell.
            .env("KSCRIPT_DEVELOPING", "1")
            .envs(shell.iter().copied())
            .stdin(Stdio::null());
    }

    /// What reaches pipes, as in CI or a log.
    fn piped(&self, words: &[&str], shell: &[(&str, &str)]) -> String {
        let service = self.0.join("provider");
        let words = [words, &["--service", service.to_str().unwrap()]].concat();
        let output = self.command(&words, shell).output().unwrap();
        let said = [output.stdout, output.stderr].concat();
        String::from_utf8_lossy(&said).into_owned()
    }

    /// What a person at a terminal reads, or `None` without `script`.
    fn watched(&self, words: &[&str], shell: &[(&str, &str)]) -> Option<String> {
        let service = self.0.join("provider");
        let kscript = env!("CARGO_BIN_EXE_kscript");
        let words = [words, &["--service", service.to_str().unwrap()]].concat();
        let mut command = Command::new("script");
        if cfg!(target_os = "macos") {
            command.args(["-q", "/dev/null", kscript]).args(&words);
        } else {
            let line = format!("'{kscript}' '{}'", words.join("' '"));
            command.args(["-qec", &line, "/dev/null"]);
        }
        self.surround(&mut command, shell);
        let output = command.output().ok()?;
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const COMMAND: [&str; 2] = ["tool", "go"];

#[test]
fn a_pipe_and_a_program_that_runs_get_nothing() {
    let project = Project::new("piped");
    for (words, shell) in [
        (&COMMAND[..], &[][..]),
        (&COMMAND, &[("CI", "true")]),
        (&["run", "main.kscript"], &[]),
    ] {
        let said = project.piped(words, shell);
        // The note is no value of the reply.
        assert!(said.contains('1'), "{words:?}: {said}");
        for held in ["told=", "FORGED", "PRINTED"] {
            assert!(!said.contains(held), "{words:?} {shell:?}: {said}");
        }
    }
}

#[test]
fn a_person_at_a_terminal_reads_one_clean_line() {
    let project = Project::new("watched");
    let Some(said) = project.watched(&COMMAND, &[]) else {
        eprintln!("skipped: no script command");
        return;
    };
    assert!(said.contains("told=1"), "{said}");
    assert!(said.contains("values=1"), "{said}");
    assert!(!said.contains("PRINTED"), "{said}");
    for hostile in ['\u{1b}', '\u{202e}', '\u{2028}', '\u{2066}'] {
        assert!(!said.contains(hostile), "{hostile:?}: {said}");
    }
    // One line, which the provider cannot break, and not all it sent.
    let line = said.lines().find(|line| line.contains("told=1")).unwrap();
    assert!(line.contains("FORGED"), "{said}");
    let kept = said.matches('z').count();
    assert!((100..600).contains(&kept), "{kept}");
}

#[test]
fn ci_and_production_get_nothing_however_they_are_named() {
    let project = Project::new("named");
    if project.watched(&["--version"], &[]).is_none() {
        return;
    }
    let silent = |case: &str, shell: &[(&str, &str)]| {
        let said = project.watched(&COMMAND, shell).unwrap();
        assert!(!said.contains("told="), "{case}: {said}");
    };
    for (name, value) in [
        ("CI", "true"),
        ("CI", "false"),
        ("KSCRIPT_ENV", "ci"),
        ("KSCRIPT_ENV", "prod"),
    ] {
        silent(value, &[(name, value)]);
    }
    for line in ["KSCRIPT_ENV=ci\n", "KSCRIPT_ENV=CI\n", "KSCRIPT_ENV=prod\n"] {
        project.put(".env", line);
        silent(line, &[]);
    }
    fs::remove_file(project.0.join(".env")).unwrap();
    project.put(".env.ci", "");
    silent(".env.ci", &[]);
    fs::remove_file(project.0.join(".env.ci")).unwrap();
    for name in ["ci", "prod"] {
        let said = project
            .watched(&[&COMMAND[..], &["--env", name]].concat(), &[])
            .unwrap();
        assert!(!said.contains("told="), "--env {name}: {said}");
    }
    // The same project speaks again when nothing names either.
    assert!(project.watched(&COMMAND, &[]).unwrap().contains("told=1"));
}

#[test]
fn a_launch_setup_counts_as_what_it_extends() {
    crate::support::needs_released_catalogue!();
    let project = Project::new("setups");
    if project.watched(&["--version"], &[]).is_none() {
        return;
    }
    let run = |words: &[&str]| {
        let output = project.command(words, &[]).output().unwrap();
        assert!(output.status.success(), "{words:?}: {output:?}");
    };
    run(&["lib", "add", "kscript/run"]);
    // By its name, and as the setup that runs when nothing names one.
    for (parent, named, shown) in [
        ("production", true, false),
        ("ci", true, false),
        ("work", true, true),
        ("ci", false, false),
        ("work", false, true),
    ] {
        let (first, second) = match named {
            true => ("(default)", String::new()),
            false => ("", "default, ".to_owned()),
        };
        project.put(
            "environments.kscript",
            &format!(
                "import \"kscript/run\" as environment\n\n\
                 environment {parent}{first} {{\n    run(as: script, entry: \"main.kscript\")\n}}\n\n\
                 environment live({second}extends: {parent}) {{\n}}\n"
            ),
        );
        project.put(".env.live", "");
        run(&["deploy", "--lock"]);
        run(&["lock", "main.kscript"]);
        let shell: &[(&str, &str)] = match named {
            true => &[("KSCRIPT_ENV", "live")],
            false => &[],
        };
        let said = project.watched(&COMMAND, shell).unwrap();
        // A developer command does not run at all in production.
        assert_eq!(said.contains("values=1"), parent != "production", "{said}");
        assert_eq!(said.contains("told="), shown, "{parent} {named}: {said}");
    }
}

// `features`: no error, then one line for the start log.
const SAYS: &str = r#"#!/bin/sh
echo PRINTED >&2
dd bs=1 count=16 >/dev/null 2>&1
printf '\030\000\000\000\000\000\000\000\020\000\000\000say:minimum is 8'
cat >/dev/null
"#;

// Ends without an answer.
const ENDS: &str = "#!/bin/sh\nexit 1\n";

// Never answers `features`, and ends with its input. Any other frame is read,
// held for two seconds, so that every worker needs a process, and answered
// with the value `v`.
const SILENT_ON_FEATURES: &str = r#"#!/bin/sh
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    case "$(dd bs=1 count="$size" 2>/dev/null | tr -d '\000-\037')" in
    features) echo asked >> asked; cat >/dev/null; exit 0 ;;
    esac
    sleep 2
    printf '\011\000\000\000\000\000\000\000\001\000\000\000v'
done
"#;

/// A site that runs, with the lines of its log.
struct Site {
    child: std::process::Child,
    log: std::sync::mpsc::Receiver<String>,
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Site {
    /// `body` answers every request and `provider` is granted to the site.
    fn start(name: &str, provider: &str, body: &str, workers: &str) -> (Project, Self) {
        let project = Project::new(name);
        project.put("provider", provider);
        fs::create_dir(project.0.join("web")).unwrap();
        let web = json!({"schemaVersion": 1, "kind": "library", "name": "acme/web",
            "version": "1.0.0", "exports": {".": "index.kscript"}});
        project.put("web/kscript.json", &web.to_string());
        project.put(
            "web/index.kscript",
            "export fn receive(): string => hostReceive(\"\\r\\n\\r\\n\")\n\
             export fn reply(text: string): bool => hostSend(text)\n\
             export fn ask(): any => hostService([\"tool.work\"])\n",
        );
        project.put(
            "web.kscript",
            &format!("import \"acme/web\" as web\nfn serve() {{\n    web.receive()\n    {body}\n}}\nserve()\n"),
        );
        let manifest = json!({"schemaVersion": 1,
            "dependencies": {"acme/web": {"path": "web", "host": ["listen", "service"]}}});
        project.put("kscript.json", &manifest.to_string());
        let lock = project
            .command(&["lock", "web.kscript"], &[])
            .output()
            .unwrap();
        assert!(lock.status.success(), "{lock:?}");
        let service = project.0.join("provider");
        let words = ["run", "web.kscript", "--serve", "--listen", "127.0.0.1:0"];
        // The host says how many serve, not the shell.
        let mut command = project.command(&words, &[("KSCRIPT_SERVE_WORKERS", "9")]);
        command
            .args(["--workers", workers, "--service"])
            .arg(service);
        command.stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let lines = BufReader::new(child.stderr.take().unwrap());
        let (send, log) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in lines.lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        (project, Self { child, log })
    }

    /// The lines up to and with the first that `wanted` takes.
    fn until(&self, wanted: impl Fn(&str) -> bool) -> Vec<String> {
        let mut said = Vec::new();
        while let Ok(line) = self.log.recv_timeout(Duration::from_secs(40)) {
            let found = wanted(&line);
            said.push(line);
            if found {
                return said;
            }
        }
        panic!("{said:?}");
    }
}

#[test]
fn a_site_without_a_provider_still_builds_native() {
    let project = Project::new("native");
    fs::create_dir(project.0.join("web")).unwrap();
    let web = json!({"schemaVersion": 1, "kind": "library", "name": "acme/web",
        "version": "1.0.0", "exports": {".": "index.kscript"}});
    project.put("web/kscript.json", &web.to_string());
    project.put(
        "web/index.kscript",
        "export fn reply(text: string): bool => hostSend(text)\n",
    );
    project.put(
        "web.kscript",
        "import \"acme/web\" as web\nfn serve() {\n    web.reply(\"\")\n}\nserve()\n",
    );
    let manifest = json!({"schemaVersion": 1,
        "dependencies": {"acme/web": {"path": "web", "host": ["listen"]}}});
    project.put("kscript.json", &manifest.to_string());
    for words in [
        &["lock", "web.kscript"][..],
        &["build", "web.kscript", "--out", "app", "--native"],
    ] {
        let output = project.command(words, &[]).output().unwrap();
        assert!(output.status.success(), "{words:?}: {output:?}");
    }
}

// Writes down what it was told of the workers, and answers each frame with `v`.
const COUNTS: &str = r#"#!/bin/sh
echo "${KSCRIPT_SERVE_WORKERS:-unset}" >> told
while :; do
    size=$(dd bs=1 count=4 2>/dev/null | od -An -tu4 | tr -d ' ')
    [ -n "$size" ] || exit 0
    case "$(dd bs=1 count="$size" 2>/dev/null | tr -d '\000-\037')" in
    features) cat >/dev/null; exit 0 ;;
    esac
    printf '\011\000\000\000\000\000\000\000\001\000\000\000v'
done
"#;

#[test]
fn a_provider_is_told_how_many_workers_serve_and_only_by_the_host() {
    let answer = "let reply = web.ask()\n    \
        web.reply(\"HTTP/1.1 200 OK\\r\\nContent-Length: {reply.values.length}\\r\\nConnection: close\\r\\n\\r\\n1\")";
    for workers in ["1", "3"] {
        let (project, site) = Site::start(&format!("told{workers}"), COUNTS, answer, workers);
        let listening = site.until(|line| line.starts_with("LISTENING "));
        let address = listening.last().unwrap()["LISTENING ".len()..].to_owned();
        let mut stream = TcpStream::connect(&address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(25)))
            .unwrap();
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: local\r\n\r\n")
            .unwrap();
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        assert!(text.starts_with("HTTP/1.1 200 "), "{text}");
        let told = fs::read_to_string(project.0.join("told")).unwrap();
        assert!(told.lines().all(|line| line == workers), "{told}");
    }
    // A program that serves no site has no such number, whatever the shell says.
    let project = Project::new("told-none");
    project.put("provider", COUNTS);
    project.piped(&["run", "main.kscript"], &[("KSCRIPT_SERVE_WORKERS", "9")]);
    let told = fs::read_to_string(project.0.join("told")).unwrap();
    assert_eq!(told, "unset\n");
}

#[test]
fn a_site_that_starts_prints_what_its_provider_wants_said() {
    let (_project, site) = Site::start("start", SAYS, "web.reply(\"\")", "1");
    let said = site.until(|line| line.contains("minimum is 8"));
    assert!(
        said.iter().all(|line| !line.contains("PRINTED")),
        "{said:?}"
    );
}

#[test]
fn a_provider_that_gives_no_start_lines_is_named_in_the_log() {
    let (_project, site) = Site::start("ends", ENDS, "web.reply(\"\")", "1");
    site.until(|line| line.ends_with(" provider=provider"));
}

#[test]
fn a_site_serves_and_stops_while_its_provider_is_asked() {
    // As many workers as providers may run, each with one of its own.
    let answer = "let reply = web.ask()\n    \
        web.reply(\"HTTP/1.1 200 OK\\r\\nContent-Length: {reply.values.length}\\r\\nConnection: close\\r\\n\\r\\n1\")";
    let began = Instant::now();
    let (project, mut site) = Site::start("waits", SILENT_ON_FEATURES, answer, "32");
    let listening = site.until(|line| line.starts_with("LISTENING "));
    let address = listening.last().unwrap()["LISTENING ".len()..].to_owned();
    std::thread::scope(|scope| {
        let asking: Vec<_> = (0..32)
            .map(|_| {
                scope.spawn(|| {
                    let mut stream = TcpStream::connect(&address).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(25)))
                        .unwrap();
                    stream
                        .write_all(b"GET / HTTP/1.1\r\nHost: local\r\n\r\n")
                        .unwrap();
                    let mut text = String::new();
                    stream.read_to_string(&mut text).unwrap();
                    text
                })
            })
            .collect();
        for one in asking {
            let text = one.join().unwrap();
            assert!(text.starts_with("HTTP/1.1 200 "), "{text}");
        }
    });
    // One process beyond the workers' asked, once for the site.
    let asked = fs::read_to_string(project.0.join("asked")).unwrap();
    assert_eq!(asked.lines().count(), 1);
    // All of that happened before the host gave up asking.
    assert!(began.elapsed() < Duration::from_secs(30));
    assert_eq!(
        site.log
            .try_iter()
            .filter(|line| line.contains("provider="))
            .count(),
        0
    );
    let stopping = Instant::now();
    let id = site.child.id().to_string();
    assert!(Command::new("kill").arg(&id).status().unwrap().success());
    site.child.wait().unwrap();
    assert!(stopping.elapsed() < Duration::from_secs(10));
}

// Ignores what a stop sends and never looks at its input.
const STAYS: &str = "#!/bin/sh\ntrap '' HUP INT QUIT TERM\necho $$ > pid\nexec sleep 600\n";

#[test]
fn a_stopped_site_leaves_no_process_of_the_asked_provider() {
    let (project, mut site) = Site::start("stays", STAYS, "web.reply(\"\")", "1");
    let until = Instant::now() + Duration::from_secs(20);
    let pid = loop {
        let written = fs::read_to_string(project.0.join("pid")).unwrap_or_default();
        if written.ends_with('\n') {
            break written.trim().to_owned();
        }
        assert!(Instant::now() < until, "the provider was not asked");
        std::thread::sleep(Duration::from_millis(20));
    };
    let kill = |signal: &str, id: &str| {
        let mut command = Command::new("kill");
        command.args([signal, id]).stderr(Stdio::null());
        command.status().unwrap().success()
    };
    let stopping = Instant::now();
    assert!(kill("-TERM", &site.child.id().to_string()));
    site.child.wait().unwrap();
    // Long before the host would have given up asking.
    let until = Instant::now() + Duration::from_secs(5);
    let mut stays = kill("-0", &pid);
    while stays && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
        stays = kill("-0", &pid);
    }
    if stays {
        kill("-KILL", &pid);
    }
    assert!(!stays);
    assert!(stopping.elapsed() < Duration::from_secs(20));
}
