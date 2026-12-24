//! Test discovery is a developer tool. Discovery and the compiler use the same test suffix.
use crate::{
    Result, codes, compiler, modules,
    runtime::Output,
    syntax::{E, Expr, S, Stmt},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

/// The most of what a failed case printed that its report keeps.
const PRINTED: usize = 64 * 1024;

/// What became of one case, and what it printed until then.
struct Outcome {
    output: String,
    failure: Option<Value>,
}

impl From<Value> for Outcome {
    fn from(failure: Value) -> Self {
        Self {
            output: String::new(),
            failure: Some(failure),
        }
    }
}

fn execute(graph: &[modules::Module]) -> Outcome {
    let code = match compiler::compile(graph) {
        Ok(code) => code,
        Err(error) => return error.into(),
    };
    crate::slots::clear();
    let mut output = Output::held();
    let result = code.program.run_to(
        &mut output,
        #[cfg(feature = "debug")]
        None,
    );
    Outcome {
        output: output.text,
        failure: result.err().map(|fault| code.diagnostic(fault)),
    }
}

/// The end of a long text, which is nearest the failure, from the start of a
/// line if there is one.
fn end(text: &str) -> &str {
    let from = text.len().saturating_sub(PRINTED);
    if from == 0 {
        return text;
    }
    let from = text.ceil_char_boundary(from);
    let rest = &text[from..];
    match rest.find('\n') {
        Some(at) if at + 1 < rest.len() && text.as_bytes()[from - 1] != b'\n' => &rest[at + 1..],
        _ => rest,
    }
}

/// Walks the folders of a project. A package it declares has its own tests, so
/// they are left out unless the walk starts in that package.
#[derive(Default)]
struct Discovery {
    files: Vec<PathBuf>,
    entries: usize,
    packages: BTreeSet<PathBuf>,
}

impl Discovery {
    fn of(path: &Path) -> Result<Vec<PathBuf>> {
        let mut found = Self::default();
        // The links in the path a person gives are followed. No other is.
        let real = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let from = if real.is_dir() {
            Some(real.as_path())
        } else {
            real.parent()
        };
        if let Some(from) = from
            && let Some(root) = modules::project_root(from)?
        {
            found.packages.extend(modules::package_folders(root));
        }
        found.walk(path, &real, 0)?;
        found.files.sort();
        Ok(found.files)
    }

    fn walk(&mut self, path: &Path, real: &Path, depth: usize) -> Result<()> {
        let invalid = |_| json!({"code":"KS_TEST_PATH","file":path});
        self.entries += 1;
        if self.entries > 100_000 || depth > 32 || self.files.len() >= 4096 {
            return Err(json!({"code":"KS_TEST_LIMIT"}));
        }
        let meta = path.symlink_metadata().map_err(invalid)?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Ok(());
            }
        }
        if meta.is_dir() {
            if depth > 0 && self.packages.contains(real) {
                return Ok(());
            }
            if depth > 0 && modules::has_manifest(path)? {
                self.packages.extend(modules::package_folders(real));
            }
            for item in fs::read_dir(path).map_err(invalid)? {
                let entry = item.map_err(invalid)?;
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if !name.starts_with('.') && !matches!(name.as_ref(), "target" | "node_modules") {
                    self.walk(&entry.path(), &real.join(entry.file_name()), depth + 1)?;
                }
            }
        } else if meta.is_file()
            && (modules::is_test_source(path)
                || path.extension().is_some_and(|e| e == "kscript") && has_examples(path))
        {
            self.files.push(path.to_owned());
        }
        Ok(())
    }
}

fn has_examples(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.len() <= 1024 * 1024)
        && fs::read_to_string(path).is_ok_and(|text| text.contains("@example"))
}

