//! Standalone source formatter. Use the compiler's grammar without loading modules.
#[path = "../json.rs"]
#[allow(dead_code)]
mod json;
#[path = "../maps.rs"]
#[allow(dead_code)]
mod maps;
#[path = "../syntax.rs"]
#[allow(dead_code)]
mod syntax;

use crate::json::json;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

type Result<T> = std::result::Result<T, Value>;

const FILES: usize = 10_000;
const DEPTH: usize = 64;
const NAMES: usize = 4096;
const SOURCE: u64 = 4 * 1024 * 1024;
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

fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

/// The text of one file. Its name must not be a link, so nothing outside the
/// folder that was given is read or replaced.
fn read(path: &Path) -> Result<(String, fs::Metadata)> {
    let unreadable = || failure("KS_INPUT", "Cannot read UTF-8 source");
    let meta = path.symlink_metadata().map_err(|_| unreadable())?;
    if is_link(&meta) || named_link(path) {
        return Err(failure(
            "KS_INPUT",
            "This is a link. Name the file that it leads to.",
        ));
    }
    if !meta.is_file() {
        return Err(unreadable());
    }
    if meta.len() > SOURCE {
        return Err(failure("KS_LIMIT", "A source file has at most 4 MiB"));
    }
    let file = fs::File::open(path).map_err(|_| unreadable())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let open = file.metadata().map_err(|_| unreadable())?;
        if (open.dev(), open.ino()) != (meta.dev(), meta.ino()) {
            return Err(changed());
        }
    }
    let mut text = String::new();
    file.take(SOURCE + 1)
        .read_to_string(&mut text)
        .map_err(|_| unreadable())?;
    if text.len() as u64 > SOURCE {
        return Err(failure("KS_LIMIT", "A source file has at most 4 MiB"));
    }
    Ok((text, meta))
}

fn changed() -> Value {
    failure(
        "KS_IO",
        "The file changed while it was formatted. It was left as it is.",
    )
}

/// A link that was named must say so, also when it leads to a folder and was
/// written with a slash behind it.
fn named_link(path: &Path) -> bool {
    let plain: PathBuf = path.components().collect();
    plain.symlink_metadata().is_ok_and(|meta| is_link(&meta))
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

/// Replaces a file in one step, so a reader sees the old text or the new one.
fn write(path: &Path, before: &str, after: &str, meta: &fs::Metadata) -> Result<()> {
    let refused = || {
        failure(
            "KS_IO",
            "Cannot write the file. Check the rights on it and its folder.",
        )
    };
    if meta.permissions().readonly() {
        return Err(refused());
    }
    let name = path.file_name().ok_or_else(refused)?.to_string_lossy();
    let beside = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    // Until it has the rights of the old file, only its owner reads it.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&beside).map_err(|_| refused())?;
    let done = (|| {
        file.write_all(after.as_bytes()).map_err(|_| refused())?;
        file.set_permissions(meta.permissions())
            .map_err(|_| refused())?;
        file.sync_all().map_err(|_| refused())?;
        drop(file);
        if read(path)?.0 != before {
            return Err(changed());
        }
        fs::rename(&beside, path).map_err(|_| refused())
    })();
    if done.is_err() {
        let _ = fs::remove_file(&beside);
    }
    done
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

    /// Notes the libraries that `kscript lib add` installed for this project.
    /// It pins those. One that is named by its path alone is the project's own.
    fn installed(&mut self, folder: &Path) {
        let mut text = String::new();
        let manifest = fs::File::open(folder.join(MANIFEST))
            .and_then(|file| file.take(64 * 1024).read_to_string(&mut text))
            .ok()
            .and_then(|_| serde_json::from_str::<Value>(&text).ok())
            .unwrap_or_default();
        for field in ["dependencies", "devDependencies"] {
            for (_, package) in manifest[field].as_object().into_iter().flatten() {
                if let (Some(path), Some(_)) = (package["path"].as_str(), package.get("pin")) {
                    self.installed.extend(folder.join(path).canonicalize());
                }
            }
        }
    }

    /// The installed libraries of every project that a named path is in.
    fn around(&mut self, path: &Path) {
        let real = or_here(path).canonicalize().unwrap_or_default();
        for folder in real.ancestors().skip(1).take(DEPTH) {
            self.installed(folder);
        }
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
        self.installed(folder);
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

fn run(mode: Mode, paths: &[PathBuf]) -> Result<Run> {
    let mut files = Files::default();
    let project = paths.is_empty().then(Files::project).transpose()?;
    for path in project.iter().chain(paths) {
        files.around(path);
        if mode != Mode::Print && files.pinned(path) {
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
    all.retain(|path| mode == Mode::Print || !files.pinned(path));
    let mut run = Run::default();
    for path in all {
        run.checked += 1;
        let script = path.extension().is_some_and(|end| end == "kscript");
        let text = if script || named_link(&path) || !path.exists() {
            read(&path)
        } else {
            Err(failure("KS_INPUT", "Only .kscript files are formatted."))
        };
        let one = text.and_then(|(before, meta)| {
            let after = syntax::format(&before).map_err(|first| {
                // Whoever fixes the file wants all of it at once.
                let mut all = syntax::mistakes(&before, true, true);
                all.retain(|known| known["start"] != first["start"]);
                all.insert(0, first);
                Value::Array(all)
            })?;
            let kept = own_endings(&before, after.clone());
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
