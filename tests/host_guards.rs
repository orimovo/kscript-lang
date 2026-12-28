//! What the host keeps from programs it starts and from files it does not own:
//! a provider's environment, a half-written file, and folders behind a link. The VM
//! and every standalone backend this CLI can produce give the same answer.
#![cfg(feature = "host")]
use serde_json::{Value, json};
use std::{
    env::consts::EXE_SUFFIX,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    /// An application whose library may do what `grants` name.
    fn new(label: &str, grants: &[&str], library: &str, main: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-guards-{}-{label}", std::process::id()));
        // On Windows the canonical form starts with `\\?\`, which `cmd` cannot take.
        let root = match root.to_str().and_then(|path| path.strip_prefix(r"\\?\")) {
            Some(plain) => PathBuf::from(plain),
            None => root,
        };
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("lib")).unwrap();
        fs::create_dir(root.join("data")).unwrap();
        let project = Self(root);
        project.write(
            "lib/kscript.json",
            r#"{"schemaVersion":1,"name":"acme/lib","kind":"library","version":"1.0.0",
            "exports":{".":"index.kscript"},"capabilities":[],"dependencies":{}}"#,
        );
        let manifest = json!({"schemaVersion":1,"dependencies":{
            "acme/lib":{"path":"lib","host":grants}}});
        project.write("kscript.json", &manifest.to_string());
        project.write("lib/index.kscript", library);
        project.write(
            "main.kscript",
            &format!("import \"acme/lib\" as lib\n{main}"),
        );
        project
    }

    fn write(&self, file: &str, contents: &str) {
        fs::write(self.0.join(file), contents).unwrap();
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command.current_dir(&self.0).env_remove("KSCRIPT_ENV");
        command
    }

    /// A provider of the application's own, built from its source.
    fn provider(&self, source: &str) -> String {
        self.write("provider.rs", source);
        let provider = self.0.join(format!("provider{EXE_SUFFIX}"));
        let built = Command::new("rustc")
            .current_dir(&self.0)
            .args(["--edition=2024", "provider.rs", "-o"])
            .arg(&provider)
            .output()
            .unwrap();
        assert!(built.status.success(), "{built:?}");
        provider.to_str().unwrap().to_owned()
    }

    fn cli(&self, args: &[&str]) -> Output {
        let output = self
            .command(env!("CARGO_BIN_EXE_kscript"))
            .args(args)
            .output()
            .unwrap();
        crate::support::ended(args, &output);
        output
    }

    /// How to start the application on each backend: a program and its first
    /// arguments.
    fn programs(&self) -> Vec<Vec<String>> {
        let locked = self.cli(&["lock", "main.kscript"]);
        assert!(locked.status.success(), "{locked:?}");
        let vm = [env!("CARGO_BIN_EXE_kscript"), "run", "main.kscript"];
        let mut all = vec![vm.map(str::to_owned).to_vec()];
        let modes = ["--native", "--fast"];
        let count = if cfg!(feature = "fast-build") { 2 } else { 1 };
        for mode in &modes[..count] {
            let app = self.0.join(format!("app{mode}{EXE_SUFFIX}"));
            let app = app.to_str().unwrap().to_owned();
            let built = self.cli(&["build", "main.kscript", "--out", &app, mode]);
            assert!(built.status.success(), "{mode}: {built:?}");
            all.push(vec![app]);
        }
        all
    }

    fn start(&self, program: &[String], flags: &[&str]) -> Output {
        self.command(&program[0])
            .args(&program[1..])
            .args(flags)
            .output()
            .unwrap()
    }
}

/// The printed text, or the code of the failure. `kscript` answers in JSON, a
/// built program as itself.
fn outcome(output: &Output) -> Result<String, String> {
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
    if output.status.success() {
        let text = match reply["result"]["output"].as_str() {
            Some(text) => text.to_owned(),
            None => String::from_utf8(output.stdout.clone()).unwrap(),
        };
        return Ok(text.trim_end().to_owned());
    }
    assert!(matches!(output.status.code(), Some(1 | 3)), "{output:?}");
    let printed = String::from_utf8_lossy(&output.stderr);
    let code = reply["diagnostics"][0]["code"].as_str();
    let code = code.or_else(|| printed.split_whitespace().next());
    Err(code.unwrap_or_default().to_owned())
}

