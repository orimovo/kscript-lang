//! Standalone source formatter. Use the compiler's grammar without loading modules.
// This command has its texts as they are written: it is small without them
// packed (src/texts.rs).
macro_rules! text {
    ($words:literal $(,)?) => {
        $words
    };
}
#[path = "../currencies.rs"]
mod currencies;
#[path = "../fmt_settings.rs"]
mod fmt_settings;
#[path = "../in_place.rs"]
mod in_place;
#[path = "../json.rs"]
#[allow(dead_code)]
mod json;
#[path = "../jsonc.rs"]
#[allow(dead_code)]
mod jsonc;
#[path = "../maps.rs"]
#[allow(dead_code)]
mod maps;
#[path = "../syntax.rs"]
#[allow(dead_code)]
mod syntax;

/// What `maps.rs` takes from `values.rs`, without the rest of it.
mod values {
    pub fn arrange(
        places: &mut [usize],
        order: &mut dyn FnMut(usize, usize) -> std::cmp::Ordering,
    ) {
        places.sort_by(|&a, &b| order(a, b));
    }
}

use crate::{
    in_place::{installed, is_link, named_link, read, write},
    json::json,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

type Result<T> = std::result::Result<T, Value>;

const FILES: usize = 10_000;
const DEPTH: usize = 64;
const NAMES: usize = 4096;
const MANIFEST: &str = "kscript.json";

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Write,
    Check,
    Print,
}

fn failure(code: &str, message: &str) -> Value {
    json!({"code":code,"message":message})
}

fn usage(message: &str) -> Value {
    failure("KS_USAGE", message)
}

fn at(mut error: Value, path: &Path) -> Value {
    error["file"] = json!(path.to_string_lossy());
    error
}

/// A file that ends every line with `\r\n`, as a checkout on Windows does,
/// keeps that. In any other the text inside a block keeps its own.
fn own_endings(before: &str, after: String) -> String {
    let pairs = before.matches("\r\n").count();
    if pairs == 0 || pairs != before.matches('\n').count() {
        return after;
    }
    after.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// The current folder has an empty path, which no call of the system takes.
fn or_here(path: &Path) -> &Path {
    if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    }
}

/// The files to format, in order. A folder is walked without its links, its
/// dot folders and build output.
#[derive(Default)]
struct Files {
    found: BTreeSet<PathBuf>,
    /// The folders of installed libraries. A pin holds each of their bytes, so
    /// a change would stop the project.
    installed: BTreeSet<PathBuf>,
}

impl Files {
    fn limit(path: &Path) -> Value {
        at(
            failure(
                "KS_LIMIT",
                "A run formats at most 10,000 files, 64 folders deep and 4,096 names to a folder. Name a smaller folder.",
            ),
            path,
        )
    }

    fn add(&mut self, path: PathBuf) -> Result<()> {
        if self.found.len() >= FILES && !self.found.contains(&path) {
            return Err(Self::limit(&path));
        }
        self.found.insert(path);
        Ok(())
    }

    /// The installed libraries of every project that a named path is in.
    fn around(&mut self, path: &Path) -> Result<()> {
        let real = or_here(path).canonicalize().unwrap_or_default();
        for folder in real.ancestors().skip(1).take(DEPTH) {
            self.installed.extend(installed(folder)?);
        }
        Ok(())
    }

    /// Whether an installed library holds this file or folder.
    fn pinned(&self, path: &Path) -> bool {
        !self.installed.is_empty()
            && or_here(path)
                .canonicalize()
                .is_ok_and(|real| real.ancestors().any(|dir| self.installed.contains(dir)))
    }

    fn walk(&mut self, folder: &Path, depth: usize) -> Result<()> {
        if depth > DEPTH {
            return Err(Self::limit(folder));
        }
        self.installed.extend(installed(or_here(folder))?);
        let unreadable = |_| at(failure("KS_INPUT", "Cannot read this folder"), folder);
        let mut names = vec![];
        for entry in fs::read_dir(or_here(folder)).map_err(unreadable)? {
            if names.len() >= NAMES {
                return Err(Self::limit(folder));
            }
            names.push(entry.map_err(unreadable)?.file_name());
        }
        names.sort();
        for name in names {
            let path = folder.join(&name);
            let name = name.to_string_lossy();
            if name.starts_with('.') || matches!(&*name, "target" | "node_modules") {
                continue;
            }
            let Ok(meta) = path.symlink_metadata() else {
                continue;
            };
            if is_link(&meta) {
                continue;
            }
            if meta.is_file() {
                if name.ends_with(".kscript") {
                    self.add(path)?;
                }
            } else if meta.is_dir() {
                self.walk(&path, depth + 1)?;
            }
        }
        Ok(())
    }

    /// The folder of the nearest project, as a path from the current one.
    fn project() -> Result<PathBuf> {
        let mut folder = PathBuf::new();
        let depth = env::current_dir().map_or(0, |dir| dir.components().count());
        for _ in 0..depth {
            if folder.join(MANIFEST).is_file() {
                return Ok(folder);
            }
            folder.push("..");
        }
        Err(usage(
            "This folder is in no project. Name a file or a folder, as in kscript fmt main.kscript or kscript fmt .",
        ))
    }
}

