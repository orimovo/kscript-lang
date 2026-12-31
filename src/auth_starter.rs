//! `kscript make auth`: the pages to sign up and sign in, as files of the
//! project. The catalogue has their text. The rights they get are fixed here.
use super::*;
use crate::catalogue::Catalogue;
use change::missing;

const ENTRY: &str = "main.kscript";
const CONNECT: &str = "bootstrap { routes(\"auth.kscript\") }\n";
/// `passkeyPolicy` of kscript/auth. A browser runs public/passkey.js with it.
const SCRIPT: &str = "default-src 'none'; script-src 'self'; connect-src 'self'; frame-ancestors 'none'; form-action 'self'; base-uri 'none'";

/// The part between the marks is for `--api`. The marks go away.
fn chosen(text: &str, api: bool) -> String {
    let mut keep = true;
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        match line.trim() {
            "// make:api" | "<!-- make:api -->" => keep = api,
            "// make:end" | "<!-- make:end -->" => keep = true,
            _ if keep => out.push_str(line),
            _ => {}
        }
    }
    out
}

/// Refuses a name that is taken, and a link anywhere on the way to it.
fn free(root: &Path, name: &str) -> Result<()> {
    let taken = |path: &Path| {
        let mut e = error(
            "KS_CREATE",
            "Nothing was made. A file or a link is in the way",
        );
        e["file"] = json!(path);
        e["help"] = json!("Move or rename it, then run kscript make auth again.");
        e
    };
    let mut path = root.to_owned();
    for part in Path::new(name).parent().into_iter().flatten() {
        path.push(part);
        match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            _ if regular(&path).is_ok_and(|meta| meta.is_dir()) => {}
            _ => return Err(taken(&path)),
        }
    }
    let path = root.join(name);
    match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        _ => Err(taken(&path)),
    }
}

/// What this run has made. Dropped before `keep`, it removes that again.
struct Made {
    root: PathBuf,
    paths: Vec<PathBuf>,
    /// The manifest and the selection as they were.
    old: Vec<(PathBuf, Option<String>)>,
}

impl Made {
    fn new(root: &Path) -> Result<Self> {
        let mut old = vec![];
        for name in [MANIFEST, SELECTION] {
            let path = root.join(name);
            let text = match path.symlink_metadata() {
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                _ => Some(read(&path, &mut 65536)?),
            };
            old.push((path, text));
        }
        let (root, paths) = (root.to_owned(), vec![]);
        Ok(Self { root, paths, old })
    }

    fn file(&mut self, name: &str, text: &str) -> Result<()> {
        let mut folder = self.root.clone();
        for part in Path::new(name).parent().into_iter().flatten() {
            folder.push(part);
            if fs::create_dir(&folder).is_ok() {
                self.paths.push(folder.clone());
            } else if !regular(&folder)?.is_dir() {
                return Err(denied());
            }
        }
        let path = self.root.join(name);
        let mut file = fs::File::create_new(&path).map_err(|_| denied())?;
        self.paths.push(path);
        file.write_all(text.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|_| error("KS_WRITE", "Cannot write a file of the project"))
    }

    fn keep(mut self) {
        self.paths.clear();
        self.old.clear();
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        for (path, text) in self.old.drain(..) {
            let _ = match text {
                Some(text) => commit_lock(&path, &text),
                None => fs::remove_file(&path).map_err(|_| denied()),
            };
        }
        // Neither call follows a link, and a folder goes only when it is empty.
        for path in self.paths.iter().rev() {
            let _ = fs::remove_file(path).or_else(|_| fs::remove_dir(path));
        }
    }
}

/// What changes in kscript.json. A value that is there and says something else
/// stays, and the person reads which line to change.
struct Settings {
    data: Value,
    added: Vec<String>,
    differs: Vec<String>,
}

impl Settings {
    fn set(&mut self, path: &[&str], value: Value) {
        let line = format!("{}: {value}", path.join("."));
        let (last, parents) = path.split_last().unwrap();
        let mut at = &mut self.data;
        for part in parents {
            if at[*part].is_null() {
                at[*part] = json!({});
            }
            at = &mut at[*part];
            if !at.is_object() {
                return self.differs.push(line);
            }
        }
        let there = &mut at[*last];
        let holds = match (there.as_array(), value.as_array()) {
            (Some(has), Some(wants)) => wants.iter().all(|want| has.contains(want)),
            _ => *there == value,
        };
        if there.is_null() {
            *there = value;
            self.added.push(line);
        } else if !holds {
            self.differs.push(line);
        }
    }

    /// The object of a package, wherever the project declares it.
    fn allow(&mut self, id: &str, right: &str) {
        let field = match self.data["devDependencies"].get(id) {
            Some(_) => "devDependencies",
            None => "dependencies",
        };
        self.set(&[field, id, right], json!(true));
    }
}

