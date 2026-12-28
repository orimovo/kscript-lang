//! A small project that a test checks, runs and builds. The VM and the built
//! program must print the same.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

pub struct Program(pub PathBuf);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Program {
    pub fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ks-program-{}-{next}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir(&dir).unwrap();
        Self(dir).file("main.kscript", source)
    }

    pub fn file(self, name: &str, source: &str) -> Self {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
        self
    }

    /// What a command in the folder of the project answers.
    #[allow(dead_code)]
    pub fn run(&self, args: &[&str]) -> Value {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
        let output = command.current_dir(&self.0).args(args).output().unwrap();
        serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"))
    }

    pub fn invoke(&self, command: &str, args: &[&str], status: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(command)
            .arg(self.0.join("main.kscript"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let mut json: Value = serde_json::from_slice(&output.stdout).unwrap();
        match status {
            0 => json["result"].take(),
            _ => json["diagnostics"][0].take(),
        }
    }

    pub fn native(&self) -> Output {
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        Command::new(binary).output().unwrap()
    }

    /// Both print `expected`.
    pub fn prints(&self, expected: &str) {
        self.invoke("check", &[], 0);
        assert_eq!(self.invoke("run", &[], 0)["output"], expected);
        let native = self.native();
        assert_eq!(native.status.code(), Some(0), "{native:?}");
        assert_eq!(native.stdout, format!("{expected}\n").as_bytes());
    }

    /// Both stop with `code`.
    pub fn stops(&self, code: &str) -> (Value, Output) {
        self.invoke("check", &[], 0);
        let failed = self.invoke("run", &[], 3);
        assert_eq!(failed["code"], code, "{failed}");
        let native = self.native();
        let stderr = String::from_utf8(native.stderr.clone()).unwrap();
        assert_eq!(stderr.split_whitespace().next(), Some(code), "{stderr}");
        (failed, native)
    }
}

/// In unoptimised archive tests, share the native link, never the process.
/// Each fixture supplies a common header and optional one-line declarations.
/// Main, local builds and optimised runs keep the original standalone sources.
pub fn native_probes(header: &str, cases: &[String], flags: &[&str]) -> Option<Vec<Output>> {
    if !super::batch_native() || std::env::var("KSCRIPT_TEST_BATCH_PROBES").as_deref() != Ok("1") {
        return None;
    }
    let mut imports = String::new();
    let mut calls = String::new();
    let mut project = Program::new("");
    for (i, case) in cases.iter().enumerate() {
        // Separate modules keep repeated function and type names private.
        let (decls, body): (Vec<_>, Vec<_>) = case.lines().partition(|line| {
            ["struct ", "type ", "enum ", "fn "]
                .iter()
                .any(|prefix| line.starts_with(prefix))
        });
        let module = format!(
            "{header}{}\nexport fn probe() {{\n{}\n}}\n",
            decls.join("\n"),
            body.join("\n")
        );
        project = project.file(&format!("case{i}.kscript"), &module);
        imports += &format!("import './case{i}.kscript' as c{i}\n");
        calls += &format!("if pick == {i} {{ c{i}.probe() }}\n");
    }
    let project = project.file(
        "main.kscript",
        &format!("{imports}fn main(pick: int) {{\n{calls}}}\n"),
    );
    let app = project.0.join("probe.exe");
    project.invoke("build", &["--out", app.to_str().unwrap(), "--native"], 0);
    let run = |i: usize| {
        Command::new(&app)
            .args(flags)
            .arg(i.to_string())
            .output()
            .unwrap()
    };
    // Loading the combined program must itself fit the same budget.
    let control = run(cases.len());
    assert!(control.status.success(), "{control:?}");
    Some((0..cases.len()).map(run).collect())
}

/// Check every original script on the VM and compare each native failure.
pub fn failure_probes(header: &str, cases: &[String], flags: &[&str], code: &str) {
    let batch = native_probes(header, cases, flags);
    for (i, case) in cases.iter().enumerate() {
        let source = format!("{header}{case}");
        let app = Program::new(&source);
        app.invoke("check", &[], 0);
        assert_eq!(app.invoke("run", flags, 3)["code"], code, "{source}");
        let native = match &batch {
            Some(results) => &results[i],
            None => {
                let binary = app.0.join("app.exe");
                app.invoke("build", &["--out", binary.to_str().unwrap()], 0);
                &Command::new(binary).args(flags).output().unwrap()
            }
        };
        assert_eq!(native.status.code(), Some(3), "{source}: {native:?}");
        let stderr = std::str::from_utf8(&native.stderr).unwrap();
        assert_eq!(
            stderr.split_whitespace().next(),
            Some(code),
            "{source}: {stderr}"
        );
    }
}

/// How a built program begins to say what the VM said as `error`.
#[allow(dead_code)]
pub fn stood(error: &Value) -> String {
    let file = error["file"].as_str().unwrap().rsplit(['/', '\\']).next();
    let (code, at) = (error["code"].as_str().unwrap(), &error["span"]);
    format!("{code} {}:{}:{}", file.unwrap(), at["line"], at["column"])
}

/// The code in the line that a service writes for a request that failed.
#[allow(dead_code)]
pub fn logged(line: &str) -> String {
    let read: Value = serde_json::from_str(line).unwrap_or_else(|_| panic!("{line}"));
    assert_eq!(
        (&read["level"], &read["logger"]),
        (&"error".into(), &"http".into())
    );
    read["error"].as_str().unwrap().to_owned()
}

/// `check` reports `code` at the last `offending` text of `source`.
pub fn rejects(source: &str, code: &str, offending: &str) {
    let program = Program::new(source);
    let found = program.invoke("check", &[], 1);
    assert_eq!(found["code"], code, "{source}\n{found}");
    let start = source.rfind(offending).unwrap();
    assert_eq!(found["start"], start, "{source}\n{found}");
    assert_eq!(found["end"], start + offending.len(), "{source}\n{found}");
}

/// Runs the first example below `heading` of a chapter, in the VM and as a
/// built program. Its comments after an `echo`, or on a line of their own,
/// say what it prints.
pub fn documented(chapter: &str, heading: &str) {
    let text = fs::read_to_string(format!("docs/{chapter}")).unwrap();
    let text = text.replace("\r\n", "\n");
    let (_, text) = text.split_once(&format!("\n{heading}\n")).unwrap();
    let (_, text) = text.split_once("```kscript\n").unwrap();
    let (source, _) = text.split_once("\n```").unwrap();
    let printed = |line: &str| {
        let (code, said) = line.rsplit_once("// ")?;
        let code = code.trim();
        (code.is_empty() || code.starts_with("echo ")).then(|| said.to_owned())
    };
    let printed: Vec<String> = source.lines().filter_map(printed).collect();
    Program::new(source).prints(&printed.join("\n"));
}
