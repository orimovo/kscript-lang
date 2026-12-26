// Developer-only, offline generators. A project may override source text,
// never the destination pattern or the set of operations.
mod app;
mod deploy;
mod edit;
mod fields;
mod kinds;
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
use templates::{LOOK, TEMPLATES};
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

fn names(input: &str) -> Result<(String, String, String)> {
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

fn generate(root: &Path, kind: &str, args: &[String]) -> Result<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    if kind == "templates" {
        for &(key, _, _, source) in TEMPLATES.iter().chain([&LOOK]) {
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
                let kind = match place.as_str() {
                    "page" => kind,
                    "window" => LOOK.0,
                    _ => return Err(invalid()),
                };
                (kind, std::slice::from_ref(input))
            }
            _ => (kind, args),
        };
        let &(_, pattern, _, source) = TEMPLATES
            .iter()
            .chain([&LOOK])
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
            let path = pattern.replace("{{file}}", &file);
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
            let rendered = template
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
        if exists(&root.join(name))? {
            return Err(conflict());
        }
    }
    Ok(files)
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
        let templates:Vec<_>=TEMPLATES.iter().map(|(key,path,description,_)|json!({"type":key,"path":path,"description":description})).collect();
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
        return Err(invalid());
    }
    let root = project()?;
    if deploys(kind) {
        return deploy::run(&root, kind, rest, human);
    }
    if kind == "templates" || kind == "component" && rest.iter().any(|s| s == "--for") {
        let dry = rest.iter().any(|s| s == "--dry-run");
        let names: Vec<_> = rest.iter().filter(|s| *s != "--dry-run").cloned().collect();
        return samples(&root, kind, &names, dry, None);
    }
    let mut words = words::Words::parse(kind, rest)?;
    let single = TEMPLATES
        .iter()
        .any(|t| t.0 == kind && !t.1.contains("{{file}}"));
    if single && words.name.is_none() && words.flags.is_empty() {
        return samples(&root, kind, &[], words.dry, None);
    }
    if kind == "schedule"
        && let Some(every) = words.value("--every")
    {
        if let Some(name) = words.name.as_deref() {
            let help = "Example: kscript make schedule --every 10m";
            let text = "The one schedule.kscript takes no name";
            return Err(words::bad_word(name, text, help));
        }
        let cron = cron_every(every)?;
        return samples(&root, kind, &[], words.dry, Some(cron));
    }
    words.ask(human)?;
    let made = kinds::plan(&root, &words).and_then(|plan| match plan {
        Some(plan) => plan.finish(&root, &words, human),
        None => samples(&root, kind, words.name.as_slice(), words.dry, None),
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

/// The calendar times that come again after this long. A cron line can only say
/// a time that divides the hour or the day.
fn cron_every(every: &str) -> Result<String> {
    let at = every.len().saturating_sub(1);
    let minutes = every.get(..at).zip(every.get(at..)).and_then(|(n, unit)| {
        let each = match unit {
            "m" => 1,
            "h" => 60,
            "d" => 1440,
            _ => return None,
        };
        n.parse::<u32>().ok()?.checked_mul(each)
    });
    Ok(match minutes {
        Some(m @ 1..60) if 60 % m == 0 => format!("*/{m} * * * *"),
        Some(60) => "0 * * * *".to_owned(),
        Some(1440) => "0 0 * * *".to_owned(),
        Some(m @ 120..1440) if m % 60 == 0 && 1440 % m == 0 => {
            format!("0 */{} * * *", m / 60)
        }
        _ => {
            let help = "Write a time that divides the hour or the day, such as 5m, 15m, 2h or 1d";
            return Err(words::bad_word("--every", every, help));
        }
    })
}

/// Files with the plain text of a template.
fn samples(
    root: &Path,
    kind: &str,
    names: &[String],
    dry: bool,
    cron: Option<String>,
) -> Result<Value> {
    let mut files = generate(root, kind, names)?;
    if let Some(cron) = cron {
        for source in files.values_mut() {
            *source = source.replace("*/10 * * * *", &cron);
        }
    }
    if !dry {
        write(root, &files)?;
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
        "kscript/job",
        "kscript/queue",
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
            "KScript Make\n\n  kscript make TYPE NAME [name:type ...] [--dry-run]\n  kscript make model Book title:string pages:int --all\n  kscript make route /about --view About\n  kscript make component NAME --for window\n  kscript make app DIR [--web|--api|--fullstack|--desktop|--issues]\n  kscript make docker\n  kscript make deploy --to server\n  kscript make lib NAME DIR\n"
        );
        for &(key, path, description, _) in TEMPLATES {
            println!(
                "  {key:<13} {description:<48} {}",
                path.replace("{{file}}", "…")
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
                println!("Would create  {path}");
            } else {
                println!("Created  {path}");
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
