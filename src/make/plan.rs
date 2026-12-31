//! Every file of one command is made in a private copy of the project first.
//! Only what compiles there is written, all of it or nothing.
use super::words::{answer, attended, refused};
use super::*;
use std::{
    process::Stdio,
    sync::{
        Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

/// What the generated code imports. No other package gets a right from here.
const PACKAGES: [&str; 33] = [
    "kscript/desktop",
    "kscript/document",
    "kscript/mail",
    "kscript/terminal",
    "kscript/job",
    "kscript/queue",
    "kscript/auth",
    "kscript/component",
    "kscript/convert",
    "kscript/database",
    "kscript/docker",
    "kscript/fly",
    "kscript/html",
    "kscript/http",
    "kscript/json",
    "kscript/kubernetes",
    "kscript/middleware",
    "kscript/migration",
    "kscript/orm",
    "kscript/policy",
    "kscript/query",
    "kscript/router",
    "kscript/routes",
    "kscript/run",
    "kscript/server",
    "kscript/service",
    "kscript/shared",
    "kscript/sql",
    "kscript/systemd",
    "kscript/test",
    "kscript/test-app",
    "kscript/view",
    "kscript/web",
];
const LIBRARIES: &str = "kscript.libs.lock";
const MANIFEST: &str = "kscript.json";
const LOCKS: [(&str, &[&str]); 2] = [
    ("kscript.lock", &["lock"]),
    ("kscript.dev.lock", &["lock", "--env", "dev"]),
];
/// How the folder of a copy begins, and the file that a running command holds.
const STAGE: &str = "kscript-make-";
const HELD: &str = ".held";

/// How many names this process has taken.
static NEXT: AtomicUsize = AtomicUsize::new(0);

/// The name of a copy. A process id is not enough: containers that share the
/// temporary folder give out the same ones, and a removal under way takes a
/// folder by name.
fn name(number: usize) -> String {
    static STARTED: OnceLock<u128> = OnceLock::new();
    let started = STARTED.get_or_init(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |at| at.as_nanos())
    });
    format!("{STAGE}{}-{started:x}-{number}", std::process::id())
}
const COPY_FILES: usize = 20_000;
const COPY_BYTES: u64 = 256 << 20;

#[derive(Default)]
pub(super) struct Plan {
    /// Files that do not exist yet.
    pub new: BTreeMap<String, String>,
    /// The old and the new text of a file that changes.
    pub changed: BTreeMap<String, (String, String)>,
    /// How many routes a file gets.
    pub routes: BTreeMap<String, usize>,
    /// Text that the user wrote keeps its layout.
    pub written: Vec<String>,
    pub migration: bool,
    /// What a sample showed, for a program that reads the result.
    pub sample: Option<Value>,
    pub notes: Vec<String>,
    pub next: Vec<String>,
    /// The database in Docker, which needs its passwords in `.secrets`.
    pub password: Option<super::app::Server>,
    /// Only these files are checked, and not the whole project.
    pub alone: bool,
    /// The program reaches every new file, and a controller may name a route.
    pub together: bool,
    /// Written into a temporary copy, where a stop may come at any time.
    pub scratch: bool,
}

/// While files are written, Ctrl-C waits for all of them. Held by Ctrl-C until
/// the process ends, so that no writing begins after it looked.
static WRITING: Mutex<bool> = Mutex::new(false);

fn writing() -> MutexGuard<'static, bool> {
    WRITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The copies that are there, for Ctrl-C to remove. One can be a copy of another.
static COPIES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn copies() -> MutexGuard<'static, Vec<PathBuf>> {
    COPIES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// From here the project is written, and Ctrl-C lets the command end. This is
/// never taken back: a command that has written its files did not stop.
pub(super) fn placing() {
    #[cfg(feature = "ide")]
    stopped();
    *writing() = true;
}

/// A copy of the project that is gone when the command ends.
pub(super) struct Stage(PathBuf, Option<fs::File>);

