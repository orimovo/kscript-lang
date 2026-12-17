//! Test discovery is a developer tool. Discovery and the compiler use the same test suffix.
use crate::{
    Result, compiler, modules,
    syntax::{E, Expr, S, Stmt},
};
use serde_json::json;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

fn discover(path: &Path, depth: usize, budget: &mut usize, files: &mut Vec<PathBuf>) -> Result<()> {
    let invalid = |_| json!({"code":"KS_TEST_PATH","file":path});
    *budget = budget
        .checked_sub(1)
        .ok_or_else(|| json!({"code":"KS_TEST_LIMIT"}))?;
    if depth > 32 || files.len() >= 4096 {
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
        for item in fs::read_dir(path).map_err(invalid)? {
            let entry = item.map_err(invalid)?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with('.') && !matches!(name.as_ref(), "target" | "node_modules") {
                discover(&entry.path(), depth + 1, budget, files)?;
            }
        }
    } else if meta.is_file()
        && (modules::is_test_source(path)
            || path.extension().is_some_and(|e| e == "kscript") && has_examples(path))
    {
        files.push(path.to_owned());
    }
    Ok(())
}

fn has_examples(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.len() <= 4 * 1024 * 1024)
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

// A temporary sibling of the documented file, so relative and package
// imports resolve exactly as they do for a consumer. Removed on drop.
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn examples(
    file: &Path,
    filter: Option<&str>,
    mut report: impl FnMut(&str, Result<String>),
) -> Result<()> {
    let source = fs::read_to_string(file).map_err(|_| json!({"code":"KS_INPUT"}))?;
    let alias = alias(file);
    let import = format!(
        "import \"./{}\" as {alias}\n",
        file.file_name().unwrap_or_default().to_string_lossy()
    );
    for (n, example) in crate::doc::examples(&source).into_iter().enumerate() {
        let name = match &example.title {
            Some(title) => format!("example:{}:{title}", example.name),
            None => format!("example:{}", example.name),
        };
        if filter.is_some_and(|selected| selected != name) {
            continue;
        }
        let prelude = if example.body.contains(&format!("as {alias}\n"))
            || example.body.contains(&format!("as {alias} "))
        {
            ""
        } else {
            &import
        };
        let scratch = Scratch(
            file.with_file_name(format!(".example-{}-{n}.test.kscript", std::process::id())),
        );
        let outcome = fs::write(&scratch.0, format!("{prelude}{}\n", example.body))
            .map_err(|_| json!({"code":"KS_TEST_PATH","file":file}))
            .and_then(|()| {
                let graph = modules::load(&scratch.0, true)?;
                modules::lock(&graph, false, false)?;
                let code = compiler::compile(&graph)?;
                code.program.run().map_err(|fault| code.diagnostic(fault))
            })
            .map_err(|mut e| {
                e["example"] = json!({"file":file,"start":example.start});
                e
            });
        report(&name, outcome);
    }
    Ok(())
}

fn suite(
    file: &Path,
    filter: Option<&str>,
    mut report: impl FnMut(&str, Result<String>),
) -> Result<()> {
    if !modules::is_test_source(file) {
        return examples(file, filter, report);
    }
    let mut graph = modules::load(file, true)?;
    modules::lock(&graph, false, false)?;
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
    let run = |graph: &[modules::Module]| {
        let code = compiler::compile(graph)?;
        code.program.run().map_err(|fault| code.diagnostic(fault))
    };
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
            report("script", run(&graph));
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
        report(&name, run(&graph));
        graph[0].stmts.pop();
    }
    Ok(())
}

pub(crate) fn run(
    human: bool,
    path: &Path,
    filter: Option<&str>,
) -> Result<std::process::ExitCode> {
    let mut files = Vec::new();
    discover(path, 0, &mut 100_000, &mut files)?;
    files.sort();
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
        let mut report = |name: &str, result: Result<String>| {
            if !human && passed + failed != 0 && write!(out, ",").is_err() {
                broken = true;
            }
            let mut case = json!({"file":file,"name":name,"passed":result.is_ok()});
            match result {
                Ok(s) => {
                    passed += 1;
                    if !s.is_empty() {
                        case["output"] = json!(s);
                    }
                }
                Err(e) => {
                    failed += 1;
                    case["diagnostic"] = e;
                }
            }
            if human {
                let status = if case["passed"] == true {
                    "PASS"
                } else {
                    "FAIL"
                };
                if writeln!(
                    out,
                    "{status}  {}  {}",
                    crate::terminal::clean(&file.to_string_lossy()),
                    crate::terminal::clean(name)
                )
                .is_err()
                {
                    broken = true
                }
                if status == "FAIL" {
                    crate::terminal::diagnostic(&case["diagnostic"]);
                }
            } else if write!(out, "{case}").is_err() {
                broken = true;
            }
        };
        if let Err(e) = suite(&file, filter, &mut report) {
            report("suite", Err(e));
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
