// Developer-only, offline generators. A project may override source text,
// never the destination pattern or the set of operations.
mod app;
mod deploy;
mod edit;
mod fields;
mod kinds;
mod own;
mod plan;
mod sample;
mod templates;
mod words;
use crate::json::json;
use crate::{Result, modules, terminal};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env, fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};
use templates::{LOOKS, TEMPLATES};
pub(crate) use words::help;
#[cfg(feature = "ide")]
pub(crate) use words::{answer, attended};

fn invalid() -> Value {
    json!({"code":"KS_MAKE","message":"Use 'kscript make --list' or 'kscript help make'."})
}

fn conflict() -> Value {
    json!({"code":"KS_CREATE","message":"Refusing an existing, linked or inaccessible path. Check the template and output directories."})
}

fn exists(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(_) => Err(conflict()),
    }
}

fn project() -> Result<PathBuf> {
    let here = env::current_dir().map_err(|_| conflict())?;
    for dir in here.ancestors() {
        if modules::has_manifest(dir)? {
            if modules::regular(&dir.join("kscript.json"))?.is_file() {
                dir.to_str().ok_or_else(conflict)?;
                modules::app_main(dir)?;
                return Ok(dir.to_owned());
            }
            return Err(conflict());
        }
    }
    Err(json!({"code":"KS_PROJECT","message":"Run make inside a project with a kscript.json."}))
}

/// The folders and the last part of `blog/sidebar`.
fn leaf(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// The title and the camel name of the last part, and the file below the
/// folder of the kind, with the folders that were written.
fn names(input: &str) -> Result<(String, String, String)> {
    if input.len() > 128 || input.split('/').count() > 4 {
        return Err(invalid());
    }
    let mut file = String::new();
    let mut last = (String::new(), String::new());
    for part in input.split('/') {
        let (title, camel, name) = part_names(part)?;
        if !file.is_empty() {
            file.push('/');
        }
        file.push_str(&name);
        last = (title, camel);
    }
    Ok((last.0, last.1, file))
}

fn part_names(input: &str) -> Result<(String, String, String)> {
    if input.len() > 64
        || !input.starts_with(|ch: char| ch.is_ascii_alphabetic())
        || !input.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Err(invalid());
    }
    let mut title = input.to_owned();
    title[..1].make_ascii_uppercase();
    if title.len() >= 4
        && title.as_bytes()[..3].iter().all(u8::is_ascii_uppercase)
        && title.as_bytes()[3].is_ascii_digit()
    {
        return Err(
            json!({"code":"KS_MAKE","message":"The name begins with a money literal. Use a name like Api2User."}),
        );
    }
    let mut camel = input.to_owned();
    camel[..1].make_ascii_lowercase();
    let mut file = String::new();
    let bytes = input.as_bytes();
    for (i, &ch) in bytes.iter().enumerate() {
        if i > 0
            && ch.is_ascii_uppercase()
            && (bytes[i - 1].is_ascii_lowercase()
                || bytes[i - 1].is_ascii_digit()
                || bytes.get(i + 1).is_some_and(u8::is_ascii_lowercase))
        {
            file.push('-');
        }
        file.push(ch.to_ascii_lowercase().into());
    }
    if matches!(file.as_str(), "con" | "prn" | "aux" | "nul")
        || (file.len() == 4
            && (file.starts_with("com") || file.starts_with("lpt"))
            && file.as_bytes()[3].is_ascii_digit())
    {
        return Err(invalid());
    }
    Ok((title, camel, file))
}

// Validate every directory in order, even on a dry run. The same tree-stability
// assumption applies here as in the local module loader.
fn parents(root: &Path, name: &str, create: bool) -> Result<()> {
    let mut path = root.to_owned();
    for part in Path::new(name).parent().ok_or_else(invalid)?.iter() {
        path.push(part);
        if !exists(&path)? {
            if !create {
                break;
            }
            fs::create_dir(&path).map_err(|_| conflict())?;
        }
        if !modules::regular(&path)?.is_dir() {
            return Err(conflict());
        }
    }
    Ok(())
}

/// Where a file of this pattern goes: below the folder that `paths` of
/// kscript.json names for it, such as `"paths": {"models": "app/models"}`, or
/// below `dir` when `--dir` says so.
fn placed(root: &Path, pattern: &str, file: &str, dir: Option<&str>) -> Result<String> {
    let path = pattern.replace("{{file}}", file);
    let Some((folder, _)) = pattern.split_once("/{{file}}") else {
        return Ok(path);
    };
    let other = match dir {
        Some(dir) => Some(dir.to_owned()),
        None => moved(root, folder),
    };
    let Some(other) = other else {
        return Ok(path);
    };
    let other = other.trim_end_matches('/');
    if !below(other) {
        return Err(words::refused(
            "This is no folder of the project",
            "Write folders in letters, digits, - and _, such as app/models",
        ));
    }
    Ok(format!("{other}/{}", &path[folder.len() + 1..]))
}