impl Drop for Stage {
    fn drop(&mut self) {
        // A Ctrl-C that is ending the command keeps this, so that its status is
        // told and not that of a step it also ended.
        drop(writing());
        // Windows removes no file that is open.
        drop(self.1.take());
        remove(&self.0);
        copies().retain(|copy| *copy != self.0);
    }
}

fn remove(dir: &Path) {
    // A program that was stopped may still write into it.
    for _ in 0..20 {
        match fs::remove_dir_all(dir) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            _ => return,
        }
    }
}

/// Ctrl-C and a request to end leave no copy behind either.
#[cfg(feature = "ide")]
fn stopped() {
    /// What a shell tells of a command that Ctrl-C ended.
    const INTERRUPTED: i32 = 130;
    let _ = ctrlc::set_handler(move || {
        let writing = writing();
        if !*writing {
            copies().iter().for_each(|copy| remove(copy));
            std::process::exit(INTERRUPTED);
        }
    });
}

/// Removes the copies of this user's commands that were killed.
fn sweep(base: &Path, own: &Path) {
    #[cfg(unix)]
    let same_user = {
        use std::os::unix::fs::MetadataExt;
        let user = own.symlink_metadata().map(|meta| meta.uid()).ok();
        move |meta: &fs::Metadata| Some(meta.uid()) == user
    };
    #[cfg(not(unix))]
    let same_user = |_: &fs::Metadata| true;
    for entry in fs::read_dir(base).into_iter().flatten().flatten() {
        let path = entry.path();
        let ours = entry.file_name().to_string_lossy().starts_with(STAGE);
        if !ours || path == own || !modules::regular(&path).is_ok_and(|m| same_user(&m)) {
            continue;
        }
        let held = path.join(HELD);
        if !modules::regular(&held).is_ok_and(|meta| meta.is_file()) {
            continue;
        }
        // Whoever still runs holds its file.
        let free = fs::File::open(&held).is_ok_and(|file| file.try_lock().is_ok());
        if free {
            let _ = fs::remove_dir_all(path);
        }
    }
}

fn failed(what: &str) -> Value {
    refused("Cannot prepare the files", what)
}

impl Stage {
    fn new(root: &Path) -> Result<Self> {
        let stage = Self::empty()?;
        copy(root, &stage.0, &mut 0, &mut 0)?;
        Ok(stage)
    }

