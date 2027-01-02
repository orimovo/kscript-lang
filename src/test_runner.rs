//! Test discovery is a developer tool. Discovery and the compiler use the same test suffix.
#[cfg(feature = "host")]
pub(crate) mod calls;
pub(crate) mod guard;
mod history;
#[cfg(feature = "host")]
mod peer;
mod permit;
mod report;
mod select;
#[cfg(feature = "host")]
mod servers;
mod spawn;

use crate::json::json;
use crate::{
    Result, compiler, modules,
    runtime::Output,
    syntax::{Arg, E, Expr, S, Stmt},
};
use select::{Filter, Mark};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, atomic},
};

/// The most of what a failed case printed that its report keeps.
pub(crate) const PRINTED: usize = 64 * 1024;

/// The rights of a run that a test may get, in the words of `kscript run`.
const GRANTS: [&str; 8] = [
    "--read",
    "--write",
    "--edit",
    "--read-env",
    "--service",
    "--exec",
    "--listen",
    "--connect",
];
/// Those that start a program or open a connection. A test of a library gets
/// none of them.
const OUTSIDE: [&str; 3] = ["--exec", "--listen", "--connect"];

/// What a person asked of `kscript test`.
pub(crate) struct Run<'a> {
    paths: Vec<&'a str>,
    filter: Option<&'a str>,
    /// The rights every test file gets, as flags.
    grants: Vec<String>,
    /// Each test file gets fresh data for the service.
    temp_data: bool,
    /// Each test file gets the folders of the application, fresh.
    app_data: bool,
    computer: bool,
    /// A program that a test starts may download.
    downloads: bool,
    /// Takes the rights that `tests.json` of the project asks for.
    permit: bool,
    locked: bool,
    /// Only what failed the last time it ran.
    failed: bool,
    /// Only the files whose code changed since their last whole run.
    changed: bool,
    watch: bool,
    parallel: bool,
    /// The named set of `test` in `kscript.json`.
    set: Option<&'a str>,
    /// The file for a JUnit report.
    junit: Option<&'a str>,
    /// As it was typed, for `--watch`.
    args: &'a [String],
}

/// Which cases of one file the run takes.
struct Pick<'a> {
    filter: Filter<'a>,
    /// Some test is marked `@only`, so no other one runs.
    only: bool,
    /// The names that `--failed` runs again.
    again: Option<BTreeSet<String>>,
}

impl Pick<'_> {
    fn again(&self, name: &str) -> bool {
        self.again.as_ref().is_none_or(|failed| {
            // A table that failed before its rows were made takes all of them.
            let table = name.split('[').next().unwrap_or(name);
            failed.contains(name) || failed.contains(table) || failed.contains("suite")
        })
    }

    fn takes(&self, name: &str, about: Option<&str>, marked: bool) -> bool {
        (marked || !self.only) && self.filter.takes(name, about) && self.again(name)
    }

    fn whole(&self) -> bool {
        !self.only && self.filter.text.is_none() && self.again.is_none()
    }
}

/// What became of one case, and what it printed until then.
struct Outcome {
    output: String,
    failure: Option<Value>,
    /// What the program of the project did, when the case asked it.
    requests: Vec<Value>,
    /// Why `test.skip` left it out.
    skipped: Option<String>,
    /// The names of the rows of an `@cases` table.
    rows: Option<Vec<Option<String>>>,
    /// How long it ran, without the time to compile it.
    took: std::time::Duration,
}

impl From<Value> for Outcome {
    fn from(failure: Value) -> Self {
        Self {
            output: String::new(),
            failure: Some(failure),
            requests: Vec::new(),
            skipped: None,
            rows: None,
            took: std::time::Duration::ZERO,
        }
    }
}

/// How kscript/orm begins when the database has no table for a model.
#[cfg(feature = "host")]
const NO_TABLE: &str = "The table of the model is not in the database";
#[cfg(feature = "host")]
const FRESH: &str = "Each case starts with empty data. If this one counted on an earlier case, migrate in it, or share the data with \"data\": \"file\".";

/// What `kscript.json` says under `test`, once the run has read it.
static SETTINGS: std::sync::OnceLock<modules::TestSettings> = std::sync::OnceLock::new();

fn settings() -> &'static modules::TestSettings {
    SETTINGS.get_or_init(Default::default)
}

