//! Test discovery is a developer tool. Discovery and the compiler use the same test suffix.
use crate::json::json;
use crate::{
    Result, codes, compiler, modules,
    runtime::Output,
    syntax::{E, Expr, S, Stmt},
};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

/// The most of what a failed case printed that its report keeps.
pub(crate) const PRINTED: usize = 64 * 1024;

/// The rights of a run that a test may get, in the words of `kscript run`.
/// None opens a listener or starts another program.
const GRANTS: [&str; 5] = ["--read", "--write", "--edit", "--read-env", "--service"];

/// What a person asked of `kscript test`.
pub(crate) struct Run<'a> {
    path: &'a Path,
    filter: Option<&'a str>,
    /// The rights every test file gets, as flags.
    grants: Vec<String>,
    /// Each test file gets fresh data for the service.
    temp_data: bool,
    /// Each test file gets the folders of the application, fresh.
    app_data: bool,
    locked: bool,
}

/// What became of one case, and what it printed until then.
struct Outcome {
    output: String,
    failure: Option<Value>,
    /// What the program of the project did, when the case asked it.
    requests: Vec<Value>,
}

impl From<Value> for Outcome {
    fn from(failure: Value) -> Self {
        Self {
            output: String::new(),
            failure: Some(failure),
            requests: Vec::new(),
        }
    }
}

/// Runs a program. `broken` tells more of one that does not compile.
fn execute(graph: &[modules::Module], broken: &mut dyn FnMut(Value) -> Value) -> Outcome {
    let code = match compiler::compile(graph) {
        Ok(code) => code,
        Err(error) => return broken(error).into(),
    };
    // No case sees what another one kept or set.
    crate::slots::clear();
    #[cfg(feature = "host")]
    crate::settings::clear();
    #[cfg(feature = "host")]
    crate::system::real_clock();
    crate::checked::thrown();
    let mut output = Output::held();
    let result = code.program.run_to(
        &mut output,
        #[cfg(feature = "debug")]
        None,
    );
    #[cfg(feature = "host")]
    crate::ahead::finish();
    let mut failure = result.err().map(|fault| code.report(fault));
    if let (Some(e), Some(thrown)) = (&mut failure, crate::checked::thrown())
        && e["code"] == "KS_THROW"
    {
        for (key, value) in [("expected", thrown.expected), ("actual", thrown.actual)] {
            if let Some(value) = value {
                e[key] = json!(value);
            }
        }
        if thrown.failure {
            e["help"] = json!("Fix the code, or what the test expects of it.");
        }
    }
    #[cfg(feature = "host")]
    let requests = {
        let (mut requests, broken) = crate::test_app::told();
        for request in &mut requests {
            if let Some(e) = request.get_mut("diagnostic") {
                rights(e);
            }
        }
        // Its own fault, and the line of the test that asked it.
        if let (Some(e), Some(mut app)) = (&mut failure, broken)
            && e["code"] == app["code"]
        {
            let asked = match e["callSite"].take() {
                Value::Null => json!({"file":e["file"],"start":e["start"],"end":e["end"]}),
                place => place,
            };
            if app["file"].is_null() {
                for key in ["file", "start", "end"] {
                    app[key] = asked[key].clone();
                }
            } else {
                app["callSite"] = asked;
            }
            *e = app;
        }
        requests
    };
    #[cfg(not(feature = "host"))]
    let requests = Vec::new();
    if let Some(e) = &mut failure {
        rights(e);
    }
    Outcome {
        output: output.text,
        failure,
        requests,
    }
}

/// Names the flags of this command, not those of `kscript run`.
fn rights(e: &mut Value) {
    if e["code"] == "KS_GRANT" {
        e["help"] = json!(
            "Give the right when you start the tests: --read DIR, --write DIR, --edit DIR, --read-env NAME, --app-data or --service FILE. A test gets no listener, connection or other program."
        );
    }
}

/// Starts a test file with the rights of the run, and nothing the file before
/// it left open.
fn grant(flags: &[String]) -> Result<()> {
    #[cfg(feature = "host")]
    crate::system::configure_test(flags).map_err(|code| json!({"code":code}))?;
    #[cfg(not(feature = "host"))]
    if !flags.is_empty() {
        return Err(crate::usage());
    }
    Ok(())
}

