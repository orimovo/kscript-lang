//! Standalone stylesheet compiler behind `kscript css`. It reads the named
//! stylesheets and writes their CSS. It runs no code and uses no network.
#[path = "../css.rs"]
mod css;

use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{IsTerminal, Read, Write},
    path::{Component, Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str =
    "Use kscript-css [FILE|DIR]... [--out DIR] [--var name=value] [--components FILE] [--json].";
/// Most directory entries and folder levels one run visits.
const ENTRY_LIMIT: usize = 100_000;
const DEPTH_LIMIT: usize = 64;

fn error(code: &str, message: impl Into<String>) -> Value {
    json!({"code":code,"message":message.into()})
}

fn usage() -> Value {
    error("KS_USAGE", USAGE)
}

struct Options {
    inputs: Vec<PathBuf>,
    out: Option<PathBuf>,
    /// The one file for the ```css blocks of the views.
    components: Option<PathBuf>,
    /// What `kscript serve` asks for: write only over a file that it made.
    keep: bool,
    vars: css::Vars,
}

fn name_part(part: &str) -> bool {
    !part.is_empty()
        && part
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

fn options(args: Vec<std::ffi::OsString>) -> Result<Options, Value> {
    let mut args = args.into_iter();
    let mut options = Options {
        inputs: Vec::new(),
        out: None,
        components: None,
        keep: false,
        vars: css::Vars::new(),
    };
    while let Some(arg) = args.next() {
        if arg == "--out" {
            let folder = args.next().filter(|s| !s.is_empty()).ok_or_else(usage)?;
            if folder.to_string_lossy().starts_with("--")
                || options.out.replace(folder.into()).is_some()
            {
                return Err(usage());
            }
        } else if arg == "--keep-others" {
            options.keep = true;
        } else if arg == "--components" {
            let file = args.next().filter(|s| !s.is_empty()).ok_or_else(usage)?;
            if file.to_string_lossy().starts_with("--")
                || options.components.replace(file.into()).is_some()
            {
                return Err(usage());
            }
        } else if arg == "--var" {
            let pair = args
                .next()
                .and_then(|s| s.into_string().ok())
                .ok_or_else(usage)?;
            let (name, value) = pair.split_once('=').ok_or_else(usage)?;
            if !name.split('.').all(name_part) {
                return Err(usage());
            }
            if value.len() > css::VALUE_LIMIT {
                return Err(error("KS_LIMIT", "A --var value is too long"));
            }
            options.vars.insert(name.to_owned(), value.to_owned());
            if options.vars.len() > css::VALUES_LIMIT {
                return Err(error("KS_LIMIT", "Too many --var values"));
            }
        } else if arg.to_string_lossy().starts_with('-') || arg.is_empty() {
            return Err(usage());
        } else {
            options.inputs.push(arg.into());
        }
    }
    // A name is a value or a map of values, never both.
    let clash = options.vars.keys().any(|name| {
        name.match_indices('.')
            .any(|(at, _)| options.vars.contains_key(&name[..at]))
    });
    if clash {
        return Err(error(
            "KS_USAGE",
            "A --var name cannot hold both a value and named values",
        ));
    }
    if options.inputs.is_empty() {
        options.inputs.push(".".into());
    }
    Ok(options)
}

fn shown(path: &Path) -> String {
    path.strip_prefix(".")
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

fn extension(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    [".ks.css", ".ks.scss", ".ks.sass"]
        .into_iter()
        .find(|end| name.ends_with(end) && name.len() > end.len())
}

fn input_error(path: &Path) -> Value {
    error("KS_INPUT", format!("Cannot read {}", shown(path)))
}

/// Stylesheets under `folder`. Links are not followed.
fn find(
    folder: &Path,
    depth: usize,
    seen: &mut usize,
    found: &mut BTreeSet<PathBuf>,
) -> Result<(), Value> {
    if depth > DEPTH_LIMIT {
        return Err(error("KS_LIMIT", "Folders are nested too deeply"));
    }
    for entry in fs::read_dir(folder).map_err(|_| input_error(folder))? {
        let entry = entry.map_err(|_| input_error(folder))?;
        *seen += 1;
        if *seen > ENTRY_LIMIT {
            return Err(error("KS_LIMIT", "Too many files. Name a smaller folder"));
        }
        let path = entry.path();
        let kind = entry.file_type().map_err(|_| input_error(&path))?;
        let name = entry.file_name();
        if kind.is_dir() {
            if name != "node_modules" && name != ".git" {
                find(&path, depth + 1, seen, found)?;
            }
        } else if extension(&path).is_some() && !name.to_string_lossy().starts_with('_') {
            found.insert(path);
        }
    }
    Ok(())
}

struct Job {
    source: PathBuf,
    /// The output folder, when one was asked for, and the path under it.
    root: Option<PathBuf>,
    target: PathBuf,
}

fn jobs(options: &Options) -> Result<Vec<Job>, Value> {
    let mut jobs = BTreeMap::new();
    let mut seen = 0;
    for input in &options.inputs {
        let meta = input.symlink_metadata().map_err(|_| input_error(input))?;
        let mut files = BTreeSet::new();
        // The folder that paths under the output folder start from.
        let base = if input.is_dir() {
            find(input, 0, &mut seen, &mut files)?;
            input.clone()
        } else {
            if !meta.is_symlink() && extension(input).is_none() {
                return Err(error(
                    "KS_INPUT",
                    format!(
                        "{} does not end in .ks.css, .ks.scss or .ks.sass",
                        shown(input)
                    ),
                ));
            }
            files.insert(input.clone());
            input.parent().unwrap_or(Path::new("")).to_owned()
        };
        for source in files {
            let end = extension(&source).ok_or_else(|| input_error(&source))?;
            let relative = source.strip_prefix(&base).unwrap_or(&source);
            let name = relative.file_name().and_then(|n| n.to_str());
            let name = name.ok_or_else(|| input_error(&source))?;
            // theme.ks.css becomes theme.css.
            let name = format!(
                "{}{}",
                &name[..name.len() - end.len()],
                &name[name.len() - end.len() + 3..]
            );
            let relative = relative.with_file_name(name);
            if extension(&relative).is_some() {
                return Err(error(
                    "KS_CSS",
                    format!("{} would be written over a stylesheet", shown(&source)),
                ));
            }
            let target = match &options.out {
                Some(out) => out.join(&relative),
                None => base.join(&relative),
            };
            jobs.insert(
                (source.clone(), target.clone()),
                Job {
                    source,
                    root: options.out.clone(),
                    target,
                },
            );
        }
    }
    let jobs: Vec<Job> = jobs.into_values().collect();
    // Some file systems treat names that differ in case as one file.
    let mut targets = BTreeMap::new();
    for job in &jobs {
        if let Some(other) = targets.insert(identity(&job.target), &job.source) {
            return Err(error(
                "KS_CSS",
                format!(
                    "{} and {} would both be written to {}",
                    shown(other),
                    shown(&job.source),
                    shown(&job.target)
                ),
            ));
        }
    }
    // A target cannot also be the folder of another target.
    for job in &jobs {
        let target = identity(&job.target);
        if target
            .ancestors()
            .skip(1)
            .any(|folder| targets.contains_key(folder))
        {
            return Err(output_error(&job.target));
        }
    }
    Ok(jobs)
}

/// One spelling for a path that may not exist yet, ignoring case.
fn identity(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let known = path
        .ancestors()
        .skip(1)
        .find_map(|folder| Some((folder, fs::canonicalize(folder).ok()?)));
    let full = match known {
        Some((folder, real)) => real.join(path.strip_prefix(folder).unwrap_or(&path)),
        None => path,
    };
    full.to_string_lossy().to_lowercase().into()
}

fn compile(job: &Job, vars: &css::Vars) -> Result<String, Value> {
    let path = &job.source;
    let meta = path.symlink_metadata().map_err(|_| input_error(path))?;
    if !meta.is_file() {
        return Err(error(
            "KS_INPUT",
            format!("{} is a link or not a file", shown(path)),
        ));
    }
    let mut source = String::new();
    fs::File::open(path)
        .map_err(|_| input_error(path))?
        .take(css::SOURCE_LIMIT as u64 + 1)
        .read_to_string(&mut source)
        .map_err(|_| input_error(path))?;
    let end = extension(path);
    let (scss, indented) = (end == Some(".ks.scss"), end == Some(".ks.sass"));
    css::compile(&source, scss, indented, vars).map_err(|refused| {
        json!({"code":"KS_CSS","message":refused.message,"file":shown(path),"line":refused.line})
    })
}

/// The lines of a block as the compiler reads them: without the indentation of
/// its closing fence. A line indented less is told by its place.
fn block(indent: &str, lines: &[&str], out: &mut String) -> Result<(), usize> {
    for (at, line) in lines.iter().enumerate() {
        match line.strip_prefix(indent) {
            Some(rest) => out.push_str(rest),
            None if line.trim_start_matches([' ', '\t']).is_empty() => {}
            None => return Err(at),
        }
        out.push('\n');
    }
    Ok(())
}

/// The ```css blocks of the `.kscript` files below `folder`, in the order of
/// the paths. A package in a folder of its own brings none.
fn blocks(folder: &Path, depth: usize, seen: &mut usize, out: &mut String) -> Result<(), Value> {
    if depth > DEPTH_LIMIT {
        return Err(error("KS_LIMIT", "Folders are nested too deeply"));
    }
    let mut paths = BTreeSet::new();
    for entry in fs::read_dir(folder).map_err(|_| input_error(folder))? {
        paths.insert(entry.map_err(|_| input_error(folder))?.path());
    }
    for path in paths {
        *seen += 1;
        if *seen > ENTRY_LIMIT {
            return Err(error("KS_LIMIT", "Too many files. Name a smaller folder"));
        }
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if meta.is_dir() {
            if !name.starts_with('.')
                && name != "node_modules"
                && !path.join("kscript.json").exists()
            {
                blocks(&path, depth + 1, seen, out)?;
            }
        } else if meta.is_file() && name.ends_with(".kscript") {
            let source = fs::read_to_string(&path).map_err(|_| input_error(&path))?;
            let mut inside = None;
            for (number, line) in source.lines().enumerate() {
                match (line.trim(), &mut inside) {
                    ("```css", None) => inside = Some((number + 2, Vec::new())),
                    ("```", Some((first, lines))) => {
                        let indent = &line[..line.len() - line.trim_start().len()];
                        block(indent, lines, out).map_err(|at| {
                            let line = *first + at;
                            let message = "This line is indented less than the closing fence \
                                 of its block. Move the closing fence left";
                            json!({"code":"KS_CSS","message":message,"file":shown(&path),"line":line})
                        })?;
                        inside = None;
                    }
                    (_, Some((_, lines))) => lines.push(line),
                    _ => {}
                }
            }
            // An unclosed block is the compiler's to refuse.
            if let Some((_, lines)) = inside {
                block("", &lines, out).ok();
            }
            if out.len() > css::SOURCE_LIMIT {
                return Err(error("KS_LIMIT", "The style blocks are too large together"));
            }
        }
    }
    Ok(())
}

fn components(options: &Options, target: &Path) -> Result<Vec<Value>, Value> {
    let (mut source, mut seen) = (String::new(), 0);
    for input in &options.inputs {
        blocks(input, 0, &mut seen, &mut source)?;
    }
    let css = css::compile(&source, false, false, &options.vars).map_err(|refused| {
        json!({"code":"KS_CSS","message":refused.message,"file":"the ```css blocks","line":refused.line})
    })?;
    // By hand too, only a new file or one that was made here is written.
    // Without a block there is nothing to say of a file of somebody else.
    if source.is_empty() && !made(target) {
        return Ok(vec![]);
    }
    if !ours(target) {
        return match options.keep {
            true => Ok(vec![]),
            false => Err(error(
                "KS_CSS",
                format!("Remove {} to have it written", shown(target)),
            )),
        };
    }
    let css = format!("{MADE}{css}");
    let job = Job {
        source: PathBuf::new(),
        root: None,
        target: target.to_owned(),
    };
    check_target(&job)?;
    write(std::slice::from_ref(&job), &[css])?;
    Ok(vec![
        json!({"source":"```css blocks","target":shown(target)}),
    ])
}

/// The first line of a file of stylesheets that KScript writes by itself or with
/// `--components`. Without it a file is somebody's own.
const MADE: &str = "/* Made by kscript serve. Changes here are lost. */\n";

/// Whether `target` is a file that starts with [`MADE`].
fn made(target: &Path) -> bool {
    let mut start = [0; MADE.len()];
    fs::File::open(target)
        .is_ok_and(|mut file| file.read_exact(&mut start).is_ok() && start == MADE.as_bytes())
}

/// Whether `target` may be written: it is absent or [`made`] here. Any other
/// file is left alone, and this says so.
fn ours(target: &Path) -> bool {
    let free = target
        .symlink_metadata()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    let ours = free || made(target);
    if !ours {
        eprintln!(
            "{} was not made by KScript and is left alone",
            printable(&shown(target))
        );
    }
    ours
}

fn output_error(path: &Path) -> Value {
    error("KS_CSS", format!("Cannot write {}", shown(path)))
}

/// Refuse a link or anything but a plain file at the target, and any link in
/// the folders between the output folder and the target.
fn check_target(job: &Job) -> Result<(), Value> {
    let refuse = || output_error(&job.target);
    match job.target.symlink_metadata() {
        Ok(meta) if !meta.is_file() => return Err(refuse()),
        _ => {}
    }
    let Some(root) = &job.root else {
        return Ok(());
    };
    let relative = job.target.strip_prefix(root).map_err(|_| refuse())?;
    let mut path = root.clone();
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(part) = part else {
            return Err(refuse());
        };
        if parts.peek().is_none() {
            break;
        }
        path.push(part);
        match path.symlink_metadata() {
            Ok(meta) if !meta.is_dir() => return Err(refuse()),
            _ => {}
        }
    }
    Ok(())
}

fn folder(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

/// Write the CSS to a new file beside its target.
fn stage(
    job: &Job,
    css: &str,
    temp: PathBuf,
    made: &mut Vec<PathBuf>,
    temps: &mut Vec<PathBuf>,
) -> Result<(), Value> {
    let refuse = |_| output_error(&job.target);
    let missing: Vec<_> = folder(&job.target)
        .ancestors()
        .take_while(|p| !p.as_os_str().is_empty() && p.symlink_metadata().is_err())
        .map(Path::to_owned)
        .collect();
    made.extend(missing.into_iter().rev());
    fs::create_dir_all(folder(&job.target)).map_err(refuse)?;
    check_target(job)?;
    let mut file = fs::File::create_new(&temp).map_err(refuse)?;
    temps.push(temp);
    file.write_all(css.as_bytes()).map_err(refuse)
}

/// Write every file before replacing any target, so that a failure leaves the
/// targets as they were. Each rename replaces its target in one step, so that
/// nothing is written through a link.
fn write(jobs: &[Job], built: &[String]) -> Result<(), Value> {
    let (mut made, mut temps) = (Vec::new(), Vec::new());
    let mut done = jobs
        .iter()
        .zip(built)
        .enumerate()
        .try_for_each(|(n, (job, css))| {
            let name = format!(".kscript-css-{}-{n}.tmp", std::process::id());
            let temp = folder(&job.target).join(name);
            stage(job, css, temp, &mut made, &mut temps)
        });
    if done.is_ok() {
        done = jobs.iter().zip(&temps).try_for_each(|(job, temp)| {
            fs::rename(temp, &job.target).map_err(|_| output_error(&job.target))
        });
    }
    if done.is_err() {
        // Renamed files are gone already, and only empty folders are removed.
        for temp in &temps {
            let _ = fs::remove_file(temp);
        }
        for folder in made.iter().rev() {
            let _ = fs::remove_dir(folder);
        }
    }
    done
}

fn run(args: Vec<std::ffi::OsString>) -> Result<Vec<Value>, Value> {
    match env::var("KSCRIPT_ENV").as_deref() {
        Err(env::VarError::NotPresent) | Ok("dev" | "local" | "ci") => {}
        Ok("prod") => {
            return Err(error(
                "KS_TOOL_ENVIRONMENT",
                "Stylesheets are compiled in dev, local and ci.",
            ));
        }
        _ => return Err(error("KS_ENVIRONMENT", "Use prod, dev, local or ci.")),
    }
    let options = options(args)?;
    if let Some(target) = &options.components {
        return components(&options, target);
    }
    let mut jobs = jobs(&options)?;
    if options.keep {
        jobs.retain(|job| ours(&job.target));
    }
    // Every stylesheet compiles and every target is allowed before any write.
    let mut built = Vec::with_capacity(jobs.len());
    for job in &jobs {
        check_target(job)?;
        let css = compile(job, &options.vars)?;
        built.push(if options.keep {
            format!("{MADE}{css}")
        } else {
            css
        });
    }
    write(&jobs, &built)?;
    Ok(jobs
        .iter()
        .map(|job| json!({"source":shown(&job.source),"target":shown(&job.target)}))
        .collect())
}

/// File names are not trusted on a terminal.
fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1).collect::<Vec<_>>();
    let json_mode = args.last().is_some_and(|s| s == "--json");
    if json_mode {
        args.pop();
    }
    if args == ["--version"] {
        println!("kscript-css {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let human = !json_mode && std::io::stdout().is_terminal();
    match run(args) {
        Ok(files) => {
            if !human {
                println!("{}", json!({"schemaVersion":1,"result":{"files":files}}));
            } else if files.is_empty() {
                println!("No stylesheets found (files ending in .ks.css, .ks.scss or .ks.sass).");
            } else {
                for file in files {
                    println!(
                        "{} -> {}",
                        printable(file["source"].as_str().unwrap_or_default()),
                        printable(file["target"].as_str().unwrap_or_default())
                    );
                }
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            let status = if matches!(error["code"].as_str(), Some("KS_INPUT" | "KS_USAGE")) {
                2
            } else {
                3
            };
            if human {
                let place = error["file"].as_str().map_or_else(String::new, |file| {
                    format!("{}:{}  ", printable(file), error["line"])
                });
                eprintln!(
                    "Error  {}  {place}{}",
                    error["code"].as_str().unwrap_or_default(),
                    printable(error["message"].as_str().unwrap_or_default())
                );
            } else {
                println!("{}", json!({"schemaVersion":1,"diagnostics":[error]}));
            }
            ExitCode::from(status)
        }
    }
}