/// Reads them from the project of `path`, with those of the named set in their
/// place. A file that does not read, or says it wrongly, is told when the
/// project is loaded.
fn read_settings(path: &str, set: Option<&str>) -> Result<()> {
    let unknown = || {
        let name = set.unwrap_or_default();
        let message = format!("kscript.json has no test set {name}");
        crate::diagnostic("KS_TEST_SET", &message)
    };
    let Ok((Some(root), _)) = project(path) else {
        return set.map_or(Ok(()), |_| Err(unknown()));
    };
    let file = root.join("kscript.json");
    let small = std::fs::metadata(&file).is_ok_and(|m| m.is_file() && m.len() <= 65_536);
    let text = small.then(|| std::fs::read_to_string(file).ok()).flatten();
    let data = text.and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let Some(mut test) = data.and_then(|mut data| data.get_mut("test").map(Value::take)) else {
        return set.map_or(Ok(()), |_| Err(unknown()));
    };
    // The whole of it has to be right, also the sets that are not run.
    if modules::test_settings(&test).is_none() {
        return Ok(());
    }
    if let Some(name) = set {
        let own = test["sets"].get(name).cloned().ok_or_else(unknown)?;
        // A set never reaches out of the project, also not through a link.
        let real = root.canonicalize().map_err(|_| unknown())?;
        for path in own["paths"].as_array().into_iter().flatten() {
            let path = path.as_str().unwrap_or_default();
            let inside = root.join(path).canonicalize();
            if !inside.is_ok_and(|found| found.starts_with(&real)) {
                return Err(json!({"code":"KS_TEST_PATH","file":path}));
            }
        }
        for (key, value) in own.as_object().into_iter().flatten() {
            test[key] = value.clone();
        }
    }
    if let Some(found) = modules::test_settings(&test) {
        let _ = SETTINGS.set(found);
    }
    Ok(())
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
    calls::next_case();
    #[cfg(all(feature = "testing", feature = "host"))]
    crate::system::new_scratch();
    #[cfg(all(feature = "testing", feature = "host"))]
    crate::runtime::replaced::start(&code.replaceable(), code.wraps());
    #[cfg(feature = "host")]
    crate::settings::clear();
    #[cfg(feature = "host")]
    {
        crate::system::real_clock();
        crate::log::kept::clear();
    }
    crate::checked::thrown();
    // Read before the limit is set, so a test that reached it never counts as
    // shorter than it.
    let limited = std::time::Instant::now();
    #[cfg(all(feature = "testing", feature = "host"))]
    let before = settings().timeout.map(crate::system::within);
    #[cfg(feature = "host")]
    if let Some(entry) = graph.first() {
        crate::system::script_at(&entry.path);
    }
    let mut output = Output::held();
    let started = std::time::Instant::now();
    let result = code.program.run_to(
        &mut output,
        #[cfg(feature = "debug")]
        None,
    );
    #[cfg(feature = "host")]
    crate::ahead::finish();
    let took = started.elapsed();
    #[cfg(all(feature = "testing", feature = "host"))]
    if let Some(before) = before {
        crate::system::until(before);
    }
    let mut failure = result.err().map(|fault| code.report(fault));
    // It is the test's own limit that ended it, not one of the whole run.
    if let (Some(e), Some(time)) = (&mut failure, settings().timeout)
        && e["code"] == "KS_TIMEOUT"
        && limited.elapsed() >= time
    {
        e["message"] = json!("This test took longer than test.timeout in kscript.json");
        e["help"] = json!("Make it faster, or raise test.timeout.");
    }
    let (mut skipped, mut rows) = (None, None);
    if let (Some(e), Some(thrown)) = (&mut failure, crate::checked::thrown())
        && e["code"] == "KS_THROW"
    {
        skipped = thrown.skipped;
        rows = thrown.rows;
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
        requests.extend(calls::missed());
        requests
    };
    #[cfg(not(feature = "host"))]
    let requests = Vec::new();
    if let Some(e) = &mut failure {
        rights(e);
    }
    // A skipped case did what its author asked.
    if skipped.is_some() {
        failure = None;
    }
    Outcome {
        took,
        output: output.text,
        failure,
        requests,
        skipped,
        rows,
    }
}