// The name consumers import a package by: the last segment of the manifest
// name next to the file or one folder up, else the file's own name.
fn alias(file: &Path) -> String {
    let manifest = file
        .parent()
        .into_iter()
        .flat_map(|d| [d.join("kscript.json"), d.join("../kscript.json")])
        .find_map(|p| fs::read_to_string(p).ok())
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
    let name = manifest
        .as_ref()
        .and_then(|m| m["name"].as_str())
        .and_then(|n| n.rsplit('/').next())
        .map(str::to_owned)
        .or_else(|| file.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_default();
    name.chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect()
}

/// Each example of a file: its name, its offset there and a program that
/// imports the file as a consumer does.
fn examples(
    file: &Path,
    filter: Option<&str>,
    mut each: impl FnMut(&str, usize, &str) -> Result<()>,
) -> Result<()> {
    let source = fs::read_to_string(file).map_err(|_| json!({"code":"KS_INPUT"}))?;
    let alias = alias(file);
    let import = match modules::example_import(file) {
        Some(id) => format!("import \"{id}\" as {alias}\n"),
        None => format!(
            "import \"./{}\" as {alias}\n",
            file.file_name().unwrap_or_default().to_string_lossy()
        ),
    };
    for example in crate::doc::examples(&source)? {
        let name = match &example.title {
            Some(title) => format!("example:{}:{title}", example.name),
            None => format!("example:{}", example.name),
        };
        if filter.is_some_and(|selected| selected != name) {
            continue;
        }
        // A module is imported once, so a list in the example replaces ours.
        let path = import.split(" as ").next().unwrap_or(&import);
        let prelude = if example.body.contains(path)
            || example.body.contains(&format!("as {alias}\n"))
            || example.body.contains(&format!("as {alias} "))
        {
            ""
        } else {
            &import
        };
        let source = format!("{prelude}{}\n", example.body);
        each(&name, example.start, &source)?;
    }
    Ok(())
}

/// What the tests and examples of a project reach, for its lock.
pub(crate) fn reached(root: &Path) -> Result<modules::Reached> {
    let mut all = modules::Reached::default();
    let mut add = |graph: &[modules::Module]| {
        // A project inside this one has a lock of its own.
        if graph[0].project.root == root {
            all.join(modules::Reached::of(graph)?);
        }
        Ok(())
    };
    for file in Discovery::of(root)? {
        if modules::is_test_source(&file) {
            add(&modules::load(&file, true)?)?;
            continue;
        }
        examples(&file, None, |_, start, source| {
            let found = modules::load_beside(&file, source).and_then(|graph| add(&graph));
            found.map_err(|mut e| {
                e["example"] = json!({"file":file,"start":start});
                e
            })
        })?;
    }
    Ok(all)
}

/// Checks what a test or an example reaches against the project's lock.
fn locked(graph: &[modules::Module], locked: bool, example: bool) -> Result<()> {
    let mode = if locked {
        modules::Mode::Locked
    } else {
        modules::Mode::Refresh
    };
    // An example runs with no host access, so nothing demands a lock for it.
    let demand = if example {
        modules::Demand::Never
    } else if locked {
        modules::Demand::Always
    } else {
        modules::Demand::Rights
    };
    modules::verify(graph, true, mode, demand).map(|_| ())
}

fn suite(
    file: &Path,
    filter: Option<&str>,
    strict: bool,
    mut report: impl FnMut(&str, Outcome),
) -> Result<()> {
    if !modules::is_test_source(file) {
        return examples(file, filter, |name, start, source| {
            let mut outcome = modules::load_beside(file, source)
                .and_then(|graph| {
                    locked(&graph, strict, true)?;
                    Ok(execute(&graph))
                })
                .unwrap_or_else(Outcome::from);
            if let Some(e) = &mut outcome.failure {
                e["example"] = json!({"file":file,"start":start});
            }
            report(name, outcome);
            Ok(())
        });
    }
    let mut graph = modules::load(file, true)?;
    locked(&graph, strict, false)?;
    let mut cases = Vec::new();
    for stmt in &graph[0].stmts {
        if let S::Fn(f) = &stmt.kind
            && f.name
                .strip_prefix("test")
                .is_some_and(|s| s.starts_with(char::is_uppercase) || s.starts_with('_'))
        {
            if !f.params.is_empty() {
                return Err(json!({"code":"KS_TEST_ARGUMENT","case":f.name}));
            }
            cases.push((f.name.clone(), stmt.start, stmt.end));
        }
    }
    if cases.is_empty() {
        if !graph[0].stmts.iter().any(|s| {
            !matches!(
                s.kind,
                S::Import { .. } | S::Type(_) | S::Constant { .. } | S::Fn(_)
            )
        }) {
            return Err(json!({"code":"KS_TEST_EMPTY"}));
        }
        if filter.is_none_or(|name| name == "script") {
            report("script", execute(&graph));
        }
    }
    for (name, start, end) in cases {
        if filter.is_some_and(|selected| selected != name) {
            continue;
        }
        let target = Expr {
            kind: E::Name(name.clone()),
            start,
            end,
        };
        let call = Expr {
            kind: E::Call(Box::new(target), vec![]),
            start,
            end,
        };
        graph[0].stmts.push(Stmt {
            kind: S::Expr(call),
            start,
            end,
        });
        report(&name, execute(&graph));
        graph[0].stmts.pop();
    }
    Ok(())
}

/// One case for a person. Everything goes to the same stream, in order.
fn show(out: &mut impl Write, file: &Path, case: &Value) -> std::io::Result<()> {
    let clean = crate::terminal::clean;
    let failed = case["passed"] == false;
    writeln!(
        out,
        "{}  {}  {}",
        if failed { "FAIL" } else { "PASS" },
        clean(&file.to_string_lossy()),
        clean(case["name"].as_str().unwrap_or_default())
    )?;
    if failed {
        if case["outputTruncated"] == true {
            writeln!(out, "  | …")?;
        }
        for line in case["output"].as_str().unwrap_or_default().lines() {
            let words: Vec<_> = line.split('\t').map(clean).collect();
            writeln!(out, "  | {}", words.join("\t"))?;
        }
        writeln!(out, "{}", codes::render(&case["diagnostic"]))?;
    }
    Ok(())
}

pub(crate) fn run(
    human: bool,
    path: &Path,
    filter: Option<&str>,
    strict: bool,
) -> Result<std::process::ExitCode> {
    let files = Discovery::of(path)?;
    if files.is_empty() {
        return Err(json!({"code":"KS_TEST_EMPTY","file":path}));
    }
    let mut passed = 0;
    let mut failed = 0;
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let io = |_| json!({"code":"KS_OUTPUT"});
    if !human {
        write!(out, "{{\"schemaVersion\":1,\"result\":{{\"cases\":[").map_err(io)?;
    }
    let mut broken = false;
    for file in files {
        let mut report = |name: &str, outcome: Outcome| {
            if !human && passed + failed != 0 && write!(out, ",").is_err() {
                broken = true;
            }
            let Outcome {
                mut output,
                failure,
            } = outcome;
            let mut case = json!({"file":file,"name":name,"passed":failure.is_none()});
            match failure {
                None => passed += 1,
                Some(mut diagnostic) => {
                    failed += 1;
                    codes::enrich(&mut diagnostic);
                    case["diagnostic"] = diagnostic;
                    let kept = end(&output);
                    if kept.len() < output.len() {
                        output = kept.to_owned();
                        case["outputTruncated"] = json!(true);
                    }
                }
            }
            if !output.is_empty() {
                case["output"] = json!(output);
            }
            let written = if human {
                show(&mut out, file.strip_prefix(".").unwrap_or(&file), &case)
            } else {
                write!(out, "{case}")
            };
            broken |= written.is_err();
        };
        if let Err(e) = suite(&file, filter, strict, &mut report) {
            report("suite", e.into());
        }
        if broken {
            return Err(json!({"code":"KS_OUTPUT"}));
        }
    }
    if passed == 0 && failed == 0 {
        if human {
            writeln!(out, "No tests matched the filter.").map_err(io)?;
        } else {
            writeln!(
                out,
                "],\"passed\":0,\"failed\":0,\"error\":\"KS_TEST_EMPTY\"}}}}"
            )
            .map_err(io)?;
        }
        return Ok(std::process::ExitCode::FAILURE);
    }
    if human {
        writeln!(out, "\n{passed} passed, {failed} failed").map_err(io)?;
    } else {
        writeln!(out, "],\"passed\":{passed},\"failed\":{failed}}}}}").map_err(io)?;
    }
    out.flush().map_err(io)?;
    Ok(std::process::ExitCode::from(u8::from(failed > 0)))
}