/// The packages the pages import.
fn imports(files: &BTreeMap<String, String>) -> VecDeque<String> {
    let mut found = VecDeque::new();
    for line in files.values().flat_map(|text| text.lines()) {
        let id = line
            .strip_prefix("import \"kscript/")
            .and_then(|rest| rest.split_once('"'))
            .map(|(name, _)| format!("kscript/{name}"));
        if let Some(id) = id
            && !found.contains(&id)
        {
            found.push_back(id);
        }
    }
    found
}

fn project() -> Result<PathBuf> {
    let here = env::current_dir().map_err(|_| denied())?;
    for dir in here.ancestors() {
        if has_manifest(dir)? {
            return Ok(dir.to_owned());
        }
    }
    let mut e = error("KS_PROJECT", "This folder is in no project");
    e["help"] =
        json!("Run kscript make app my-site, go into that folder, and run kscript make auth.");
    Err(e)
}

/// A yes at a terminal, after what the pages bring along is shown.
fn agreed(packages: &[Value], lines: &[String]) -> Result<bool> {
    if !crate::make::attended() {
        return Ok(false);
    }
    println!("The pages need this in the project.");
    for item in packages {
        let text = |key: &str| crate::terminal::clean(item[key].as_str().unwrap_or_default());
        println!("  {} {}", text("package"), text("version"));
    }
    for line in lines {
        println!("  {}", crate::terminal::clean(line));
    }
    let typed = crate::make::answer("Add them to the project? [y/N] ")?;
    Ok(typed.is_some_and(|t| t.eq_ignore_ascii_case("y") || t.eq_ignore_ascii_case("yes")))
}

pub(crate) fn make(args: &[String], human: bool) -> Result<Value> {
    let (mut api, mut passkeys, mut dry, mut add) = (false, false, false, false);
    for arg in args {
        let flag = match arg.as_str() {
            "--api" => &mut api,
            "--passkeys" => &mut passkeys,
            "--dry-run" => &mut dry,
            "--add" => &mut add,
            _ => return Err(crate::usage()),
        };
        if std::mem::replace(flag, true) {
            return Err(crate::usage());
        }
    }
    let root = project()?;
    let app = Package::load(root.clone(), None, PathBuf::new())?;
    let omit: Vec<_> = app.selection(false)?.into_iter().collect();
    let catalogue = Catalogue::load()?;
    let folder = if passkeys { "passkeys" } else { "password" };
    let mut names = vec!["auth.kscript", "auth-views.kscript", "auth.test.kscript"];
    if passkeys {
        names.push("public/passkey.js");
    }
    let mut files = BTreeMap::new();
    for name in names {
        let text = catalogue
            .file(&format!("_starter/auth/{folder}/{name}"))
            .map_err(|_| {
                error(
                    "KS_CATALOG",
                    "This library catalogue has no sign-in pages. Install a newer one",
                )
            })?;
        let text = chosen(text, api);
        // As `kscript fmt` would have it, also from an older catalogue.
        let text = match name.ends_with(".kscript") {
            true => syntax::format(&text).unwrap_or(text),
            false => text,
        };
        files.insert(name.to_owned(), text);
    }
    let mut settings = Settings {
        data: install::manifest(&root, &app)?,
        added: vec![],
        differs: vec![],
    };
    let mut packages = vec![];
    let mut kept = vec![];
    let mut bytes = vec![];
    let mut queue = imports(&files);
    // As `lib add` would: in the form that the project uses.
    let without_path = super::newest_libraries::without_path(&app);
    let mut seen = BTreeSet::new();
    while let Some(id) = queue.pop_front() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let release = install::Release::read(&catalogue, &id)?;
        if app.dependencies.contains_key(&id) {
            kept.push(id);
            continue;
        }
        release.compiler()?;
        packages.push(json!({"package": id, "version": release.info["version"]}));
        queue.extend(install::shares(&release.info).cloned());
        let mut declaration = release.declaration();
        if without_path
            && id.starts_with("kscript/")
            && let Some(offer) = super::newest_libraries::of(&id, release.version())
        {
            super::newest_libraries::installable(&app.root, &id, &offer)?;
            declaration
                .as_object_mut()
                .ok_or_else(manifest_error)?
                .remove("path");
            declaration["pin"] = offer.pin();
            settings.data["dependencies"][&id] = declaration;
            continue;
        }
        let place = declaration["path"].as_str().ok_or_else(manifest_error)?;
        free(&root, place)?;
        for (name, text) in release.files()? {
            bytes.push((format!("{place}/{name}"), text.to_owned()));
        }
        settings.data["dependencies"][&id] = declaration;
    }
    settings.allow("kscript/auth", "service");
    settings.allow("kscript/routes", "listen");
    settings.set(&["http", "referrerPolicy"], json!(["same-origin"]));
    if passkeys {
        settings.set(&["http", "contentSecurityPolicy"], json!([SCRIPT]));
    }
    // Sign-in at http://localhost counts only in a development environment.
    let environments = settings.data["environments"].as_object();
    let other = environments
        .into_iter()
        .flatten()
        .any(|(name, spec)| name != "local" && spec["default"] == true);
    match other {
        true => settings.set(&["environments", "local"], json!({})),
        false => settings.set(&["environments", "local", "default"], json!(true)),
    }
    // A project without a program gets one. A program of the person's own stays.
    let main = match app.entry.strip_prefix(&root) {
        Ok(entry) if !entry.as_os_str().is_empty() => entry.to_string_lossy().into_owned(),
        _ => ENTRY.to_owned(),
    };
    let connect = if missing(&root.join(&main)) {
        // The program would take the place of a page.
        if files.keys().any(|name| name.eq_ignore_ascii_case(&main)) {
            let mut e = error(
                "KS_CREATE",
                "Nothing was made. The main of the project has the name of a page",
            );
            e["file"] = json!(root.join(&main));
            e["help"] = json!(
                "Name another file as main in kscript.json, such as main.kscript, then run kscript make auth again."
            );
            return Err(e);
        }
        files.insert(main.clone(), CONNECT.to_owned());
        settings.set(&["main"], json!(main));
        Value::Null
    } else {
        json!({"file": main, "line": CONNECT.trim_end()})
    };
    for name in files.keys() {
        free(&root, name)?;
    }
    // As with every generator, packages and rights come only after a yes.
    let nothing = packages.is_empty() && settings.added.is_empty();
    if !(nothing || dry || add || human && agreed(&packages, &settings.added)?) {
        let mut e = error(
            "KS_MAKE",
            "Nothing was made. The pages need packages and rights",
        );
        e["help"] =
            json!("Run the command again with --add. With --dry-run it shows what it would add.");
        e["libraries"] = json!(packages);
        e["manifest"] = json!(settings.added);
        return Err(e);
    }
    if !dry {
        let mut made = Made::new(&root)?;
        for (name, text) in bytes.iter().map(|(n, t)| (n, t)).chain(&files) {
            made.file(name, text)?;
        }
        let checked = install::publish(&root, &settings.data, &omit).and_then(|()| {
            // The pages as a program would list them.
            let program = syntax::parse(CONNECT)?;
            let modules = load_with(&root.join("auth.test.kscript"), Some(program), false)?;
            crate::compiler::compile(&modules).map(|_| ())
        });
        checked.map_err(|mut e| {
            let older = match kept.is_empty() {
                true => String::new(),
                false => format!(
                    " The project keeps its own copies of {}. One of them may be too old.",
                    kept.join(", ")
                ),
            };
            let help = e["help"].as_str().map(|h| format!(" {h}"));
            e["help"] = json!(format!(
                "Nothing was changed.{older}{}",
                help.unwrap_or_default()
            ));
            e
        })?;
        made.keep();
    }
    let mut run = format!("kscript serve {main} --service local");
    if passkeys {
        run.push_str(" --public public");
    }
    Ok(json!({
        "directory": root,
        "files": files.keys().collect::<Vec<_>>(),
        "packages": packages,
        "kept": kept,
        "manifest": settings.added,
        "change": settings.differs,
        "connect": connect,
        "next": [format!("kscript lock {main}"), run],
        "origin": settings.data["http"]["origin"].is_string(),
        "dryRun": dry
    }))
}