/// Names the flags of this command, not those of `kscript run`.
fn rights(e: &mut Value) {
    if e["code"] == "KS_GRANT" {
        e["help"] = json!(
            "Give the right when you start the tests: --read DIR, --write DIR, --edit DIR, --read-env NAME, --app-data, --service FILE, --exec NAME=FILE, --listen 127.0.0.1:PORT or --connect IP:PORT. A test of a library gets no program, listener or connection."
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

/// The rights, and `--read` of the project's own folder where the run names no
/// folder to read: that of the library, for a test of a library. Without a
/// kscript.json there is no project to say what its own files are. The folder
/// that was added is given too: its hidden files stay out.
#[cfg(feature = "host")]
fn with_own_files(grants: &[String], project: &modules::Project) -> (Vec<String>, Option<PathBuf>) {
    let mut grants = grants.to_vec();
    let given = grants
        .chunks_exact(2)
        .any(|pair| pair[0] == "--read" && crate::system::named_flag(&pair[1]).0.is_none());
    let folder = project.folder.as_ref().unwrap_or(&project.root);
    if !given
        && modules::has_manifest(folder).unwrap_or(false)
        && let Ok(real) = folder.canonicalize()
        && let Some(folder) = real.to_str()
    {
        // First: what stands last is read as the folder of `--app-data`.
        grants.splice(0..0, ["--read".to_owned(), folder.to_owned()]);
        return (grants, Some(real));
    }
    (grants, None)
}

/// Whether a project around the file is a library: one between it and the path
/// that was given, or the folder that the run started in.
fn under_library(file: &Path, given: &[&str]) -> bool {
    let real = |path: &Path| path.canonicalize().ok();
    let Some(folder) = real(file).and_then(|file| file.parent().map(Path::to_owned)) else {
        return true;
    };
    let tops = given.iter().map(Path::new).chain([Path::new(".")]);
    let top = tops
        .filter_map(real)
        .filter(|top| folder.starts_with(top))
        .map(|top| top.components().count())
        .min();
    let top = top.unwrap_or_else(|| folder.components().count());
    folder
        .ancestors()
        .take_while(|at| at.components().count() >= top)
        .any(calls::is_library)
}

/// The rights without these flags and their values.
fn without(grants: &[String], flags: &[&str]) -> Vec<String> {
    grants
        .chunks(2)
        .filter(|pair| !flags.contains(&pair[0].as_str()))
        .flatten()
        .cloned()
        .collect()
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
fn examples(file: &Path, mut each: impl FnMut(&str, usize, &str) -> Result<()>) -> Result<()> {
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
        examples(&file, |_, start, source| {
            let found = modules::load_beside(&file, source).and_then(|graph| add(&graph));
            found.map_err(|mut e| {
                e["example"] = json!({"file":file,"start":start});
                e
            })
        })?;
    }
    Ok(all)
}

/// The test files of the project.
#[cfg(feature = "ide")]
pub(crate) fn test_files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Discovery::of(root)?;
    found.retain(|file| modules::is_test_source(file));
    Ok(found)
}

/// Checks what a test or an example loads against the project's lock, or
/// writes it there.
fn locked(graph: &[modules::Module], locked: bool, example: bool) -> Result<()> {
    let mode = match (locked, example) {
        (true, false) => modules::Mode::Locked,
        // An example has no access to this machine, so it asks for no lock.
        (true, true) => modules::Mode::IfPresent,
        (false, false) => modules::Mode::Refresh,
        (false, true) => return Ok(()),
    };
    modules::verify(graph, true, mode)
}

fn suite(
    file: &Path,
    run: &Run,
    pick: &Pick,
    mut give: impl FnMut() -> Result<Vec<String>>,
    mut report: impl FnMut(&str, Option<&str>, Outcome),
) -> Result<()> {
    let strict = run.locked;
    if !modules::is_test_source(file) {
        // Text in a comment of the code never acts on this machine.
        grant(&[])?;
        return examples(file, |name, start, source| {
            if !pick.takes(name, None, false) {
                return Ok(());
            }
            let mut outcome = modules::load_beside(file, source)
                .and_then(|graph| {
                    locked(&graph, strict, true)?;
                    Ok(execute(&graph, &mut |first| first))
                })
                .unwrap_or_else(Outcome::from);
            if let Some(e) = &mut outcome.failure {
                e["example"] = json!({"file":file,"start":start});
            }
            report(name, None, outcome);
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
    let library =
        graph[0].project.library || under_library(file, &run.paths) || spawn::told_library();
    // Gives the next cases their rights, and with `--temp-data` their data.
    let mut arm = |graph: &[modules::Module]| -> Result<()> {
        let mut grants = give()?;
        if library {
            grants = without(&grants, &OUTSIDE);
        }
        // A test of a library has no right of the computer it runs on.
        #[cfg(feature = "host")]
        crate::system::test_computer(run.computer && !library);
        // The case reads the files of its own project. A script or a site that
        // it starts gets only what the run was given.
        #[cfg(feature = "host")]
        {
            let (all, own) = with_own_files(&grants, &graph[0].project);
            grant(&all)?;
            crate::system::own_files(own);
        }
        #[cfg(not(feature = "host"))]
        grant(&grants)?;
        #[cfg(feature = "host")]
        crate::test_app::offer(
            (!graph[0].project.library).then_some(&*graph[0].project.root),
            &grants,
            strict,
        );
        #[cfg(feature = "host")]
        {
            // A test of a library reaches the files of that library only.
            let project = &graph[0].project;
            let root = project.folder.as_ref().unwrap_or(&project.root);
            let root = root.canonicalize().unwrap_or_else(|_| root.clone());
            calls::offer(file, &root, &grants, strict, library, run.downloads);
        }
        Ok(())
    };
    arm(&graph)?;
    // The first case takes what was just given.
    #[cfg_attr(not(feature = "host"), allow(unused_mut, unused_variables))]
    let mut used = false;
    let takes_none = |f: &crate::syntax::Function| f.params.is_empty();
    let setup = graph[0].stmts.iter().find_map(|stmt| match &stmt.kind {
        S::Fn(f) if f.name == "beforeEach" => Some(takes_none(f)),
        _ => None,
    });
    if setup == Some(false) {
        return Err(json!({"code":"KS_TEST_ARGUMENT","case":"beforeEach"}));
    }
    let teardown = graph[0].stmts.iter().find_map(|stmt| match &stmt.kind {
        S::Fn(f) if f.name == "afterEach" => Some(takes_none(f)),
        _ => None,
    });
    if teardown == Some(false) {
        return Err(json!({"code":"KS_TEST_ARGUMENT","case":"afterEach"}));
    }
    let source = fs::read_to_string(file).map_err(|_| json!({"code":"KS_INPUT"}))?;
    let mut marks = select::marks(&source);
    let mut cases = Vec::new();
    for stmt in &graph[0].stmts {
        if let S::Fn(f) = &stmt.kind
            && select::is_test(&f.name)
        {
            let mark = marks
                .iter()
                .position(|mark| mark.name == f.name)
                .map_or_else(Mark::default, |at| marks.swap_remove(at));
            // A row of a table, or what `beforeEach` gives.
            let fits = match f.params.len() {
                0 => mark.cases.is_none(),
                1 => mark.cases.is_some() || setup.is_some(),
                _ => false,
            };
            if !fits {
                return Err(json!({"code":"KS_TEST_ARGUMENT","case":f.name}));
            }
            cases.push((f.name.clone(), f.params.len(), mark, stmt.start, stmt.end));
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
        if pick.takes("script", None, false) {
            report("script", None, execute(&graph, &mut broken));
        }
    }
    let length = graph[0].stmts.len();
    // Where the first case of the file starts.
    #[cfg(feature = "host")]
    let opening = cases.first().map(|case| case.3);
    for (name, params, mark, start, end) in cases {
        let about = mark.about.as_deref();
        let at = |kind| Expr { kind, start, end };
        let call = |function: &str, args: Vec<Expr>| {
            let target = match function.split_once('.') {
                Some((alias, function)) => {
                    let alias = Box::new(at(E::Name(alias.to_owned())));
                    at(E::Property(alias, function.to_owned(), false, start))
                }
                None => at(E::Name(function.to_owned())),
            };
            let args = args.into_iter().map(|value| Arg {
                label: None,
                value,
                start,
                end,
            });
            at(E::Call(Box::new(target), args.collect()))
        };
        let statement = |expr| Stmt {
            kind: S::Expr(expr),
            start,
            end,
        };
        // Leaves out a test before its setup or table runs.
        if pick.only && !mark.only {
            continue;
        }
        if let Some(text) = pick.filter.text.filter(|_| pick.filter.exact)
            && !Filter::names(text, &name, mark.cases.is_some())
        {
            continue;
        }
        let runs: Vec<(String, Vec<Stmt>)> = match &mark.cases {
            None => {
                if !pick.takes(&name, about, mark.only) {
                    continue;
                }
                let stmts = match (setup, params) {
                    (Some(_), 1) => vec![call(&name, vec![call("beforeEach", vec![])])],
                    (Some(_), _) => vec![call("beforeEach", vec![]), call(&name, vec![])],
                    _ => vec![call(&name, vec![])],
                };
                vec![(name.clone(), stmts.into_iter().map(statement).collect())]
            }
            Some(table) => {
                // The runner reads the rows as the value of a throw of its own.
                let fields = [
                    ("type", at(E::Str("TestRows".into()))),
                    ("message", at(E::Str(String::new()))),
                    ("rows", call(table, vec![])),
                ];
                let keys = vec![(start, end); fields.len()];
                let fields = fields.map(|(key, value)| (key.to_owned(), value)).into();
                let thrown = at(E::Throw(Some(Box::new(at(E::Map(fields, keys))))));
                graph[0].stmts.push(statement(thrown));
                let mut listed = execute(&graph, &mut broken);
                graph[0].stmts.truncate(length);
                if listed.rows.as_ref().is_some_and(Vec::is_empty)
                    && !pick.filter.takes(&name, about)
                {
                    continue;
                }
                let Some(rows) = listed.rows.take().filter(|rows| !rows.is_empty()) else {
                    // The table failed, or gave nothing to test.
                    if listed
                        .failure
                        .as_ref()
                        .is_none_or(|e| e["code"] == "KS_THROW")
                    {
                        listed.failure = Some(json!({
                            "code":"KS_TEST_CASES","file":file,"start":start,"end":end
                        }));
                    }
                    report(&name, about, listed);
                    continue;
                };
                let mut used = BTreeSet::new();
                let all: Vec<_> = rows
                    .into_iter()
                    .enumerate()
                    .map(|(row, label)| {
                        let label = label
                            .filter(|label| !label.is_empty() && used.insert(label.clone()))
                            .unwrap_or_else(|| row.to_string());
                        let one = at(E::Index(
                            Box::new(call(table, vec![])),
                            Box::new(at(E::Int(row as i64))),
                        ));
                        let mut stmts = vec![call(&name, vec![one])];
                        if setup.is_some() {
                            stmts.insert(0, call("beforeEach", vec![]));
                        }
                        let stmts = stmts.into_iter().map(statement).collect();
                        (format!("{name}[{label}]"), stmts)
                    })
                    .collect();
                // A failed row that was renamed or removed takes the table.
                let gone = pick.again.as_ref().is_some_and(|failed| {
                    let of_table = |n: &&String| n.split_once('[').is_some_and(|n| n.0 == name);
                    let mut remembered = failed.iter().filter(of_table).peekable();
                    remembered.peek().is_some()
                        && !remembered.any(|n| all.iter().any(|(row, _)| row == n))
                });
                all.into_iter()
                    .filter(|(row, _)| {
                        if gone {
                            pick.filter.takes(row, about)
                        } else {
                            pick.takes(row, about, mark.only)
                        }
                    })
                    .collect()
            }
        };
        for (row, (name, stmts)) in runs.into_iter().enumerate() {
            #[cfg(not(feature = "host"))]
            let _ = row;
            #[cfg(feature = "host")]
            // Without data of its own there is nothing to start again.
            if std::mem::replace(&mut used, true)
                && (run.temp_data || run.app_data)
                && !settings().data_per_file
            {
                arm(&graph)?;
            }
            graph[0].stmts.extend(stmts);
            let mut outcome = execute(&graph, &mut broken);
            graph[0].stmts.truncate(length);
            // The calls above are the runner's, not ones of the test.
            let calls = outcome.failure.as_mut().and_then(|e| e.get_mut("calls"));
            if let Some(calls) = calls.and_then(Value::as_array_mut) {
                calls.retain(|c| c["function"] != "" || c["start"] != start || c["end"] != end);
            }
            // In a run of its own, so it also follows a case that an `assert`
            // ended. A case that was left out has nothing to take down.
            if teardown.is_some() && outcome.skipped.is_none() {
                graph[0].stmts.push(statement(call("afterEach", vec![])));
                let after = execute(&graph, &mut broken);
                graph[0].stmts.truncate(length);
                outcome.output.push_str(&after.output);
                outcome.took += after.took;
                // What ended the case is told before what failed after it.
                outcome.failure = outcome.failure.or(after.failure);
            }
            // A later case that finds no table may have counted on an earlier one.
            #[cfg(feature = "host")]
            if run.temp_data
                && !settings().data_per_file
                && (row > 0 || opening != Some(start))
                && let Some(failure) = outcome.failure.as_mut()
                && failure["message"]
                    .as_str()
                    .is_some_and(|message| message.starts_with(NO_TABLE))
            {
                failure["help"] = json!(FRESH);
            }
            report(&name, about, outcome);
        }
    }
    Ok(())
}

impl<'a> Run<'a> {
    /// `[PATH]... [CHOICE]... [RIGHT]... [--locked]`, in this order.
    pub(crate) fn parse(given: &'a [String]) -> Result<Self> {
        let (mut args, locked) = match given {
            [rest @ .., last] if last == "--locked" => (rest, true),
            _ => (given, false),
        };
        let mut run = Self {
            paths: Vec::new(),
            filter: None,
            grants: Vec::new(),
            temp_data: false,
            app_data: false,
            computer: false,
            downloads: false,
            permit: false,
            locked,
            failed: false,
            changed: false,
            watch: false,
            parallel: false,
            set: None,
            junit: None,
            args: given,
        };
        while let [path, rest @ ..] = args
            && !path.starts_with("--")
        {
            run.paths.push(path);
            args = rest;
        }
        let unnamed = run.paths.is_empty();
        // A choice, but the paths of its set have to be known here.
        let named = args.windows(2).find(|pair| pair[0] == "--set");
        let named = named.map(|pair| pair[1].as_str());
        read_settings(run.paths.first().copied().unwrap_or("."), named)?;
        if unnamed {
            // The paths are of the project, wherever below it this runs.
            let root = project(".").ok().and_then(|(root, _)| root);
            for path in &settings().paths {
                if let Some(path) = root.as_ref().map(|root| root.join(path)) {
                    let path = path.to_string_lossy().into_owned();
                    run.paths.push(Box::leak(path.into_boxed_str()));
                }
            }
        }
        if run.paths.is_empty() {
            run.paths.push(".");
        }
        loop {
            args = match args {
                [flag, name, rest @ ..]
                    if flag == "--filter" && run.filter.is_none() && !name.is_empty() =>
                {
                    run.filter = Some(name);
                    rest
                }
                [flag, name, rest @ ..]
                    if flag == "--set" && run.set.is_none() && !name.starts_with('-') =>
                {
                    run.set = Some(name);
                    rest
                }
                [flag, file, rest @ ..]
                    if flag == "--junit"
                        && run.junit.is_none()
                        && !file.is_empty()
                        && !file.starts_with('-') =>
                {
                    run.junit = Some(file);
                    rest
                }
                [flag, rest @ ..] => {
                    let choice = match flag.as_str() {
                        "--failed" => &mut run.failed,
                        "--changed" => &mut run.changed,
                        "--watch" => &mut run.watch,
                        "--parallel" => &mut run.parallel,
                        _ => break,
                    };
                    if std::mem::replace(choice, true) {
                        break;
                    }
                    rest
                }
                [] => break,
            };
        }
        let mut flags = args.iter();
        while let Some(flag) = flags.next() {
            if flag == "--temp-data" && !run.temp_data {
                run.temp_data = true;
                continue;
            }
            if cfg!(feature = "host") && flag == "--app-data" && !run.app_data {
                run.app_data = true;
                continue;
            }
            if cfg!(feature = "host") && flag == "--read-computer" && !run.computer {
                run.computer = true;
                continue;
            }
            if flag == "--permit" && !run.permit {
                run.permit = true;
                continue;
            }
            if flag == "--downloads" && !run.downloads {
                run.downloads = true;
                continue;
            }
            let value = flags.next().filter(|value| {
                GRANTS.contains(&flag.as_str()) && !value.is_empty() && !value.starts_with('-')
            });
            let value = value.ok_or_else(crate::usage)?;
            run.grants.extend([flag.clone(), value.clone()]);
        }
        // With `--permit`, the file may name the service program.
        if !run.permit {
            run.served()?;
        }
        Ok(run)
    }

    /// Fresh data is of a service program.
    fn served(&self) -> Result<()> {
        if !self.temp_data || self.service().is_some() {
            return Ok(());
        }
        let mut e = crate::usage();
        e["help"] = json!(
            "Name the service program too, as in --service /absolute/kscript-services --temp-data. Download it from https://github.com/orimovo/kscript-libraries/releases"
        );
        Err(e)
    }

    /// Adds what `tests.json` asks for. Every path is of one project, whose
    /// file it is.
    fn permitted(&mut self, environment: &str) -> Result<()> {
        let mut roots = Vec::new();
        for path in &self.paths {
            roots.push(project(path)?.0);
        }
        roots.dedup();
        let [Some(root)] = &roots[..] else {
            let message = "--permit takes paths of one project, which has a kscript.json";
            return Err(crate::diagnostic("KS_TEST_PERMIT", message));
        };
        // Without a name it is the environment of a test.
        let environment = match environment {
            "prod" => "test",
            named => named,
        };
        let found = permit::take(root, environment, &self.grants)?;
        found.shown();
        self.grants.extend(found.grants);
        self.app_data |= found.app_data && cfg!(feature = "host");
        self.temp_data |= found.temp_data;
        self.downloads |= found.downloads;
        self.served()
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
            } else if kind == "exec" {
                if given["exec"].is_null() {
                    given["exec"] = json!([]);
                }
                given["exec"].as_array_mut().unwrap().push(json!(pair[1]));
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
        if self.computer {
            given["readComputer"] = json!(true);
        }
        if self.permit {
            given["permit"] = json!(permit::FILE);
        }
        if self.downloads {
            given["downloads"] = json!(true);
        }
        given
    }

    /// What one process of `--parallel` is asked to run.
    fn for_file(&self, file: &Path, failed_only: bool) -> Vec<String> {
        let mut args = vec![file.to_string_lossy().into_owned()];
        if let Some(filter) = self.filter {
            args.extend(["--filter".to_owned(), filter.to_owned()]);
        }
        // With `--changed` too, a changed file runs as a whole.
        if failed_only {
            args.push("--failed".to_owned());
        }
        if let Some(set) = self.set {
            args.extend(["--set".to_owned(), set.to_owned()]);
        }
        args.extend(self.grants.iter().cloned());
        for (given, flag) in [
            (self.temp_data, "--temp-data"),
            (self.app_data, "--app-data"),
            (self.computer, "--read-computer"),
            (self.downloads, "--downloads"),
            (self.locked, "--locked"),
        ] {
            if given {
                args.push(flag.to_owned());
            }
        }
        args
    }

    pub(crate) fn start(
        &mut self,
        human: bool,
        environment: &str,
    ) -> Result<std::process::ExitCode> {
        // A run of `--watch` reads the file again in every round, and a
        // process of `--parallel` is given what it said.
        if self.permit && !self.watch {
            self.permitted(environment)?;
        }
        // A folder that is not there stops the run, not every case of it.
        grant(&self.grants)?;
        run(self, human, environment)
    }
}

/// The project that a path is in, and the folder that holds all of it: the
/// project's, or without one the folder of the path.
fn project(path: &str) -> Result<(Option<PathBuf>, PathBuf)> {
    let path = Path::new(path);
    let Ok(path) = path.canonicalize() else {
        return Ok((None, path.to_owned()));
    };
    let folder = if path.is_dir() {
        path.as_path()
    } else {
        path.parent().unwrap_or(&path)
    };
    let root = modules::project_root(folder)?.map(Path::to_owned);
    let all = root.clone().unwrap_or_else(|| folder.to_owned());
    Ok((root, all))
}

/// What the files of a run say before any of them runs.
struct Scan {
    marks: Vec<Vec<Mark>>,
    /// The names of the tests and examples of each file, when it parses.
    names: Vec<Option<BTreeSet<String>>>,
    /// The filter is the whole name of a test.
    exact: bool,
}

impl Scan {
    fn of(files: &[PathBuf], filter: Option<&str>) -> Result<Self> {
        let mut exact = false;
        let mut marks = Vec::new();
        let mut names = Vec::new();
        for file in files {
            let source = fs::read_to_string(file).unwrap_or_default();
            if modules::is_test_source(file) {
                let found = select::marks(&source);
                exact |= filter.is_some_and(|text| {
                    text == "script" && found.is_empty()
                        || found
                            .iter()
                            .any(|m| Filter::names(text, &m.name, m.cases.is_some()))
                });
                let mut named: BTreeSet<String> = found.iter().map(|m| m.name.clone()).collect();
                if named.is_empty() {
                    named.insert("script".to_owned());
                }
                let parses = crate::syntax::parse_source(&source, true).is_ok();
                names.push(parses.then_some(named));
                marks.push(found);
                continue;
            }
            let mut named = BTreeSet::new();
            let listed = examples(file, |name, _, _| {
                exact |= filter == Some(name);
                named.insert(name.to_owned());
                Ok(())
            });
            names.push(listed.is_ok().then_some(named));
            marks.push(Vec::new());
        }
        Ok(Self {
            marks,
            names,
            exact,
        })
    }
}

/// `kscript test`, or the script that a test of it runs.
pub(crate) fn dispatch(
    args: &[String],
    human: bool,
    environment: &str,
) -> Result<std::process::ExitCode> {
    #[cfg(feature = "host")]
    match std::env::var_os(spawn::PARENT) {
        Some(said) if said == "script" => return calls::script(args, false),
        Some(said) if said == "sample" => return calls::script(args, true),
        Some(said) if said == "check" => return calls::checked(args),
        _ => {}
    }
    Run::parse(args)?.start(human, environment)
}

/// `kscript check --watch`, and the same for `agents` and `css`: the command
/// again after each saved file of the projects that it names. `args` starts
/// with the command and has no `--watch`.
pub(crate) fn watch_check(
    args: &[String],
    human: bool,
    environment: &str,
) -> Result<std::process::ExitCode> {
    // The word behind `--out` or `--var` names no source.
    let mut paths: Vec<&str> = args
        .windows(2)
        .filter(|pair| !pair[1].starts_with("--") && !matches!(&*pair[0], "--out" | "--var"))
        .map(|pair| pair[1].as_str())
        .collect();
    if paths.is_empty() {
        paths.push(".");
    }
    let mut roots = Vec::new();
    for path in paths {
        roots.push(project(path)?.1);
    }
    let command = || {
        let mut command =
            crate::this_program(false).map_err(|_| json!({"code":"KS_TEST_PROCESS"}))?;
        command.args(args);
        if !human {
            command.arg("--json");
        }
        if environment != "prod" {
            command.env("KSCRIPT_ENV", environment);
        }
        Ok(command)
    };
    spawn::rerun(command, &roots, human)
}

/// `kscript run --watch` for the project of `file`, until a signal stops it.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn watch_run(
    command: impl Fn() -> Result<std::process::Command>,
    file: &str,
) -> Result<std::process::ExitCode> {
    static STOPS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let stop = || {
        STOPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    };
    ctrlc::set_handler(stop).map_err(|_| json!({"code":"KS_TEST_PROCESS"}))?;
    let roots = [project(file)?.1];
    let stops = || STOPS.load(std::sync::atomic::Ordering::Relaxed);
    spawn::restart(command, &roots, stops)
}

/// Keeps a process of `serve` running, started again after each save.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn keep_beside(
    command: impl Fn() -> Result<std::process::Command>,
    name: &str,
    roots: &[PathBuf],
    again: bool,
) {
    spawn::keep(command, name, roots, again);
}

fn run(asked: &Run, human: bool, environment: &str) -> Result<std::process::ExitCode> {
    #[cfg(feature = "host")]
    calls::environment(environment);
    // What each path is part of. Links below these are a project's choice.
    let mut folders = Vec::new();
    for path in &asked.paths {
        folders.push(project(path)?.1);
    }
    if asked.watch {
        let args: Vec<String> = asked
            .args
            .iter()
            .filter(|a| *a != "--watch")
            .cloned()
            .collect();
        return spawn::watch(&args, &folders, environment, human);
    }
    let root = project(asked.paths[0])?.0;
    // A process of `--parallel` remembers nothing: its parent does, and says
    // what `--filter` means for all files.
    let parent = std::env::var_os(spawn::PARENT);
    if parent.is_some() {
        spawn::end_with_parent();
    }
    let told = parent.as_ref().and_then(|said| said.to_str());
    let told = told.map(|said| said.trim_end_matches(spawn::LIBRARY));
    let worker = matches!(told, Some("exact" | "part"));
    let mut files = Vec::new();
    for path in &asked.paths {
        let found = Discovery::of(Path::new(path))?;
        if found.is_empty() {
            return Err(json!({"code":"KS_TEST_EMPTY","file":path}));
        }
        files.extend(found);
    }
    let mut known = BTreeSet::new();
    files.retain(|file| known.insert(file.canonicalize().unwrap_or_else(|_| file.clone())));

    let scan = Scan::of(&files, asked.filter)?;
    let marked: Vec<bool> = scan
        .marks
        .iter()
        .map(|marks| marks.iter().any(|m| m.only))
        .collect();
    let only = marked.contains(&true);
    if only && (environment == "ci" || asked.locked) {
        let at = marked.iter().position(|m| *m).unwrap_or_default();
        return Err(json!({"code":"KS_TEST_FOCUS","file":files[at]}));
    }
    let filter = Filter {
        text: asked.filter,
        exact: scan.exact || told == Some("exact"),
    };
    let mut history = root.as_deref().and_then(history::History::open);
    if (asked.failed || asked.changed) && history.is_none() {
        return Err(json!({"code":"KS_TEST_HISTORY"}));
    }

    // Each file that runs, with what is run again of it.
    let mut picked = Vec::new();
    let mut unaffected = false;
    for ((file, marked), names) in files.into_iter().zip(marked).zip(scan.names) {
        if only && !marked {
            continue;
        }
        let mut again = None;
        if let Some(history) = &history
            && (asked.failed || asked.changed)
            && !history.first
        {
            let mut failed = history.failed(&file);
            // A failure of a test that is gone is nothing to run.
            if let Some(names) = &names {
                failed.retain(|name| {
                    let table = name.split('[').next().unwrap_or(name);
                    name == "suite" || names.contains(name) || names.contains(table)
                });
            }
            let changed = asked.changed
                && root
                    .as_deref()
                    .and_then(|root| history::digest(&file, root))
                    .is_none_or(|now| !history.unchanged(&file, &now));
            if !changed {
                // What still fails is not passed over by `--changed`.
                if failed.is_empty() {
                    unaffected = true;
                    continue;
                }
                again = asked.failed.then_some(failed);
            }
        }
        picked.push((file, again));
    }
    let nothing = match (asked.changed, unaffected && picked.is_empty()) {
        (_, false) => None,
        (true, true) => Some("No test is affected by a change."),
        (false, true) => Some("No test failed the last time."),
    };

    let junit = asked.junit.map(Path::new);
    if let Some(path) = junit {
        // Before the tests run, so that a wrong path costs no time.
        report::claim(path, &folders)?;
    }
    let mut report = report::Report {
        human,
        keep: junit.map(|_| Vec::new()),
        ..Default::default()
    };
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let io = |_| json!({"code":"KS_OUTPUT"});
    report.open(&mut out).map_err(io)?;

    let together = asked.parallel && picked.len() > 1;
    let mut answers = if together {
        in_parallel(asked, &picked, environment, filter.exact)
    } else {
        Vec::new()
    }
    .into_iter();

    #[cfg(feature = "host")]
    let mut data = match asked.service().filter(|_| asked.temp_data) {
        None if !asked.app_data => None,
        _ if together => None,
        at => Some(crate::test_data::Data::new(
            at.map(|at| asked.grants[at].as_str()),
        )?),
    };

    for (file, again) in picked {
        let pick = Pick {
            filter,
            only,
            again,
        };
        // Taken before the run, so that a file saved during it runs again.
        let digest = match (&history, &root) {
            (Some(_), Some(root)) if !worker && pick.whole() => history::digest(&file, root),
            _ => None,
        };
        let mut ran = Vec::new();
        let mut add = |out: &mut _, case: Value| {
            let name = case["name"].as_str().unwrap_or_default().to_owned();
            ran.push((name, case["passed"] != false));
            report.case(out, &file, case);
        };
        if together {
            match answers.next().unwrap_or_else(|| Ok(Vec::new())) {
                Ok(cases) => cases.into_iter().for_each(|case| add(&mut out, case)),
                Err(diagnostic) => add(
                    &mut out,
                    json!({"file":file,"name":"suite","passed":false,"diagnostic":diagnostic}),
                ),
            }
        } else {
            let mut report = |name: &str, about: Option<&str>, outcome: Outcome| {
                add(&mut out, case(&file, name, about, outcome));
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
            if let Err(e) = suite(&file, asked, &pick, give, &mut report) {
                report("suite", None, e.into());
            }
            // Stops the programs of this file before their data goes.
            #[cfg(feature = "host")]
            {
                crate::test_app::withdraw();
                #[cfg(feature = "host")]
                calls::withdraw();
                crate::system::test_computer(false);
                grant(&[])?;
                if let Some(data) = &data {
                    data.clear();
                }
            }
        }
        if let Some(history) = &mut history
            && !worker
        {
            // Without `--filter`, `--failed` runs all that failed and is there.
            let all_failures = !only && filter.text.is_none();
            history.record(&file, &ran, all_failures, pick.whole(), digest);
        }
        if report.broken {
            return Err(json!({"code":"KS_OUTPUT"}));
        }
    }
    if let Some(history) = &history
        && !worker
    {
        history.save();
    }
    let grants =
        (!asked.grants.is_empty() || asked.app_data || asked.computer).then(|| asked.given());
    report.close(&mut out, grants, nothing).map_err(io)?;
    out.flush().map_err(io)?;
    if let Some(path) = junit {
        report.junit(path, &folders)?;
    }
    let empty = report.passed + report.failed + report.skipped == 0;
    Ok(std::process::ExitCode::from(u8::from(
        report.failed > 0 || empty && nothing.is_none(),
    )))
}

/// The report of one case.
fn case(file: &Path, name: &str, about: Option<&str>, outcome: Outcome) -> Value {
    let Outcome {
        mut output,
        failure,
        requests,
        skipped,
        rows: _,
        took,
    } = outcome;
    let mut case = json!({"file":file,"name":name,"passed":failure.is_none()});
    case["ms"] = json!(u64::try_from(took.as_millis()).unwrap_or(u64::MAX));
    if let Some(about) = about {
        case["about"] = json!(about);
    }
    if let Some(why) = skipped {
        case["skipped"] = json!(why);
    }
    if let Some(failure) = failure {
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
    if !output.is_empty() {
        case["output"] = json!(output);
    }
    case
}

/// `--parallel`: one process for each file, as many at once as there are cores.
/// The answers are in the order of the files.
fn in_parallel(
    asked: &Run,
    picked: &[(PathBuf, Option<BTreeSet<String>>)],
    environment: &str,
    exact: bool,
) -> Vec<Result<Vec<Value>>> {
    // Once for them all, so that no worker waits for lists that cannot be had.
    #[cfg(all(feature = "host", feature = "ide"))]
    for (file, _) in picked {
        crate::modules::fetch_lists(file);
    }
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let workers = settings().workers.unwrap_or(cores);
    // A worker sees only its file, so the run says what encloses it.
    let jobs: Vec<(Vec<String>, bool)> = picked
        .iter()
        .map(|(file, again)| {
            let library = under_library(file, &asked.paths);
            (asked.for_file(file, again.is_some()), library)
        })
        .collect();
    let answers: Vec<Mutex<Option<Result<Vec<Value>>>>> =
        jobs.iter().map(|_| Mutex::new(None)).collect();
    let next = atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..workers.min(jobs.len()) {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, atomic::Ordering::Relaxed);
                    let Some(job) = jobs.get(at) else {
                        break;
                    };
                    let answer = spawn::one(&job.0, environment, exact, job.1);
                    if let Ok(mut slot) = answers[at].lock() {
                        *slot = Some(answer);
                    }
                }
            });
        }
    });
    answers
        .into_iter()
        .map(|slot| {
            let answer = slot.into_inner().ok().flatten();
            answer.unwrap_or_else(|| Err(json!({"code":"KS_TEST_PROCESS"})))
        })
        .collect()
}