    pub fn empty() -> Result<Self> {
        let unable = |_| failed("The folder for temporary files does not work");
        let base = env::temp_dir().canonicalize().map_err(unable)?;
        let mut made = None;
        for _ in 0..100 {
            let path = base.join(name(NEXT.fetch_add(1, Ordering::Relaxed)));
            #[cfg_attr(not(unix), allow(unused_mut))]
            let mut dir = fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
            let mut listed = copies();
            if dir.create(&path).is_ok() {
                listed.push(path.clone());
                made = Some(path);
                break;
            }
        }
        let path = made.ok_or_else(|| failed("The folder for temporary files does not work"))?;
        #[cfg(feature = "ide")]
        stopped();
        // Held before it has the name that another command looks for. Without
        // locks on this file system, no later command removes the copy.
        let early = path.join(STAGE);
        let held = fs::File::create_new(&early).map_err(unable)?;
        let _ = held.try_lock();
        fs::rename(early, path.join(HELD)).map_err(unable)?;
        sweep(&base, &path);
        Ok(Self(path, Some(held)))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn put(&self, file: &str, text: &str) -> Result<()> {
        let path = self.0.join(file);
        crate::modules::keeps_comments(&path)?;
        let made = path.parent().map(fs::create_dir_all);
        let made = made.transpose().map(|_| ());
        made.and_then(|()| fs::write(&path, text))
            .map_err(|_| failed("The folder for temporary files does not work"))
    }

    pub fn read(&self, file: &str) -> Result<String> {
        let text = fs::read_to_string(self.0.join(file)).map_err(|_| conflict())?;
        Ok(match file {
            MANIFEST => crate::jsonc::plain(text),
            _ => text,
        })
    }

    /// Runs this command line tool in the copy. A refusal names the files of
    /// the project.
    pub fn call(&self, root: &Path, args: &[&str]) -> Result<Value> {
        let out = crate::this_program(false)
            .map_err(|_| conflict())?
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .env(crate::modules::site::NEW_PROJECT, "1")
            .args(args)
            .arg("--json")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_err(|_| conflict())?;
        let text = String::from_utf8_lossy(&out.stdout);
        let written = |path: &Path| {
            let text = json!(path.to_string_lossy()).to_string();
            text[1..text.len() - 1].to_owned()
        };
        let text = text.replace(&written(&self.0), &written(root));
        let data: Value = serde_json::from_str(&text)
            .map_err(|_| failed("Run kscript check to see what is wrong with the project"))?;
        if let Some(e) = data["diagnostics"].as_array().and_then(|d| d.first())
            && data["result"].is_null()
        {
            return Err(e.clone());
        }
        Ok(data["result"].clone())
    }
}

/// Copies what the compiler reads: sources and manifests. Any other file may
/// hold a secret, whatever its name is.
fn copy(from: &Path, to: &Path, files: &mut usize, bytes: &mut u64) -> Result<()> {
    for entry in fs::read_dir(from).map_err(|_| conflict())? {
        let path = entry.map_err(|_| conflict())?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Ok(meta) = modules::regular(&path) else {
            continue;
        };
        if name.starts_with('.')
            || name.starts_with(STAGE)
            || matches!(name, "target" | "node_modules")
        {
            continue;
        }
        if meta.is_dir() {
            fs::create_dir(to.join(name)).map_err(|_| conflict())?;
            copy(&path, &to.join(name), files, bytes)?;
            continue;
        }
        let read = name.ends_with(".kscript") || matches!(name, MANIFEST | LIBRARIES);
        if !read || meta.len() > 4 << 20 {
            continue;
        }
        *files += 1;
        *bytes += meta.len();
        if *files > COPY_FILES || *bytes > COPY_BYTES {
            return Err(failed(
                "The project has too many files. Write this file by hand",
            ));
        }
        fs::copy(&path, to.join(name)).map_err(|_| conflict())?;
    }
    Ok(())
}

/// The text files below `dir`, by their path from `root`.
pub(super) fn gather(root: &Path, dir: &Path, files: &mut BTreeMap<String, String>) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|_| conflict())? {
        let path = entry.map_err(|_| conflict())?.path();
        if path == root.join(HELD) {
            continue;
        }
        if path.is_dir() {
            gather(root, &path, files)?;
        } else if let (Ok(text), Ok(name)) = (fs::read_to_string(&path), path.strip_prefix(root)) {
            let parts: Vec<_> = name.iter().filter_map(|p| p.to_str()).collect();
            files.insert(parts.join("/"), text);
        }
    }
    Ok(())
}

impl Plan {
    fn text(&self, file: &str) -> Option<&String> {
        let changed = self.changed.get(file).map(|(_, new)| new);
        self.new.get(file).or(changed)
    }

    /// The packages that the new code imports.
    fn packages(&self) -> Vec<String> {
        let mut found = vec![];
        let mut texts: Vec<&String> = self.new.values().collect();
        texts.extend(self.changed.values().map(|(_, new)| new));
        for line in texts.iter().flat_map(|t| t.lines()) {
            let name = line
                .strip_prefix("import \"")
                .and_then(|l| l.split('"').next());
            if let Some(name) = name.filter(|n| PACKAGES.contains(n))
                && !found.iter().any(|f| f == name)
            {
                found.push(name.to_owned());
            }
        }
        if self.migration {
            found.extend([
                "kscript/database".to_owned(),
                "kscript/migration".to_owned(),
            ]);
        }
        found.sort();
        found.dedup();
        found
    }