pub(crate) fn display(result: &Value) {
    let clean = crate::terminal::clean;
    let dry = result["dryRun"] == true;
    let list = |key: &str| {
        let items = result[key].as_array().into_iter().flatten();
        let texts = items.filter_map(Value::as_str).map(clean);
        texts.collect::<Vec<_>>()
    };
    let verb = if dry { "Would create" } else { "Created" };
    for file in list("files") {
        println!("{verb}  {file}");
    }
    let verb = if dry { "Would add" } else { "Added" };
    for item in result["packages"].as_array().into_iter().flatten() {
        let text = |key: &str| clean(item[key].as_str().unwrap_or_default());
        println!("{verb}  {} {}", text("package"), text("version"));
    }
    if !list("manifest").is_empty() {
        println!("\n{verb} to kscript.json");
        for line in list("manifest") {
            println!("  {line}");
        }
    }
    if !list("change").is_empty() {
        println!("\nChange this in kscript.json yourself. It says something else now");
        for line in list("change") {
            println!("  {line}");
        }
    }
    if let Some(line) = result["connect"]["line"].as_str() {
        let file = clean(result["connect"]["file"].as_str().unwrap_or_default());
        println!("\nAdd this to {file}, or the routes part to the block it has");
        println!("  {line}");
    }
    println!("\nThen run");
    for line in list("next") {
        println!("  {line}");
    }
    if result["origin"] != true {
        println!(
            "\nBefore the first build, set the address of your site in kscript.json\n  http.origin: \"https://shop.example\"\nAfter a change in kscript.json, run\n  kscript lib get\n  kscript lock"
        );
    }
}