/// The folder that `paths` names for a folder of a kind: its key is the last
/// part without `_`, so `models`, `components`, `migrations` or `mail`.
fn moved(root: &Path, folder: &str) -> Option<String> {
    let text = crate::jsonc::plain(fs::read_to_string(root.join("kscript.json")).ok()?);
    let manifest: Value = serde_json::from_str(&text).ok()?;
    let key = leaf(folder).trim_start_matches('_');
    manifest["paths"][key].as_str().map(str::to_owned)
}

/// The folder of `models`, `policies` and the like in this project. One of
/// `paths` that leads elsewhere counts for nothing here, and `make` refuses it
/// where it would write.
fn folder(root: &Path, usual: &str) -> String {
    moved(root, usual)
        .filter(|other| below(other.trim_end_matches('/')))
        .unwrap_or_else(|| usual.to_owned())
}

/// Plain folders below the project.
fn below(folders: &str) -> bool {
    let plain = |part: &str| {
        !matches!(part, "" | "." | "..")
            && part.len() <= 64
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    };
    folders.split('/').count() <= 6 && folders.split('/').all(plain)
}

/// The template of the project for this type, if there is one.
fn custom(root: &Path, kind: &str) -> Result<Option<String>> {
    let template = format!("_templates/{kind}.kscript");
    parents(root, &template, false)?;
    let path = root.join(&template);
    if !exists(&path)? {
        return Ok(None);
    }
    let meta = modules::regular(&path)?;
    if !meta.is_file() || meta.len() > 65536 {
        return Err(invalid());
    }
    fs::read_to_string(path).map(Some).map_err(|_| conflict())
}

fn generate(
    root: &Path,
    kind: &str,
    args: &[String],
    force: bool,
    dir: Option<&str>,
    flags: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    if kind == "templates" {
        for &(key, _, _, source) in TEMPLATES.iter().chain(&LOOKS) {
            if args.is_empty() || args.iter().any(|a| a == key) {
                files.insert(format!("_templates/{key}.kscript"), source.to_owned());
            }
        }
        if !args.is_empty() && files.len() != args.len() {
            return Err(invalid());
        }
    } else {
        let (kind, args) = match args {
            [input, flag, place] if kind == "component" && flag == "--for" => {
                let look = LOOKS
                    .iter()
                    .find(|t| t.0.strip_prefix("component-") == Some(place));
                let kind = match (place.as_str(), look) {
                    ("page", _) => kind,
                    (_, Some(look)) => look.0,
                    _ => return Err(invalid()),
                };
                (kind, std::slice::from_ref(input))
            }
            _ => (kind, args),
        };
        let &(_, pattern, _, source) = TEMPLATES
            .iter()
            .chain(&LOOKS)
            .find(|t| t.0 == kind)
            .ok_or_else(invalid)?;
        // One file of its kind needs no name. The editor asks for one anyway.
        let input = match args {
            [input] => input.as_str(),
            [] if !pattern.contains("{{file}}") => "Only",
            _ => return Err(invalid()),
        };
        let own = custom(root, kind)?;
        let custom = own.is_some();
        let body = own.unwrap_or_else(|| source.to_owned());
        let named = kind == "env" && !custom && modules::selected_pin(root, "kscript/run")?;
        let typed = kind == "config" && !custom && modules::selected_pin(root, "kscript/settings")?;
        // Names only: a value of someone's own machine goes into .env.
        if typed && !exists(&root.join(".env.example"))? {
            let names = "PORT=\nMAIL_FROM=\nDATABASE_URL=\n";
            files.insert(".env.example".to_owned(), names.to_owned());
        }
        for input in input.split(',') {
            if files.len() >= 32 {
                return Err(invalid());
            }
            let (title, camel, file) = names(input)?;
            if kind == "env" && file.len() > 63 {
                return Err(invalid());
            }
            let path = placed(root, pattern, &file, dir)?;
            let file = leaf(&file).to_owned();
            // Keep the Docker form for slugs that cannot be builder identifiers.
            let template = if named
                && !file.contains('-')
                && crate::syntax::parse(&format!("let {file} = 0")).is_ok()
            {
                include_str!("make/stubs/named-env.kscript")
            } else if typed {
                include_str!("make/stubs/settings-config.kscript")
            } else {
                &body
            };
            let rendered = filled(kind, template, &title, flags)?
                .replace("{{Name}}", &title)
                .replace("{{name}}", &camel)
                .replace("{{file}}", &file);
            if files.insert(path, rendered).is_some() {
                return Err(invalid());
            }
        }
    }
    for name in files.keys() {
        parents(root, name, false)?;
        if exists(&root.join(name))? && !(force && modules::regular(&root.join(name))?.is_file()) {
            return Err(conflict());
        }
    }
    Ok(files)
}