/// The end of a long text, which is nearest the failure, from the start of a
/// line if there is one.
pub(crate) fn end(text: &str, most: usize) -> &str {
    let from = text.len().saturating_sub(most);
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
        all.join(modules::Reached::of(graph)?);
        Ok(())
    };
    for file in Discovery::of(root)? {
        let test = modules::is_test_source(&file);
        let example = file.with_file_name(modules::EXAMPLE);
        // A project inside this one has a lock of its own, and need not be
        // installed.
        if !modules::in_project(root, if test { &file } else { &example })? {
            continue;
        }
        if test {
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
    run: &Run,
    give: impl FnOnce() -> Result<Vec<String>>,
    mut report: impl FnMut(&str, Outcome),
) -> Result<()> {
    let (filter, strict) = (run.filter, run.locked);
    if !modules::is_test_source(file) {
        // Text in a comment of the code never acts on this machine.
        grant(&[])?;
        return examples(file, filter, |name, start, source| {
            let mut outcome = modules::load_beside(file, source)
                .and_then(|graph| {
                    locked(&graph, strict, true)?;
                    Ok(execute(&graph, &mut |first| first))
                })
                .unwrap_or_else(Outcome::from);
            if let Some(e) = &mut outcome.failure {
                e["example"] = json!({"file":file,"start":start});
            }
            report(name, outcome);
            Ok(())
        });
    }
    let all = |first| modules::mistakes::program(first, file, true);
    let mut graph = modules::load(file, true).map_err(all)?;
    // Every case of a file fails for the same reason, so one lists it all.
    let mut told = false;
    let mut broken = |first| match std::mem::replace(&mut told, true) {
        true => first,
        false => all(first),
    };
    locked(&graph, strict, false)?;
    let grants = give()?;
    grant(&grants)?;
    #[cfg(feature = "host")]
    crate::test_app::offer(
        (!graph[0].project.library).then_some(&*graph[0].project.root),
        &grants,
        strict,
    );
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
                S::Import { .. } | S::Reexport { .. } | S::Type(_) | S::Constant { .. } | S::Fn(_)
            )
        }) {
            return Err(json!({"code":"KS_TEST_EMPTY"}));
        }
        if filter.is_none_or(|name| name == "script") {
            report("script", execute(&graph, &mut broken));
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
        let mut outcome = execute(&graph, &mut broken);
        graph[0].stmts.pop();
        // The call above is the runner's, not one of the test.
        let calls = outcome.failure.as_mut().and_then(|e| e.get_mut("calls"));
        if let Some(calls) = calls.and_then(Value::as_array_mut) {
            calls.retain(|c| c["function"] != "" || c["start"] != start || c["end"] != end);
        }
        report(&name, outcome);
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
        let mut lines = |text: &Value| {
            text.as_str()
                .unwrap_or_default()
                .lines()
                .try_for_each(|line| {
                    let words: Vec<_> = line.split('\t').map(clean).collect();
                    writeln!(out, "  | {}", words.join("\t"))
                })
        };
        lines(&case["output"])?;
        for request in case["requests"].as_array().into_iter().flatten() {
            lines(&request["request"])?;
            if request["outputTruncated"] == true {
                lines(&json!("…"))?;
            }
            lines(&request["output"])?;
            let failure = &request["diagnostic"];
            if let Some(code) = failure["code"].as_str() {
                let (file, line) = (&failure["file"], &failure["span"]["line"]);
                let file = file.as_str().unwrap_or_default();
                let name = Path::new(file).file_name().unwrap_or_default();
                lines(&json!(format!("{code} {}:{line}", name.to_string_lossy())))?;
            }
        }
        if case["diagnostics"].is_null() {
            writeln!(out, "{}", codes::render(&case["diagnostic"]))?;
        } else {
            writeln!(out, "{}", crate::terminal::mistakes(case))?;
        }
    }
    Ok(())
}