// The provider holds the database, not the secrets of the server around it.
// Without a shell in between, so that nothing but the host can add a name.
#[test]
fn a_provider_gets_no_variable_of_its_callers() {
    let project = Project::new(
        "provider",
        &["service"],
        "export fn ask(fields: list<string>): any => hostService(fields)\n",
        "echo lib.ask([\"names\"]).values->join(\" \")\n",
    );
    let path = project.provider(
        r#"
use std::{env, io::{Read, Write}};
fn main() {
    let (mut input, mut size) = (std::io::stdin(), [0; 4]);
    while input.read_exact(&mut size).is_ok() {
        input.read_exact(&mut vec![0; u32::from_le_bytes(size) as usize]).unwrap();
        let mut reply = vec![0; 4];
        for (name, _) in env::vars_os() {
            let name = name.into_string().unwrap();
            reply.extend((name.len() as u32).to_le_bytes());
            reply.extend(name.as_bytes());
        }
        let mut output = std::io::stdout();
        output.write_all(&(reply.len() as u32).to_le_bytes()).unwrap();
        output.write_all(&reply).unwrap();
        output.flush().unwrap();
    }
}
"#,
    );
    for program in project.programs() {
        let output = project
            .command(&program[0])
            .args(&program[1..])
            .args(["--service", &path])
            .env("KSCRIPT_TEST_SECRET", "private")
            .output()
            .unwrap();
        // The one name tells a provider what its standard input carries.
        let names = outcome(&output);
        assert_eq!(names.as_deref(), Ok("KSCRIPT_STDIN"), "{program:?}");
    }
}

// The system refuses more bytes than the limit of the process allows, as a
// full disk would. What was written is taken away, so the name stays free.
#[cfg(unix)]
#[test]
fn a_half_written_file_is_removed() {
    let project = Project::new(
        "partial",
        &["write"],
        "export fn save(name: string, text: string): bool => hostWrite(name, text)\n",
        "echo lib.save(\"report.txt\", \"0123456789abcdef\"->repeat(8192))\n",
    );
    let report = project.0.join("data/report.txt");
    for program in project.programs() {
        let limited = project
            .command("/bin/sh")
            .args(["-c", "trap '' XFSZ; ulimit -f 16; exec \"$@\"", "sh"])
            .args(&program)
            .args(["--write", "data"])
            .output()
            .unwrap();
        assert_eq!(outcome(&limited), Err("KS_IO".into()), "{limited:?}");
        assert!(!report.exists(), "{program:?}");
        let output = project.start(&program, &["--write", "data"]);
        assert_eq!(outcome(&output).as_deref(), Ok("true"), "{program:?}");
        assert_eq!(fs::metadata(&report).unwrap().len(), 16 * 8192);
        fs::remove_file(&report).unwrap();
    }
}

/// A second way into a folder. On Windows a junction, which anyone can make.
fn link(link: &Path, target: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let mut make = Command::new("cmd");
        make.args(["/d", "/c", "mklink", "/J"]).args([link, target]);
        let made = make.output().unwrap();
        assert!(made.status.success(), "{made:?}");
    }
    assert!(link.join("note.txt").exists(), "{link:?}");
}