    /// Puts the packages that are missing into the copy, after a yes.
    fn libraries(&mut self, root: &Path, stage: &Stage, add: bool, human: bool) -> Result<()> {
        let old = stage.read("kscript.json")?;
        let manifest: Value = serde_json::from_str(&old).map_err(|_| conflict())?;
        let has = |name: &String| !manifest["dependencies"][name.as_str()].is_null();
        let missing: Vec<_> = self.packages().into_iter().filter(|p| !has(p)).collect();
        if missing.is_empty() {
            return Ok(());
        }
        let mut before = BTreeMap::new();
        gather(&stage.0, &stage.0, &mut before)?;
        let left_out = before.get(LIBRARIES).is_some_and(|text| {
            let lock: Value = serde_json::from_str(text).unwrap_or_default();
            lock["omit"].as_array().is_some_and(|list| !list.is_empty())
        });
        if left_out {
            let help =
                "kscript.libs.lock leaves some libraries out. Add these with kscript lib add";
            let mut e = refused(
                "The project lacks libraries that the new files import",
                help,
            );
            e["libraries"] = json!(missing);
            return Err(e);
        }
        let mut rights: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut specs = vec![];
        for name in &missing {
            // Most packages have no release without a suffix yet.
            let mut spec = name.clone();
            let mut result = stage.call(root, &["lib", "add", &spec]);
            if result
                .as_ref()
                .is_err_and(|e| e["code"] == "KS_PACKAGE_VERSION")
            {
                spec.push_str("@rc");
                result = stage.call(root, &["lib", "add", &spec]);
            }
            let result = result?;
            specs.push(spec);
            for need in result["needs"].as_array().into_iter().flatten() {
                let package = need["package"].as_str().unwrap_or_default();
                let list = need["needs"].as_array().into_iter().flatten();
                let list = list.filter_map(Value::as_str).map(str::to_owned);
                rights.insert(package.to_owned(), list.collect());
            }
        }
        // A mail is sent by the host, which `lib add` cannot see from a file
        // that is not there yet.
        if missing.iter().any(|name| name == "kscript/mail") {
            let needs = rights.entry("kscript/mail".into()).or_default();
            if !needs.iter().any(|r| r == "service") {
                needs.push("service".into());
            }
        }
        let listed: Vec<_> = missing
            .iter()
            .map(|name| json!({"package":name,"needs":rights.get(name).cloned().unwrap_or_default()}))
            .collect();
        let only = ["listen", "service"];
        if rights.iter().any(|(name, list)| {
            !PACKAGES.contains(&name.as_str()) || list.iter().any(|r| !only.contains(&r.as_str()))
        }) {
            let mut e = refused(
                "A library needs a right that this command never gives",
                "Add the library with kscript lib add and review its rights",
            );
            e["libraries"] = json!(rights);
            return Err(e);
        }
        let told: Vec<_> = rights
            .iter()
            .map(|(name, list)| format!("{name} needs {}", list.join(" and ")))
            .collect();
        let mut yes = add;
        if !yes && human && attended() {
            println!("The project lacks {}.", missing.join(", "));
            for line in &told {
                println!("  {line}");
            }
            let typed = answer("Add them and give these rights in kscript.json? [y/N] ")?;
            yes =
                typed.is_some_and(|t| t.eq_ignore_ascii_case("y") || t.eq_ignore_ascii_case("yes"));
        }
        if !yes {
            let mut help = specs
                .iter()
                .map(|name| format!("kscript lib add {name}"))
                .collect::<Vec<_>>()
                .join("; ");
            for (name, list) in &rights {
                help.push_str(&format!(
                    "; {name} needs \"{}\": true in kscript.json",
                    list.join("\": true, \"")
                ));
            }
            let mut e = refused(
                "The project lacks libraries that the new files import",
                &format!("Run the command again with --add, or run: {help}"),
            );
            e["libraries"] = json!(listed);
            e["rights"] = json!(rights);
            return Err(e);
        }
        let mut manifest: Value =
            serde_json::from_str(&stage.read("kscript.json")?).map_err(|_| conflict())?;
        for (name, list) in &rights {
            for right in list {
                manifest["dependencies"][name][right] = json!(true);
            }
        }
        let text = serde_json::to_string_pretty(&manifest).map_err(|_| conflict())? + "\n";
        stage.put("kscript.json", &text)?;
        stage.call(root, &["lib", "get"])?;
        self.changed.insert("kscript.json".into(), (old, text));
        let mut after = BTreeMap::new();
        gather(&stage.0, &stage.0, &mut after)?;
        for (file, text) in after {
            if !file.starts_with("libraries/") && file != LIBRARIES {
                continue;
            }
            match before.remove(&file) {
                None => {
                    self.written.push(file.clone());
                    self.new.insert(file, text);
                }
                Some(old) if old != text => {
                    self.changed.insert(file, (old, text));
                }
                Some(_) => {}
            }
        }
        self.notes.push(format!("Added {}", missing.join(", ")));
        self.notes.extend(told);
        Ok(())
    }