/// What a run did, for the command that called it.
#[derive(Default)]
struct Run {
    checked: usize,
    untidy: Vec<String>,
    text: Option<String>,
    failures: Vec<Value>,
}

/// The settings of the nearest project above a file, and whether they leave
/// the file out.
fn settings(
    known: &mut BTreeMap<PathBuf, std::rc::Rc<fmt_settings::Settings>>,
    path: &Path,
) -> Result<(std::rc::Rc<fmt_settings::Settings>, bool)> {
    let real = or_here(path).canonicalize().unwrap_or_default();
    let found = real
        .ancestors()
        .skip(1)
        .take(DEPTH)
        .find(|folder| folder.join(MANIFEST).is_file());
    let Some(folder) = found else {
        return Ok(Default::default());
    };
    let settings = match known.get(folder) {
        Some(settings) => settings.clone(),
        None => {
            let manifest = folder.join(MANIFEST);
            let unreadable = || {
                at(
                    failure(
                        "KS_MANIFEST",
                        "fmt in this file is not understood. It takes indent, width, lineEndings and exclude.",
                    ),
                    &manifest,
                )
            };
            let (text, _) = read(&manifest)?;
            let data: Value =
                serde_json::from_str(&jsonc::plain(text)).map_err(|_| unreadable())?;
            let settings = match data.get("fmt") {
                Some(value) => fmt_settings::read(value).ok_or_else(unreadable)?,
                None => Default::default(),
            };
            let settings = std::rc::Rc::new(settings);
            known.insert(folder.to_owned(), settings.clone());
            settings
        }
    };
    let below = real.strip_prefix(folder).unwrap_or(&real);
    let parts: Vec<_> = below.iter().map(|part| part.to_string_lossy()).collect();
    let left = settings.excludes(&parts.join("/"));
    Ok((settings, left))
}

fn run(mode: Mode, paths: &[PathBuf]) -> Result<Run> {
    let mut files = Files::default();
    let project = paths.is_empty().then(Files::project).transpose()?;
    for path in project.iter().chain(paths) {
        // Printing changes nothing, so it needs no project.
        if mode != Mode::Print {
            files.around(path)?;
        }
        if files.pinned(path) {
            return Err(at(
                usage(
                    "This is in an installed library, and its pin holds every byte. Copy the library to a folder of your own to change it.",
                ),
                path,
            ));
        }
        if project.is_some() || path.is_dir() && !named_link(path) {
            files.walk(path.strip_prefix(".").unwrap_or(path), 0)?;
        } else {
            files.add(path.clone())?;
        }
    }
    // The walk is over, so it does not matter which project came first.
    let mut all = std::mem::take(&mut files.found);
    all.retain(|path| !files.pinned(path));
    let mut run = Run::default();
    let mut projects = BTreeMap::new();
    for path in all {
        let settings = match settings(&mut projects, &path) {
            // Printing shows a file whatever is left out.
            Ok((_, true)) if mode != Mode::Print => continue,
            Ok((settings, _)) => settings,
            // Printing changes nothing, so it needs no settings.
            Err(_) if mode == Mode::Print => Default::default(),
            Err(error) => {
                run.failures.push(error);
                continue;
            }
        };
        let style = syntax::Style {
            indent: settings.indent,
            width: settings.width,
        };
        run.checked += 1;
        let script = path.extension().is_some_and(|end| end == "kscript");
        let text = if script || named_link(&path) || !path.exists() {
            read(&path)
        } else {
            Err(failure("KS_INPUT", "Only .kscript files are formatted."))
        };
        let one = text.and_then(|(before, meta)| {
            let after = syntax::format_with(&before, style).map_err(|first| {
                // Whoever fixes the file wants all of it at once.
                let mut all = syntax::mistakes(&before, true, true);
                all.retain(|known| known["start"] != first["start"]);
                all.insert(0, first);
                Value::Array(all)
            })?;
            let kept = match settings.crlf {
                None => own_endings(&before, after.clone()),
                Some(crlf) => {
                    let plain = after.replace("\r\n", "\n");
                    if crlf {
                        plain.replace('\n', "\r\n")
                    } else {
                        plain
                    }
                }
            };
            if kept != before && mode != Mode::Print {
                if mode == Mode::Write {
                    write(&path, &before, &kept, &meta)?;
                }
                run.untidy.push(path.to_string_lossy().into_owned());
            }
            run.text = Some(after);
            Ok(())
        });
        match one {
            Err(Value::Array(all)) => run.failures.extend(all.into_iter().map(|e| at(e, &path))),
            Err(error) => run.failures.push(at(error, &path)),
            Ok(()) => {}
        }
    }
    Ok(run)
}