impl<'a> Run<'a> {
    /// `[PATH] [--filter NAME] [RIGHT]... [--locked]`, in this order.
    pub(crate) fn parse(args: &'a [String]) -> Result<Self> {
        let (args, locked) = match args {
            [rest @ .., last] if last == "--locked" => (rest, true),
            _ => (args, false),
        };
        let (path, args) = match args {
            [path, rest @ ..] if !path.starts_with("--") => (path.as_str(), rest),
            _ => (".", args),
        };
        let (filter, grants) = match args {
            [flag, name, rest @ ..] if flag == "--filter" && !name.is_empty() => {
                (Some(name.as_str()), rest)
            }
            _ => (None, args),
        };
        let mut run = Self {
            path: Path::new(path),
            filter,
            grants: Vec::new(),
            temp_data: false,
            app_data: false,
            locked,
        };
        let mut flags = grants.iter();
        while let Some(flag) = flags.next() {
            if flag == "--temp-data" && !run.temp_data {
                run.temp_data = true;
                continue;
            }
            if cfg!(feature = "host") && flag == "--app-data" && !run.app_data {
                run.app_data = true;
                continue;
            }
            let value = flags.next().filter(|value| {
                GRANTS.contains(&flag.as_str()) && !value.is_empty() && !value.starts_with('-')
            });
            let value = value.ok_or_else(crate::usage)?;
            run.grants.extend([flag.clone(), value.clone()]);
        }
        if run.temp_data && run.service().is_none() {
            let mut e = crate::usage();
            e["help"] = json!(
                "Name the service program too, as in --service /absolute/kscript-services --temp-data. Download it from https://github.com/orimovo/kscript-libraries/releases"
            );
            return Err(e);
        }
        Ok(run)
    }

    fn service(&self) -> Option<usize> {
        self.grants
            .iter()
            .step_by(2)
            .position(|flag| flag == "--service")
            .map(|pair| pair * 2 + 1)
    }

    /// The rights by kind. A variable is named, and its value never shown.
    fn given(&self) -> Value {
        let mut given = json!({});
        for pair in self.grants.chunks(2) {
            let kind = pair[0].trim_start_matches("--");
            if kind == "read-env" {
                if given["env"].is_null() {
                    given["env"] = json!([]);
                }
                given["env"].as_array_mut().unwrap().push(json!(pair[1]));
            } else {
                given[kind] = json!(pair[1]);
            }
        }
        if self.temp_data {
            given["tempData"] = json!(true);
        }
        if self.app_data {
            given["appData"] = json!(true);
        }
        given
    }

    pub(crate) fn start(&self, human: bool) -> Result<std::process::ExitCode> {
        // A folder that is not there stops the run, not every case of it.
        grant(&self.grants)?;
        run(self, human)
    }
}

fn run(asked: &Run, human: bool) -> Result<std::process::ExitCode> {
    let path = asked.path;
    let files = Discovery::of(path)?;
    if files.is_empty() {
        return Err(json!({"code":"KS_TEST_EMPTY","file":path}));
    }
    #[cfg(feature = "host")]
    let mut data = match asked.service().filter(|_| asked.temp_data) {
        None if !asked.app_data => None,
        at => Some(crate::test_data::Data::new(
            at.map(|at| asked.grants[at].as_str()),
        )?),
    };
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
                requests,
            } = outcome;
            let mut case = json!({"file":file,"name":name,"passed":failure.is_none()});
            match failure {
                None => passed += 1,
                Some(failure) => {
                    failed += 1;
                    let mut all = crate::report(failure);
                    case["diagnostic"] = all["diagnostics"][0].clone();
                    if all["diagnostics"]
                        .as_array()
                        .is_some_and(|all| all.len() > 1)
                    {
                        case["diagnostics"] = all["diagnostics"].take();
                    }
                    if !all["more"].is_null() {
                        case["more"] = all["more"].take();
                    }
                    let kept = end(&output, PRINTED);
                    if kept.len() < output.len() {
                        output = kept.to_owned();
                        case["outputTruncated"] = json!(true);
                    }
                    if !requests.is_empty() {
                        case["requests"] = json!(requests);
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
        let give = || {
            let mut grants = asked.grants.clone();
            #[cfg(feature = "host")]
            if let Some(data) = &mut data {
                if let (Some(program), Some(at)) = (data.next()?, asked.service()) {
                    program.clone_into(&mut grants[at]);
                }
                if asked.app_data {
                    grants.extend(["--app-data".to_owned(), data.apps()?]);
                }
            }
            Ok(grants)
        };
        if let Err(e) = suite(&file, asked, give, &mut report) {
            report("suite", e.into());
        }
        // Stops the programs of this file before their data goes.
        #[cfg(feature = "host")]
        {
            crate::test_app::withdraw();
            grant(&[])?;
            if let Some(data) = &data {
                data.clear();
            }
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
        let grants = if asked.grants.is_empty() && !asked.app_data {
            String::new()
        } else {
            format!(",\"grants\":{}", asked.given())
        };
        writeln!(out, "],\"passed\":{passed},\"failed\":{failed}{grants}}}}}").map_err(io)?;
    }
    out.flush().map_err(io)?;
    Ok(std::process::ExitCode::from(u8::from(failed > 0)))
}