    /// The migration for all models of the project, from the library.
    fn migrate(
        &mut self,
        root: &Path,
        stage: &Stage,
        entry: &str,
        models: &[String],
    ) -> Result<()> {
        // The command of the library sees a model that a program imports, and
        // no route may lead to this one yet.
        let source = stage.read(entry)?;
        let mut lines = String::new();
        for (i, model) in models.iter().enumerate() {
            lines.push_str(&format!("import \"./{model}\" as makeModel{i}\n"));
        }
        stage.put(entry, &format!("{lines}{source}"))?;
        stage.call(root, &["lock", entry, "--env", "dev"])?;
        let made = stage.call(root, &["db", "make"])?;
        stage.put(entry, &source)?;
        let text = made["text"].as_str().unwrap_or_default();
        let files: Vec<_> = made["files"].as_array().into_iter().flatten().collect();
        if made["exitCode"].as_u64() != Some(0) {
            let mut e = refused("No migration can be written yet", text);
            e["questions"] = json!(text);
            return Err(e);
        }
        if files.is_empty() {
            self.notes
                .push("The migrations hold this table already".into());
        }
        for file in files.iter().filter_map(|f| f.as_str()) {
            self.new.insert(file.to_owned(), stage.read(file)?);
            self.written.push(file.to_owned());
        }
        Ok(())
    }

    /// Refreshes the locks that the project has for the new code.
    fn locks(&mut self, root: &Path, stage: &Stage) -> Result<()> {
        // Everything else that comes next needs the locks.
        let after = std::mem::take(&mut self.next);
        let test = self.new.keys().any(|f| f.ends_with(".test.kscript"));
        for (name, args) in LOCKS {
            let path = root.join(name);
            let command = format!("kscript {}", args.join(" "));
            let later = |plan: &mut Self| {
                plan.next.push(command.clone());
                if test && name == "kscript.dev.lock" {
                    plan.next.push("kscript lock --tests".into());
                }
            };
            if !exists(&path)? || !modules::regular(&path)?.is_file() {
                // A first lock is left to the person.
                if test || self.migration {
                    later(self);
                }
                continue;
            }
            let old = fs::read_to_string(&path).map_err(|_| conflict())?;
            for (other, _) in LOCKS {
                let _ = fs::remove_file(stage.0.join(other));
            }
            stage.put(name, &old)?;
            if stage.call(root, args).is_err() {
                later(self);
                continue;
            }
            let new = stage.read(name)?;
            if new != old {
                self.changed.insert(name.to_owned(), (old, new));
            }
        }
        self.next.extend(after);
        Ok(())
    }