fn arguments() -> Result<(Mode, Vec<PathBuf>)> {
    let mut args = env::args_os().skip(1).collect::<Vec<_>>();
    if args.last().is_some_and(|s| s == "--json") {
        args.pop();
    }
    let mut mode = None;
    let mut paths = vec![];
    for arg in args {
        let asked = match arg.to_str() {
            Some("--check") => Mode::Check,
            Some("--stdout") => Mode::Print,
            Some(flag) if flag.starts_with('-') => {
                return Err(usage(
                    "Use kscript fmt [--check | --stdout] [FILE or FOLDER ...].",
                ));
            }
            _ => {
                paths.push(PathBuf::from(arg));
                continue;
            }
        };
        if mode.replace(asked).is_some() {
            return Err(usage("Use either --check or --stdout, once."));
        }
    }
    let mode = mode.unwrap_or(Mode::Write);
    if mode == Mode::Print && (paths.len() != 1 || paths[0].is_dir()) {
        return Err(usage(
            "--stdout prints one file. Name it, or leave --stdout out to format in place.",
        ));
    }
    Ok((mode, paths))
}

fn main() -> ExitCode {
    use std::io::IsTerminal;
    let human =
        std::io::stdout().is_terminal() && env::args_os().next_back().is_none_or(|s| s != "--json");
    let environment = env::var("KSCRIPT_ENV").ok();
    let allowed = match environment.as_deref() {
        None | Some("dev" | "local" | "ci") => Ok(()),
        Some("prod") => Err(failure(
            "KS_FMT_ENVIRONMENT",
            "Formatting is available in dev, local and ci.",
        )),
        _ => Err(failure("KS_ENVIRONMENT", "Use prod, dev, local or ci.")),
    };
    let asked = allowed.and_then(|()| arguments());
    let done = asked.and_then(|(mode, paths)| Ok((mode, run(mode, &paths)?, paths)));
    let (mode, run, paths) = match done {
        Ok(done) => done,
        Err(error) => {
            let wrong = matches!(error["code"].as_str(), Some("KS_USAGE" | "KS_INPUT"));
            if human {
                show(&error);
            } else {
                println!("{}", json!({"schemaVersion":1,"diagnostics":[error]}));
            }
            return ExitCode::from(if wrong { 2 } else { 3 });
        }
    };
    // One file that cannot be read is a wrong argument.
    let unread = paths.len() == 1 && run.failures.iter().all(|e| e["code"] == "KS_INPUT");
    let status = match (&run.failures[..], &run.untidy[..]) {
        ([_, ..], _) if unread && (named_link(&paths[0]) || !paths[0].is_dir()) => 2,
        ([_, ..], _) => 3,
        ([], [_, ..]) if mode == Mode::Check => 1,
        _ => 0,
    };
    if human {
        for error in &run.failures {
            show(error);
        }
        told(mode, &run);
    } else {
        let mut report = json!({"schemaVersion":1});
        if mode == Mode::Print {
            if let Some(text) = run.text {
                report["result"] = json!({"formatted":text});
            }
        } else {
            let list = if mode == Mode::Check {
                "unformatted"
            } else {
                "changed"
            };
            report["result"] = json!({list:run.untidy,"checked":run.checked});
            // The editor extension of 0.16 and before formats a copy and reads
            // its text here.
            if let ([_], Some(text), Some("dev" | "local")) =
                (&paths[..], run.text, environment.as_deref())
                && mode == Mode::Write
                && run.checked == 1
            {
                report["result"]["formatted"] = json!(text);
            }
        }
        if !run.failures.is_empty() {
            report["diagnostics"] = json!(run.failures);
        }
        println!("{report}");
    }
    ExitCode::from(status)
}

fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '\u{fffd}' } else { c })
        .collect()
}

fn show(error: &Value) {
    let text = |key: &str| clean(error[key].as_str().unwrap_or_default());
    let mut place = text("file");
    if let (Some(file), Some(start)) = (error["file"].as_str(), error["start"].as_u64())
        && let Ok((source, _)) = read(Path::new(file))
        && let Some(before) = source.get(..start as usize)
    {
        let line = before.matches('\n').count() + 1;
        let column = before
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .chars()
            .count()
            + 1;
        place = format!("{place}:{line}:{column}");
    }
    eprintln!("{place}  {}  {}", text("code"), text("message"));
}

fn told(mode: Mode, run: &Run) {
    if mode == Mode::Print {
        print!("{}", run.text.as_deref().unwrap_or_default());
        return;
    }
    for path in &run.untidy {
        println!("{}", clean(path));
    }
    let files = if run.checked == 1 { "file" } else { "files" };
    let (untidy, checked) = (run.untidy.len(), run.checked);
    match (mode, untidy) {
        (_, 0) if run.failures.is_empty() => println!("{checked} {files} checked. Nothing to do."),
        (Mode::Check, 1..) => {
            println!("{untidy} of {checked} {files} are not formatted. Run kscript fmt.")
        }
        _ => println!("Formatted {untidy} of {checked} {files}."),
    }
}