/// The cron line that runs every `span`, such as `5m`, `6h` or `1d`. Only a
/// time that divides its hour or day repeats evenly.
fn cron(span: &str) -> Result<String> {
    let number = span.get(..span.len().saturating_sub(1)).unwrap_or_default();
    let number = number.parse::<u32>().ok().filter(|n| *n > 0);
    let line = match (number, span.chars().last()) {
        (Some(1), Some('m')) => Some("* * * * *".to_owned()),
        (Some(n), Some('m')) if n < 60 && 60 % n == 0 => Some(format!("*/{n} * * * *")),
        (Some(1), Some('h')) => Some("0 * * * *".to_owned()),
        (Some(n), Some('h')) if n < 24 && 24 % n == 0 => Some(format!("0 */{n} * * *")),
        (Some(1), Some('d')) => Some("0 0 * * *".to_owned()),
        _ => None,
    };
    line.ok_or_else(|| {
        words::bad_word(
            span,
            "No cron line repeats evenly after this time",
            "Write a time such as 1m, 5m, 15m, 1h, 6h or 1d",
        )
    })
}

/// The placeholders that a flag fills, each with what it holds without one.
fn filled(
    kind: &str,
    template: &str,
    title: &str,
    flags: &BTreeMap<String, String>,
) -> Result<String> {
    let word = |flag: &str, usual: String| {
        let value = flags.get(flag).cloned().unwrap_or(usual);
        // It goes between quotes, or on a line of its own.
        if value.len() > 200 || value.chars().any(|c| c.is_control() || "\"'\\".contains(c)) {
            return Err(words::bad_word(
                &value,
                "This flag takes no quote, backslash or line break",
                "Write plain text",
            ));
        }
        Ok(value)
    };
    let mut text = template
        .replace("{{title}}", &word("--title", title.to_owned())?)
        .replace("{{layout}}", &word("--layout", "default".into())?);
    if let Some(span) = flags.get("--every") {
        let usual = "\"*/10 * * * *\"";
        if !text.contains(usual) {
            return Err(words::bad_word(
                span,
                "This project's own template takes no --every",
                "Change the cron line of the file",
            ));
        }
        text = text.replace(usual, &format!("\"{}\"", cron(span)?));
    }
    if kind == "document" {
        let look = word("--template", "article".into())?;
        if !["article", "report", "new"].contains(&look.as_str()) {
            let help = "Use article, report or new";
            return Err(words::bad_word(&look, "Unknown template", help));
        }
        text = text.replace("{{template}}", &look);
    }
    if kind == "mail" {
        let vars = word("--vars", "name".into())?;
        let vars: Vec<_> = vars.split(',').map(str::trim).collect();
        let plain = |v: &str| {
            v.starts_with(|c: char| c.is_ascii_lowercase())
                && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && v != "to"
        };
        if let Some(bad) = vars.iter().find(|v| !plain(v)) {
            let help = "Write names such as name,day";
            return Err(words::bad_word(bad, "This is no field of a mail", help));
        }
        let body: String = vars.iter().map(|v| format!("<p>{{{v}}}</p>")).collect();
        let fields: Vec<_> = vars.iter().map(|v| format!("    {v}: string")).collect();
        text = text
            .replace("{{subject}}", &word("--subject", title.to_owned())?)
            .replace("{{body}}", &body)
            .replace("{{fields}}", &fields.join("\n"));
    }
    Ok(text)
}

/// Writes the files, over those that are there when `force` says so.
fn write_over(root: &Path, files: &BTreeMap<String, String>, force: bool) -> Result<()> {
    let mut new = files.clone();
    if force {
        for (name, source) in files {
            if exists(&root.join(name))? {
                plan::replace(root, name, source)?;
                new.remove(name);
            }
        }
    }
    write(root, &new)
}