    /// Checks the whole plan, and writes it unless this is a dry run.
    pub fn finish(
        mut self,
        root: &Path,
        words: &super::words::Words,
        human: bool,
    ) -> Result<Value> {
        if words.has("--force") {
            let there: Vec<_> = self
                .new
                .keys()
                .filter(|file| root.join(file).symlink_metadata().is_ok())
                .cloned()
                .collect();
            for file in there {
                parents(root, &file, false)?;
                if !modules::regular(&root.join(&file))?.is_file() {
                    return Err(conflict());
                }
                let old = fs::read_to_string(root.join(&file)).map_err(|_| conflict())?;
                if let Some(mut new) = self.new.remove(&file) {
                    if !self.written.contains(&file) {
                        new = crate::syntax::format(&new)?;
                    }
                    self.changed.insert(file, (old, new));
                }
            }
        }
        for file in self.new.keys() {
            parents(root, file, false)?;
            if exists(&root.join(file))? {
                let mut e = conflict();
                e["file"] = json!(file);
                e["message"] = json!(format!("This path exists already: {file}"));
                return Err(e);
            }
        }
        for (file, (old, _)) in &self.changed {
            unchanged(root, file, old)?;
        }
        let main = modules::app_main(root)?;
        let main = main.and_then(|m| m.file_name().and_then(|n| n.to_str()).map(str::to_owned));
        let stage = Stage::new(root)?;
        if let Some(main) = main.as_deref().filter(|_| !self.alone) {
            // A project that is broken already says so first.
            stage.call(root, &["lock", main, "--env", "dev"])?;
            fs::remove_file(stage.0.join("kscript.dev.lock")).map_err(|_| conflict())?;
        }
        self.libraries(root, &stage, words.has("--add"), human)?;
        for (file, text) in &mut self.new {
            if !self.written.contains(file) {
                *text = crate::syntax::format(text).map_err(|mut e| {
                    e["file"] = json!(file);
                    e
                })?;
            }
        }
        for file in self.new.keys().chain(self.changed.keys()) {
            if let Some(text) = self.text(file) {
                stage.put(file, text)?;
            }
        }
        if self.migration {
            let entry = main.clone().ok_or_else(|| {
                refused(
                    "The project has no main.kscript",
                    "A migration belongs to a program",
                )
            })?;
            let mut models = BTreeMap::new();
            let folder = super::folder(root, "models");
            if stage.0.join(&folder).is_dir() {
                gather(&stage.0, &stage.0.join(&folder), &mut models)?;
            }
            let models: Vec<_> = models
                .into_keys()
                .filter(|f| f.ends_with(".kscript") && !f.ends_with(".test.kscript"))
                .collect();
            self.migrate(root, &stage, &entry, &models)?;
        }
        let mut checked: Vec<_> = self
            .new
            .keys()
            .filter(|f| f.ends_with(".kscript") && !f.starts_with("libraries/"))
            .cloned()
            .collect();
        if !self.alone {
            checked.extend(main);
        }
        for file in &checked {
            // A file of routes or a migration compiles with the program.
            let part = file.starts_with("routes/")
                || file.starts_with(&format!("{}/", super::folder(root, "database/migrations")))
                || self.together && self.new.contains_key(file);
            if !part {
                stage.call(root, &["lock", file, "--env", "dev"])?;
            }
            crate::syntax::parse(&stage.read(file)?)?;
        }
        if !self.alone {
            self.locks(root, &stage)?;
        }
        if !words.dry {
            if !self.scratch {
                placing();
            }
            self.write(root)?;
        }
        drop(stage);
        Ok(self.report(root, words.dry))
    }

    fn report(self, root: &Path, dry: bool) -> Value {
        let shown = |file: &&String| !file.starts_with("libraries/") && *file != LIBRARIES;
        let files: Vec<_> = self.new.keys().filter(shown).collect();
        let mut changed = vec![];
        for (file, (old, new)) in &self.changed {
            if file.ends_with(".lock") {
                continue;
            }
            let mut old = old.lines().peekable();
            let mut lines = vec![];
            for (i, line) in new.lines().enumerate() {
                if old.peek() == Some(&line) {
                    old.next();
                } else {
                    lines.push(json!({"line":i + 1,"text":line}));
                }
            }
            let routes = self.routes.get(file).copied().unwrap_or_default();
            changed.push(json!({"file":file,"routes":routes,"lines":lines}));
        }
        let mut result = json!({
            "directory":root,"files":files,"changed":changed,"notes":self.notes,
            "next":self.next,"dryRun":dry
        });
        if let Some(sample) = self.sample {
            result["sample"] = sample;
        }
        if dry {
            let texts: BTreeMap<_, _> = self.new.iter().filter(|(f, _)| shown(f)).collect();
            result["preview"] = json!(texts);
        }
        result
    }