#[test]
fn a_linked_folder_does_not_lead_out_of_a_granted_one() {
    let project = Project::new(
        "link",
        &["read", "write"],
        "export fn text(name: string): string => hostRead(name)\n\
         export fn save(name: string, text: string): bool => hostWrite(name, text)\n",
        "let mode = lib.text(\"mode.txt\")\n\
         if mode == \"read\" { echo lib.text(\"away/note.txt\") }\n\
         if mode == \"write\" { echo lib.save(\"away/new.txt\", \"x\") }\n\
         if mode == \"beside\" { echo lib.text(\"note.txt\") }\n",
    );
    let outside = project.0.join("outside");
    fs::create_dir(&outside).unwrap();
    for file in ["note.txt", "mode.txt"] {
        project.write(&format!("outside/{file}"), "beside");
    }
    project.write("data/note.txt", "inside");
    link(&project.0.join("data").join("away"), &outside);
    let denied = Err("KS_GRANT".to_owned());
    for program in project.programs() {
        for (mode, expected) in [
            ("read", denied.clone()),
            ("write", denied.clone()),
            ("beside", Ok("inside".into())),
        ] {
            project.write("data/mode.txt", mode);
            let output = project.start(&program, &["--read", "data", "--write", "data"]);
            assert_eq!(outcome(&output), expected, "{mode} {program:?}");
        }
        assert!(!outside.join("new.txt").exists(), "{program:?}");
        // Nor can the link itself be granted.
        let output = project.start(&program, &["--read", "data/away"]);
        assert_eq!(outcome(&output), denied, "{program:?}");
    }
}

#[test]
fn a_linked_folder_does_not_lead_an_import_out_of_the_application() {
    let project = Project::new("import", &[], "export fn one(): int => 1\n", "echo 1\n");
    // Beside the application, with what a module and a package need.
    let outside = Project::new("outside", &[], "", "");
    let source = "export fn name(): string => \"outside\"\n";
    outside.write("lib/index.kscript", source);
    outside.write("lib/note.txt", "");
    let folder = project.0.join("away");
    link(&folder, &outside.0.join("lib"));
    let own = "import \"./away/index.kscript\" as away\necho away.name()\n";
    let package = "import \"acme/lib\" as away\necho away.name()\n";
    // A package's folder is not the application's own, so the first case has
    // no manifest in there: only the link is in its way.
    let inside = outside.0.join("lib/kscript.json");
    let named = fs::read(&inside).unwrap();
    fs::remove_file(&inside).unwrap();
    for (main, dependencies) in [(own, "{}"), (package, r#"{"acme/lib":{"path":"away"}}"#)] {
        project.write("main.kscript", main);
        let manifest = format!(r#"{{"schemaVersion":1,"dependencies":{dependencies}}}"#);
        project.write("kscript.json", &manifest);
        if main == package {
            fs::write(&inside, &named).unwrap();
        }
        for args in [
            &["check", "main.kscript"][..],
            &["run", "main.kscript"],
            &["build", "main.kscript", "--out", "app.exe"],
        ] {
            let refused = outcome(&project.cli(args));
            assert_eq!(refused, Err("KS_IMPORT_PATH".into()), "{args:?} {main}");
        }
    }
    // The same files in a folder of its own are fine.
    #[cfg(unix)]
    fs::remove_file(&folder).unwrap();
    #[cfg(windows)]
    fs::remove_dir(&folder).unwrap();
    fs::create_dir(&folder).unwrap();
    for file in ["index.kscript", "kscript.json"] {
        fs::copy(outside.0.join("lib").join(file), folder.join(file)).unwrap();
    }
    let output = project.cli(&["run", "main.kscript"]);
    assert_eq!(outcome(&output).as_deref(), Ok("outside"));
}

// A folder is granted by its drive. The same folder spelled as a device or as
// a share is another path to the system, which no one reviewed.
#[cfg(windows)]
#[test]
fn a_folder_is_granted_by_its_drive_only() {
    let project = Project::new(
        "spelling",
        &["read"],
        "export fn text(name: string): string => hostRead(name)\n",
        "echo lib.text(\"note.txt\")\n",
    );
    project.write("data/note.txt", "inside");
    let data = project.0.join("data");
    let plain = data.to_str().unwrap();
    let (drive, rest) = plain.split_once(':').unwrap();
    let device = format!(r"\\.\{plain}");
    let share = format!(r"\\localhost\{drive}${rest}");
    for program in project.programs() {
        let read = |folder: &str| outcome(&project.start(&program, &["--read", folder]));
        assert_eq!(read(plain), Ok("inside".into()), "{program:?}");
        for other in [&device, &share] {
            assert_eq!(read(other), Err("KS_GRANT".into()), "{other} {program:?}");
        }
    }
}