pub(crate) fn write(root: &Path, files: &BTreeMap<String, String>) -> Result<()> {
    let mut created = Vec::new();
    for (name, source) in files {
        let path = root.join(name);
        let result = parents(root, name, true).and_then(|()| {
            let mut file = fs::File::create_new(&path).map_err(|_| conflict())?;
            created.push(path);
            file.write_all(source.as_bytes()).map_err(|_| conflict())
        });
        if let Err(error) = result {
            for path in created {
                let _ = fs::remove_file(path);
            }
            return Err(error);
        }
    }
    Ok(())
}

/// One file for a target, and no template with a name.
fn deploys(kind: &str) -> bool {
    matches!(kind, "docker" | "deploy")
}

pub(crate) fn run(args: &[String], human: bool) -> Result<Value> {
    if args.is_empty() || args == ["--list"] {
        let mut templates:Vec<_>=TEMPLATES.iter().map(|(key,path,description,_)|json!({"type":key,"path":path,"description":description})).collect();
        if let Ok(root) = project() {
            for (kind, path) in own::listed(&root) {
                templates.push(
                    json!({"type":kind,"path":path,"description":"A template of this project"}),
                );
            }
        }
        return Ok(
            json!({"templates":templates,"projects":["app","lib"],"profiles":["web","api","fullstack","desktop","issues"]}),
        );
    }
    let [kind, rest @ ..] = args else {
        return Err(invalid());
    };
    if kind == "app" {
        return app::run(rest, human);
    }
    if kind == "project" {
        let (dir, profile) = match rest {
            [dir] => (dir, "app"),
            [dir, flag] => (dir, flag.strip_prefix("--").ok_or_else(invalid)?),
            _ => return Err(invalid()),
        };
        return crate::starters::create(profile, Path::new(dir), false);
    }
    if kind != "templates" && !deploys(kind) && !TEMPLATES.iter().any(|t| t.0 == kind) {
        return own::run(&project()?, kind, rest)?.ok_or_else(invalid);
    }
    let root = project()?;
    if deploys(kind) {
        return deploy::run(&root, kind, rest, human);
    }
    if kind == "templates" || kind == "component" && rest.iter().any(|s| s == "--for") {
        let dry = rest.iter().any(|s| s == "--dry-run");
        let force = rest.iter().any(|s| s == "--force");
        let names: Vec<_> = rest
            .iter()
            .filter(|s| !matches!(s.as_str(), "--dry-run" | "--force"))
            .cloned()
            .collect();
        return samples(&root, kind, &names, dry, force, None, &BTreeMap::new());
    }
    let mut words = words::Words::parse(kind, rest)?;
    let single = TEMPLATES
        .iter()
        .any(|t| t.0 == kind && !t.1.contains("{{file}}"));
    // A flag that fills a placeholder of the one file.
    let filled = |f: &String| f == "--force" || f == "--every";
    if single && words.name.is_none() && words.flags.keys().all(filled) {
        return samples(
            &root,
            kind,
            &[],
            words.dry,
            words.has("--force"),
            None,
            &words.flags,
        );
    }
    words.ask(human)?;
    let made = kinds::plan(&root, &words).and_then(|plan| match plan {
        Some(plan) => plan.finish(&root, &words, human),
        None => samples(
            &root,
            kind,
            words.name.as_slice(),
            words.dry,
            words.has("--force"),
            words.value("--dir"),
            &words.flags,
        ),
    });
    made.map_err(|mut e| {
        // The path of a file as the user knows it, from the project.
        if let Some(file) = e["file"].as_str().map(PathBuf::from)
            && file.is_relative()
        {
            e["file"] = json!(root.join(file));
        }
        e
    })
}