    /// Writes all files, or takes back what this run wrote.
    fn write(&self, root: &Path) -> Result<()> {
        let mut made: Vec<(String, Option<&String>)> = vec![];
        let result = self.write_each(root, &mut made);
        if result.is_err() {
            for (file, old) in made.iter().rev() {
                let path = root.join(file);
                // Somebody else's change since then stays.
                let ours = fs::read_to_string(&path).ok();
                if ours.as_ref() != self.text(file) {
                    continue;
                }
                let _ = match old {
                    Some(old) => replace(root, file, old),
                    None => fs::remove_file(path).map_err(|_| conflict()),
                };
            }
        }
        result
    }

    fn write_each<'a>(
        &'a self,
        root: &Path,
        made: &mut Vec<(String, Option<&'a String>)>,
    ) -> Result<()> {
        for (file, text) in &self.new {
            parents(root, file, true)?;
            let path = root.join(file);
            let mut new = fs::File::create_new(&path).map_err(|_| conflict())?;
            made.push((file.clone(), None));
            if new.write_all(text.as_bytes()).is_err() {
                // It is not the whole text, so the undo would not know it.
                drop(new);
                let _ = fs::remove_file(&path);
                return Err(conflict());
            }
        }
        for (file, (old, new)) in &self.changed {
            unchanged(root, file, old)?;
            replace(root, file, new)?;
            made.push((file.clone(), Some(old)));
        }
        Ok(())
    }
}

/// The file is a plain file of the project and holds this text.
fn unchanged(root: &Path, file: &str, text: &str) -> Result<()> {
    parents(root, file, false)?;
    let path = root.join(file);
    if modules::regular(&path)?.is_file() && fs::read_to_string(&path).is_ok_and(|now| now == text)
    {
        return Ok(());
    }
    Err(conflict())
}

/// Puts a new text in place of a file in one step, with its permissions.
pub(super) fn replace(root: &Path, file: &str, text: &str) -> Result<()> {
    let path = root.join(file);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(conflict)?;
    let temp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let mut out = fs::File::create_new(&temp).map_err(|_| conflict())?;
    let done = fs::metadata(&path)
        .and_then(|meta| out.set_permissions(meta.permissions()))
        .and_then(|()| out.write_all(text.as_bytes()))
        .and_then(|()| out.sync_all())
        .and_then(|()| fs::rename(&temp, &path));
    done.map_err(|_| {
        let _ = fs::remove_file(&temp);
        conflict()
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::{HELD, NEXT, Stage, name};
    use std::{
        env, fs,
        sync::atomic::{AtomicBool, Ordering},
    };

    /// Another command may still be clearing away the copy of one that ended:
    /// no later copy has its name, also with the same process id.
    #[test]
    fn a_name_of_a_copy_is_not_taken_again() {
        let name = || Stage::empty().unwrap().0.clone();
        assert_ne!(name(), name());
    }

    /// A command that starts removes each copy whose file it can lock. A copy
    /// that is being made must never have such a file.
    #[test]
    fn a_copy_is_held_from_the_moment_another_command_can_see_it() {
        let base = env::temp_dir().canonicalize().unwrap();
        // The unsafe moment is short, so it is tried often.
        for _ in 0..200 {
            let ended = AtomicBool::new(false);
            let first = NEXT.load(Ordering::Relaxed);
            std::thread::scope(|scope| {
                let other = scope.spawn(|| {
                    for number in first..first + 10 {
                        let held = base.join(name(number)).join(HELD);
                        loop {
                            if let Ok(file) = fs::File::open(&held) {
                                assert!(file.try_lock().is_err(), "the copy was free");
                                break;
                            }
                            if ended.load(Ordering::Relaxed) {
                                break;
                            }
                        }
                    }
                });
                // All stay alive until the other has looked.
                let made: Vec<_> = (0..10).map(|_| Stage::empty().unwrap()).collect();
                ended.store(true, Ordering::Relaxed);
                other.join().unwrap();
                drop(made);
            });
        }
    }
}