/// Files with the plain text of a template.
fn samples(
    root: &Path,
    kind: &str,
    names: &[String],
    dry: bool,
    force: bool,
    dir: Option<&str>,
    flags: &BTreeMap<String, String>,
) -> Result<Value> {
    let files = generate(root, kind, names, force, dir, flags)?;
    // With `--add` the libraries come first, checked in a copy of the project.
    if flags.contains_key("--add") {
        let mut words = words::Words::parse(kind, &["--add".to_owned()])?;
        words.dry = dry;
        if force {
            words.flags.insert("--force".into(), String::new());
        }
        let plan = plan::Plan {
            new: files,
            alone: true,
            written: vec![],
            ..plan::Plan::default()
        };
        return plan.finish(root, &words, false);
    }
    if !dry {
        write_over(root, &files, force)?;
    }
    let mut result =
        json!({"directory":root,"files":files.keys().collect::<Vec<_>>(),"dryRun":dry});
    if dry {
        result["preview"] = json!(files);
    }
    // Nothing is installed here, so say what the file needs.
    let mut missing = vec![];
    for name in [
        "kscript/component",
        "kscript/database",
        "kscript/desktop",
        "kscript/docker",
        "kscript/document",
        "kscript/html",
        "kscript/job",
        "kscript/mail",
        "kscript/migration",
        "kscript/orm",
        "kscript/queue",
        "kscript/terminal",
        "kscript/view",
    ] {
        let import = format!("import \"{name}\"");
        let wanted = files.values().any(|source| source.contains(&import));
        if wanted && !modules::depends(root, name)? {
            missing.push(name);
        }
    }
    if !missing.is_empty() {
        result["missing"] = json!(missing);
    }
    Ok(result)
}

pub(crate) fn display(result: &Value) {
    if result["templates"].is_array() {
        println!(
            "KScript Make\n\n  kscript make TYPE NAME [name:type ...] [--dry-run]\n  kscript make model Book title:string pages:int --all\n  kscript make route /about --view About\n  kscript make component NAME --for window|terminal|document\n  kscript make app DIR [--web|--api|--fullstack|--desktop|--issues]\n  kscript make docker\n  kscript make deploy --to server\n  kscript make lib NAME DIR\n"
        );
        for item in result["templates"].as_array().into_iter().flatten() {
            let text = |key: &str| terminal::clean(item[key].as_str().unwrap_or_default());
            println!(
                "  {:<13} {:<48} {}",
                text("type"),
                text("description"),
                text("path").replace("{{file}}", "…")
            );
        }
        #[cfg(feature = "ide")]
        println!(
            "\nPages to sign up and sign in\n\n  kscript make auth [--api] [--passkeys] [--add]"
        );
        return;
    }
    if let Some(files) = result["files"].as_array() {
        for path in files.iter().filter_map(Value::as_str) {
            if let Some(source) = result["preview"][path].as_str() {
                println!("Would create  {path}");
                for line in source.lines() {
                    println!("  {}", terminal::clean(line));
                }
            } else if result["dryRun"] == true {
                println!("Would create  {}", terminal::clean(path));
            } else {
                println!("Created  {}", terminal::clean(path));
            }
        }
    }
    for name in result["missing"].as_array().into_iter().flatten() {
        println!("Add first  kscript lib add {}", name.as_str().unwrap_or(""));
    }
    let dry = result["dryRun"] == true;
    for item in result["changed"].as_array().into_iter().flatten() {
        let file = terminal::clean(item["file"].as_str().unwrap_or_default());
        let lines = item["lines"].as_array().map_or(&[][..], Vec::as_slice);
        match item["routes"].as_u64() {
            Some(1) if !dry => println!("Added a route to {file}"),
            Some(n) if n > 1 && !dry => println!("Added {n} routes to {file}"),
            _ if dry => println!("Would change  {file}"),
            _ => println!("Changed  {file}"),
        }
        for line in lines.iter().filter(|_| dry) {
            let text = terminal::clean(line["text"].as_str().unwrap_or_default());
            println!("  {}  {text}", line["line"]);
        }
    }
    let texts = |key: &str| {
        let items = result[key].as_array().into_iter().flatten();
        items
            .filter_map(Value::as_str)
            .map(terminal::clean)
            .collect::<Vec<_>>()
    };
    if result["changed"].is_array() {
        for note in texts("notes") {
            println!("{note}");
        }
        for step in texts("next") {
            println!("Next: {step}");
        }
        return;
    }
    // A starter that needs grants names them. Creating it grants nothing.
    let texts = |key: &str| {
        let items = result[key].as_array().into_iter().flatten();
        items.filter_map(Value::as_str).collect::<Vec<_>>()
    };
    if !texts("grants").is_empty() {
        println!("\nNeeds to run  {}", texts("grants").join("  "));
        println!("Allowed by its kscript.json");
        for (right, names) in result["delegated"].as_object().into_iter().flatten() {
            let names = names.as_array().into_iter().flatten();
            let names: Vec<_> = names.filter_map(Value::as_str).collect();
            println!("  {right}: {}", terminal::clean(&names.join(", ")));
        }
        for (key, values) in result["http"].as_object().into_iter().flatten() {
            println!("  http.{key}: {}", terminal::clean(&values.to_string()));
        }
        println!("Check it offline");
        for step in texts("next") {
            println!("  {step}");
        }
    }
}
