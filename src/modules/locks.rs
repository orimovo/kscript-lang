//! The locks of a project, beside its kscript.json. `kscript.lock` holds what
//! its programs reach in production, `kscript.dev.lock` what they and its
//! tests reach in development.
//!
//! A package has one record, with its digest and its rights. Each program has
//! a list of the packages it reaches, and holds the rights of those only. A
//! lock with one program is schema version 1, whose files are that list.
use super::*;
use serde_json::Map;
use std::path::Component;

type Names = BTreeSet<String>;
type Files = Map<String, Value>;

/// Holds the `http` values among the `rights` of a program.
const APPLICATION: &str = "the application";
const LIMIT: usize = 4 * 1024 * 1024;

/// What a check of a lock may do about a difference.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Mode {
    /// The lock must be exact for this program.
    Locked,
    /// Another program may use what the lock lists for the main one.
    Check,
    /// As `Check`, and the developer's own edits refresh the lock.
    Refresh,
}

/// When a lock that does not exist is a fault.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Demand {
    Always,
    /// The program reaches a package that may use the host or listen.
    Rights,
    /// An example has no file of its own and gets no host access.
    #[cfg(feature = "testing")]
    Never,
}

/// What a program or the tests reach.
#[derive(Default)]
pub(crate) struct Reached {
    /// The application's own files that import a package, and its manifest.
    own: Files,
    packages: Files,
    names: Names,
    /// The settings the program declares. Names, never a value.
    settings: Value,
    /// Every one of the application's own files.
    local: Names,
    /// The digest of `tests.json`, or none without the file. Only
    /// `kscript lock --tests` sets it: nothing else takes the file as it is.
    permit: Option<Option<String>>,
}

#[cfg(feature = "ide")]
impl Reached {
    pub(crate) fn holds(&self, package: &str) -> bool {
        self.names.contains(package)
    }
}

struct Lock {
    /// The program whose own files are listed.
    entry: String,
    programs: BTreeMap<String, Names>,
    tests: Option<Names>,
    /// The digest of the `tests.json` that was reviewed with the tests.
    permit: Option<String>,
    /// The settings each program declares, if any.
    settings: BTreeMap<String, Value>,
    files: Files,
    dev: bool,
}

/// Whose list a graph is checked against.
#[derive(Clone, Copy, PartialEq)]
enum List<'a> {
    Program(&'a str),
    Tests,
}

pub(crate) fn file_name(dev: bool) -> &'static str {
    if dev {
        "kscript.dev.lock"
    } else {
        "kscript.lock"
    }
}

pub(super) fn lock_path(root: &Path, p: &Path) -> Result<String> {
    p.strip_prefix(root)
        .ok()
        .and_then(Path::to_str)
        .map(|s| s.replace('\\', "/"))
        .ok_or_else(denied)
}

impl Reached {
    /// The lock pins what a dependency review covers: the app manifest, every
    /// package file with its digest, and each app file's imports of packages.
    /// The app's own sources and its internal imports stay editable. The entry
    /// is always listed so the app manifest (dependencies, grants) is pinned.
    pub(crate) fn of(modules: &[Module]) -> Result<Self> {
        let root = &modules[0].project.root;
        let mut found = Self::default();
        #[cfg(feature = "host")]
        {
            found.settings = crate::compiler::settings_lock(modules)?;
        }
        for (i, m) in modules.iter().enumerate() {
            let path = lock_path(root, &m.path)?;
            let mut edges = BTreeMap::new();
            for (alias, id) in &m.imports {
                // What `projectBlocks` found is the program's, not the library's.
                #[cfg(feature = "host")]
                if alias.starts_with(super::blocks::ALIAS) {
                    continue;
                }
                if m.package || modules[*id].package {
                    edges.insert(alias, lock_path(root, &modules[*id].path)?);
                }
            }
            let listed = i == 0 || !edges.is_empty();
            let mut file = json!({"imports":edges,"manifest":m.pinned_manifest()});
            if !m.members.is_empty() {
                file["exports"] = m.offers();
            }
            if m.package {
                file["sha256"] = json!(digest(&m.source));
                let name = file["manifest"]["name"].as_str();
                found.names.extend(name.map(str::to_owned));
                found.packages.insert(path, file);
                continue;
            }
            if m.local && listed {
                found.own.insert(path.clone(), file);
            }
            found.local.insert(path);
        }
        Ok(found)
    }

    /// Adds what another test reaches.
    #[cfg(feature = "testing")]
    pub(crate) fn join(&mut self, other: Self) {
        self.packages.extend(other.packages);
        self.names.extend(other.names);
    }

    /// The lock of this program alone.
    fn data(&self, program: &str, dev: bool) -> Value {
        let mut files = self.own.clone();
        files.extend(self.packages.clone());
        version_one(program, files, &self.settings, dev)
    }
}

fn version_one(entry: &str, files: Files, settings: &Value, dev: bool) -> Value {
    let mut data = json!({"schemaVersion":1,"entry":entry,"files":files});
    if dev {
        data["environment"] = json!("dev");
    }
    if !settings.is_null() {
        data["settings"] = settings.clone();
    }
    data
}

/// The text of a file of the project. `{:#}` is `to_string_pretty` of serde_json
/// without a second writer.
pub(super) fn canonical(data: &Value) -> String {
    format!("{data:#}\n")
}

#[test]
fn a_file_of_the_project_is_written_as_serde_json_does() {
    let odd = "\u{0}\u{1f}\u{7f}\"\\/\n\t\u{2028}é日😀";
    let mut deep = json!({});
    for at in 0..100 {
        deep = json!({"list": [deep, [], {}, [[]]], "at": at});
    }
    for data in [
        json!(null),
        json!([]),
        json!({}),
        json!(""),
        json!({"": [true, false, null, -1, u64::MAX, i64::MIN, 0.1, -0.0, 1e300]}),
        json!({odd: odd, "b": [odd], "a": {}}),
        json!("x".repeat(100_000)),
        json!((0..5000).collect::<Vec<_>>()),
        deep,
    ] {
        let plain = serde_json::to_string_pretty(&data).unwrap() + "\n";
        assert!(canonical(&data) == plain);
    }
}

/// The files of one package.
fn records<'a>(files: &'a Files, name: &'a str) -> impl Iterator<Item = (&'a String, &'a Value)> {
    files.iter().filter(move |(_, file)| {
        file.get("sha256").is_some() && file["manifest"]["name"].as_str() == Some(name)
    })
}

impl Lock {
    /// Reads a lock this tool wrote. A stub, a minified copy, a foreign file,
    /// one from another environment or a later schema is not a review.
    fn parse(text: &str, project: &Project, dev: bool) -> Option<Self> {
        let data: Value = serde_json::from_str(text).ok()?;
        let entry = data["entry"].as_str()?.to_owned();
        let files = data["files"].as_object()?.clone();
        let names = |list: &Value| -> Option<Names> {
            let list = list.as_array()?.iter();
            list.map(|name| name.as_str().map(str::to_owned)).collect()
        };
        let mut lock = Self {
            entry,
            programs: BTreeMap::new(),
            tests: None,
            permit: None,
            settings: BTreeMap::new(),
            files,
            dev,
        };
        if data["schemaVersion"] == 1 {
            let all = lock.files.values().filter_map(|file| lock.package(file));
            let all = all.map(str::to_owned).collect();
            lock.programs.insert(lock.entry.clone(), all);
            lock.set(&lock.entry.clone(), &data["settings"]);
        } else {
            for (program, list) in data["programs"].as_object()? {
                lock.programs.insert(program.clone(), names(list)?);
            }
            if let Some(list) = data.get("tests") {
                lock.tests = Some(names(list)?);
            }
            if let Some(digest) = data.get("permit") {
                lock.permit = Some(digest.as_str()?.to_owned());
            }
            for (program, settings) in data["settings"].as_object().into_iter().flatten() {
                lock.set(program, settings);
            }
        }
        let listed: BTreeSet<&str> = lock.lists().flatten().map(String::as_str).collect();
        let recorded = lock.files.values().filter_map(|file| lock.package(file));
        let sound = listed == recorded.collect()
            && lock.programs.contains_key(&lock.entry) == lock.files.contains_key(&lock.entry)
            && lock.settings.keys().all(|program| lock.programs.contains_key(program))
            // Production holds nothing that only development may load.
            && (dev
                || lock.tests.is_none()
                    && lock.permit.is_none()
                    && !project.dev.iter().any(|n| listed.contains(&**n)));
        (sound && lock.text() == text).then_some(lock)
    }

    /// One program alone is schema version 1, which older commands read. They
    /// refuse version 2 and never rewrite it on a run.
    fn text(&self) -> String {
        if self.tests.is_none() && self.permit.is_none() && self.programs.len() == 1 {
            let settings = self.declares(&self.entry);
            return canonical(&version_one(
                &self.entry,
                self.files.clone(),
                settings,
                self.dev,
            ));
        }
        let mut data = version_one(&self.entry, self.files.clone(), &Value::Null, self.dev);
        data["schemaVersion"] = json!(2);
        data["programs"] = json!(self.programs);
        if let Some(tests) = &self.tests {
            data["tests"] = json!(tests);
        }
        if let Some(permit) = &self.permit {
            data["permit"] = json!(permit);
        }
        if !self.settings.is_empty() {
            data["settings"] = json!(self.settings);
        }
        canonical(&data)
    }

    /// The settings of one program.
    fn declares(&self, program: &str) -> &Value {
        self.settings.get(program).unwrap_or(&Value::Null)
    }

    fn set(&mut self, program: &str, settings: &Value) {
        if settings.is_null() {
            self.settings.remove(program);
        } else {
            self.settings.insert(program.to_owned(), settings.clone());
        }
    }

    /// The package a recorded file is from. Locks written before the app's
    /// files left them carry a digest for those too, under the app's name.
    fn package<'a>(&self, file: &'a Value) -> Option<&'a str> {
        file.get("sha256")?;
        let name = &file["manifest"]["name"];
        let app = self.files.get(&self.entry).map(|e| &e["manifest"]["name"]);
        name.as_str().filter(|_| app != Some(name))
    }

    fn lists(&self) -> impl Iterator<Item = &Names> {
        self.programs.values().chain(&self.tests)
    }

    /// Whether a list other than this one has the package.
    fn shared(&self, name: &str, list: List) -> bool {
        self.programs
            .iter()
            .any(|(program, names)| list != List::Program(program) && names.contains(name))
            || list != List::Tests
                && self
                    .tests
                    .as_ref()
                    .is_some_and(|names| names.contains(name))
    }

    /// The program that leads the project: the one `kscript run` starts, or in
    /// a project without a main program the one the lock was written for.
    fn main<'a>(&'a self, project: &'a Project) -> &'a str {
        project.main().unwrap_or(&self.entry)
    }

    /// The application's records, as the graph would write them. Locks from
    /// before app files left the lock carry a digest for each of them and the
    /// imports between them. Exactly those are dropped, for paths the resolver
    /// itself placed in the application, so an old lock still verifies.
    fn own(&self, found: &Reached) -> Files {
        let mut own = self.files.clone();
        own.retain(|path, file| {
            if self.package(file).is_some() {
                return false;
            }
            if !found.local.contains(path) {
                return true;
            }
            if let Some(file) = file.as_object_mut() {
                file.remove("sha256");
                if let Some(imports) = file.get_mut("imports").and_then(Value::as_object_mut) {
                    let local = |to: &Value| to.as_str().is_some_and(|t| found.local.contains(t));
                    imports.retain(|_, to| !local(to));
                }
            }
            found.own.contains_key(path)
        });
        own
    }

    /// What the lock holds of [`reviewed`], if it holds the application
    /// manifest. A lock written for the tests alone does not.
    fn policy(&self) -> Option<Value> {
        Some(reviewed(&self.files.get(&self.entry)?["manifest"]))
    }

    /// The records a program with this list may rely on.
    fn view(&self, list: &Names) -> Files {
        let kept = |file: &Value| self.package(file).is_some_and(|name| list.contains(name));
        let files = self.files.iter();
        let files = files.filter(|(path, file)| **path == self.entry || kept(file));
        let mut view = Files::new();
        view.extend(files.map(|(p, f)| (p.clone(), f.clone())));
        view
    }

    /// Drops files by their package, which is none for the application's own.
    fn retain(&mut self, kept: impl Fn(Option<&str>) -> bool) {
        // The entry tells the app's own name, so decide before removing any.
        let files = self.files.iter();
        let gone: Vec<String> = files
            .filter(|(_, file)| !kept(self.package(file)))
            .map(|(path, _)| path.clone())
            .collect();
        for path in gone {
            self.files.remove(&path);
        }
    }

    /// Takes over the reached packages, and drops the ones nothing lists.
    fn record(&mut self, found: &Reached) {
        let listed = distinct(self.lists().flatten().cloned());
        self.retain(|name| {
            name.is_none_or(|name| listed.contains(name) && !found.names.contains(name))
        });
        self.files.extend(found.packages.clone());
    }

    /// Whose command reads every list again, asked for by `list`. `kscript
    /// lock` alone starts from the main program, so without one it is the
    /// program that leads the lock, while that is there.
    fn first<'a>(&'a self, project: &Project, list: List<'a>) -> List<'a> {
        if project.main().is_some() || self.entry.is_empty() {
            List::Program("")
        } else if project.root.join(&self.entry).symlink_metadata().is_ok() {
            List::Program(&self.entry)
        } else {
            list
        }
    }

    /// Makes a program the one whose own files are listed.
    fn lead(&mut self, program: &str, found: &Reached) {
        self.retain(|name| name.is_some());
        self.files.extend(found.own.clone());
        program.clone_into(&mut self.entry);
    }

    fn write(&self, path: &Path) -> Result<()> {
        let text = self.text();
        if text.len() > LIMIT {
            return Err(error("KS_LOCK", "Lockfile too large"));
        }
        commit_lock(path, &text)
    }
}

/// The command that accepts what a list lacks.
fn command(list: List, dev: bool) -> String {
    let mut text = "kscript lock".to_owned();
    match list {
        List::Tests => return text + " --tests",
        List::Program(program) if !program.is_empty() => {
            text.push(' ');
            text.push_str(program);
        }
        List::Program(_) => {}
    }
    if dev {
        // Without the flag it writes the other lock, and this one still differs.
        text.push_str(" --env dev");
    }
    text
}

/// A lock that does not cover the graph: the package at fault, the kind of
/// change and the command that accepts it after a review.
fn drift(dev: bool, list: List, blocked: Option<(&str, &str)>, gained: &str) -> Value {
    let mut e = error(
        "KS_LOCK_DRIFT",
        &format!(
            "Dependency graph or content changed. Review before regenerating {}",
            file_name(dev)
        ),
    );
    let help = match blocked {
        Some((_, "package-changed")) => {
            "A package differs from the lock. Review it, then run kscript lib add NAME or"
        }
        Some((_, "grant-widened")) => {
            ". Remove the grant from kscript.json or, to accept the new authority, run"
        }
        Some(_) => "The lock does not list this package for the program. To accept it, run",
        None => {
            "The project changed since the lock was written, or the lock does not list this program. To review and rewrite it, run"
        }
    };
    if let Some((package, fix)) = blocked {
        e["package"] = json!(package);
        e["fix"] = json!(fix);
    }
    e["help"] = json!(format!("{gained}{help} {}", command(list, dev)));
    e
}

/// The values of the application manifest that widen what every program of the
/// project may do, so each of them holds to what the lock records.
fn reviewed(manifest: &Value) -> Value {
    json!([manifest["httpPolicy"], manifest["allowPlainHttp"]])
}

/// The rights each package holds in a lock, as `{name: {right: true}}`. A
/// package without any is null.
fn rights(files: &Files) -> Value {
    let mut all = json!({});
    for file in files.values() {
        let m = &file["manifest"];
        #[cfg(feature = "host")]
        for value in m["allowPlainHttp"].as_array().into_iter().flatten() {
            let value = value.as_str().unwrap_or_default();
            all[APPLICATION][format!("allowPlainHttp:{value}")] = json!(true);
        }
        #[cfg(feature = "host")]
        for (key, values) in m["httpPolicy"].as_object().into_iter().flatten() {
            for value in values.as_array().into_iter().flatten() {
                let value = value.as_str().unwrap_or_default();
                all[APPLICATION][format!("http.{key}:{value}")] = json!(true);
            }
        }
        let Some(name) = m["name"].as_str() else {
            continue;
        };
        let held = &mut all[name];
        for name in m["databasesDelegated"].as_array().into_iter().flatten() {
            held[format!("database:{}", name.as_str().unwrap_or_default())] = json!(true);
        }
        for host in m["hostDelegated"].as_array().into_iter().flatten() {
            held[format!("host:{}", host.as_str().unwrap_or_default())] = json!(true);
        }
        for (key, label) in [
            ("serviceDelegated", "service"),
            ("listenDelegated", "listen"),
            ("writeDelegated", "write"),
            ("editDelegated", "edit"),
            ("handlersDelegated", "handlers"),
        ] {
            if m[key] == true {
                held[label] = json!(true);
            }
        }
    }
    all
}

/// The rights in `has` that `had` lacks.
fn wider<'a>(had: &Value, has: &'a Value) -> Vec<&'a str> {
    let held = has.as_object().into_iter().flatten();
    held.map(|(right, _)| right.as_str())
        .filter(|right| had.get(right).is_none())
        .collect()
}

/// The same files at the same paths with the same digests. Moving a package or
/// changing a byte is a change underneath the developer, not an edit by them.
fn changed(old: &Files, new: &Files, name: &str) -> Option<String> {
    let same = |a: &Value, b: &Value| {
        let (x, y) = (&a["manifest"], &b["manifest"]);
        a["sha256"] == b["sha256"]
            && a["exports"] == b["exports"]
            && ["name", "version", "sha256", "parts"]
                .iter()
                .all(|key| x[key] == y[key])
    };
    records(old, name).next()?;
    let moved = |(path, file): (&String, &Value), others: &Files| {
        (!others.get(path).is_some_and(|other| same(other, file))).then(|| path.clone())
    };
    records(new, name)
        .find_map(|file| moved(file, old))
        .or_else(|| records(old, name).find_map(|file| moved(file, new)))
}

/// The libraries that the project wrote itself: a folder that its manifest
/// names, without the pin or the publisher of a copy. An edit of one is an edit
/// of the project. A name alone does not say which library is meant, so every
/// file that `records_of` hold under it lies in that folder.
fn authored(project: &Project, records_of: &[&Files]) -> Names {
    let Ok(app) = Package::load(project.root.clone(), None, PathBuf::new()) else {
        return Names::new();
    };
    let inside = |name: &str, path: &str| {
        let folder = resolve_path(&app, &app.root, path, true);
        let folder = folder.and_then(|folder| lock_path(&project.root, &folder));
        folder.is_ok_and(|folder| {
            let held = records_of.iter().flat_map(|files| records(files, name));
            let mut held = held.map(|(file, _)| file.strip_prefix(folder.as_str()));
            held.all(|rest| rest.is_some_and(|rest| rest.starts_with('/')))
        })
    };
    let own = app.dependencies.iter().filter(|(id, dep)| {
        !id.starts_with("kscript/")
            && dep.pin.is_none()
            && dep.published.is_none()
            && dep.path.as_ref().is_some_and(|path| inside(id, path))
    });
    own.map(|(id, _)| id.clone()).collect()
}

/// Whether a program that a lock names is still in the project. A lock is
/// text, so its path may lead out, and a folder can be another project by now.
fn holds(project: &Project, program: &str) -> Result<bool> {
    let path = project.root.join(program);
    let mut parts = Path::new(program).components();
    Ok(parts.all(|part| matches!(part, Component::Normal(_)))
        && path.symlink_metadata().is_ok()
        && super::in_project(&project.root, &path)?)
}

/// Checks a program against the project's lock, from the bytes that were
/// parsed and not a second read of files that may have changed. Gives the lock
/// of this program alone, or null when the project has none and needs none.
pub(crate) fn verify(modules: &[Module], test: bool, mode: Mode, demand: Demand) -> Result<Value> {
    let (project, dev) = (&*modules[0].project, modules[0].dev);
    let path = project.root.join(file_name(dev));
    let program = lock_path(&project.root, &modules[0].path)?;
    // The tests of a library are not the project's, so its list has nothing
    // of them. One that needs a review is locked as a program is.
    let aside = test && project.library;
    let list = if test && !aside {
        List::Tests
    } else {
        List::Program(&program)
    };
    if !lock_exists(&path)? {
        #[cfg(feature = "host")]
        let rights = modules.iter().any(|m| {
            m.grants.any() || m.listen_access || m.may_write() || m.may_edit() || m.handlers
        })
        // These are asked of kscript.lock only. A new project, its tests and
        // the examples of a library delegate a service before any dev lock.
        || !dev && !test && (modules.iter().any(|m| m.service_access)
            || modules[0].plain_http().is_some()
            || (modules[0].manifest.as_deref())
                .is_some_and(|m| !m["httpPolicy"]["redirectOrigins"].is_null()));
        #[cfg(not(feature = "host"))]
        let rights = false;
        if demand == Demand::Always || demand == Demand::Rights && rights {
            let name = file_name(dev);
            let mut e = error("KS_LOCK_MISSING", &format!("The project has no {name}"));
            let main = project.main() == Some(&program);
            let list = if main { List::Program("") } else { list };
            e["help"] = json!(format!("Review it after {}", command(list, dev)));
            return Err(e);
        }
        return Ok(Value::Null);
    }
    let found = Reached::of(modules)?;
    let main = |lock: &Lock| lock.main(project) == program;
    let Some(mut lock) = Lock::parse(&read(&path, &mut (LIMIT as u64))?, project, dev) else {
        return Err(drift(dev, List::Program(""), None, ""));
    };
    // Its own list, or the lists that it may share.
    let own = (!test).then(|| lock.programs.get(&program)).flatten();
    let recorded = own.is_some();
    let base = own.cloned().unwrap_or_else(|| {
        let leads = |p: &str| p == lock.main(project) && p != program;
        let programs = lock.programs.iter();
        let shared = programs.filter(|(p, _)| leads(p) || test && is_test_source(Path::new(p)));
        let tests = lock.tests.iter().filter(|_| test);
        let lists = shared.map(|(_, names)| names).chain(tests);
        distinct(lists.flatten().cloned())
    });
    // `kscript lock` alone rewrites a record that another list relies on.
    let writer = |name: Option<&str>| {
        if main(&lock) || name.is_some_and(|name| lock.shared(name, list)) {
            lock.first(project, list)
        } else {
            list
        }
    };
    let new: Vec<&String> = found.names.difference(&base).collect();
    let stale: Vec<&String> = found
        .names
        .iter()
        .filter(|name| !records(&found.packages, name).eq(records(&lock.files, name)))
        .collect();
    let leads = lock.entry == program;
    let edited = recorded
        && (leads && lock.own(&found) != found.own || *lock.declares(&program) != found.settings);
    let data = found.data(&program, dev);
    let policy = reviewed(modules[0].manifest.as_deref().unwrap_or(&Value::Null));
    let policy = leads || lock.policy().is_none_or(|held| held == policy);
    let listed = recorded || mode != Mode::Locked || test;
    if listed
        && policy
        && !edited
        && new.is_empty()
        && stale.is_empty()
        && (!recorded || base.len() == found.names.len())
    {
        return Ok(data);
    }
    // The developer's own libraries are edited like the rest of the project.
    let authored = match mode {
        Mode::Locked => Names::new(),
        _ => authored(project, &[&found.packages, &lock.files]),
    };
    // Name the first package file that differs, so the fix is clear.
    for name in found.names.iter().filter(|name| !authored.contains(*name)) {
        if let Some(path) = changed(&lock.files, &found.packages, name) {
            let list = writer(Some(name));
            return Err(drift(dev, list, Some((&path, "package-changed")), ""));
        }
    }
    #[cfg(feature = "testing")]
    if aside && demand == Demand::Never {
        // Its examples can use no right, and are no file to lock.
        return Ok(data);
    }
    let refused = |name: Option<&str>| {
        let blocked = name.map(|name| (name, "package-unlisted"));
        Err(drift(dev, writer(name), blocked, ""))
    };
    // Nothing differs but those, so a check passes once their rights do.
    let mine = listed
        && policy
        && !edited
        && new.is_empty()
        && !stale.is_empty()
        && stale.iter().all(|name| authored.contains(*name))
        && (!recorded || base.len() == found.names.len());
    if mode == Mode::Locked || recorded && mode == Mode::Check && !mine {
        return refused(new.first().filter(|_| test).map(|name| name.as_str()));
    }
    // Accepting more authority is always an explicit act: a widened or new
    // grant stops here and is taken only by `kscript lock`.
    let mut files = found.packages.clone();
    files.extend(
        found
            .own
            .get(&program)
            .map(|e| (program.clone(), e.clone())),
    );
    let (had, has) = (rights(&lock.view(&base)), rights(&files));
    for (name, held) in has.as_object().into_iter().flatten() {
        if name == APPLICATION && lock.policy().is_none() {
            continue;
        }
        let wider = wider(&had[name.as_str()], held);
        if !wider.is_empty() {
            let gained = format!("{name} gained {}", wider.join(", "));
            let list = if name == APPLICATION && !leads {
                // Only the program that leads the lock records these.
                lock.first(project, list)
            } else if base.contains(name) {
                writer(Some(name))
            } else if main(&lock) {
                lock.first(project, list)
            } else {
                list
            };
            let mut e = drift(dev, list, Some((name, "grant-widened")), &gained);
            e["grant"] = json!(wider);
            return Err(e);
        }
    }
    if mode == Mode::Check && mine {
        return Ok(data);
    }
    // Code that a right is given to is not replaced without a word.
    let own = stale.iter().filter(|name| {
        authored.contains(**name) && changed(&lock.files, &found.packages, name).is_some()
    });
    let own: Vec<&&String> = own.collect();
    // It is no program of the project, so it has no list and writes none.
    #[cfg(all(feature = "host", feature = "ide"))]
    if modules[0].path.ends_with(super::shell::FILE) {
        if !own.is_empty() {
            let notice = json!({"schemaVersion":1,"notice":"KS_LOCK_UPDATED",
                "program":program,"added":[],"removed":[],"grants":[],"edited":own,
                "kept":file_name(dev)})
            .to_string();
            // The shell checks its code more than once, and says it once.
            static SAID: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
            let mut said = SAID.lock().unwrap_or_else(|held| held.into_inner());
            // By the digests too: another change of the same library is told.
            let digests = own.iter().flat_map(|name| records(&found.packages, name));
            let digests: Vec<&Value> = digests.map(|(_, file)| &file["sha256"]).collect();
            let told = format!("{notice}{}", json!(digests));
            if *said != told {
                eprintln!("{notice}");
                *said = told;
            }
        }
        return Ok(data);
    }
    // Less authority waits for the main program or its own command. A test
    // file never gets a list of its own.
    let before = rights(&lock.view(&base));
    // An own library that holds the same rights is only edited.
    let edit =
        |name: &String| authored.contains(name) && before.get(name) == has.get(name.as_str());
    let held = |name: &&String| !edit(name) && lock.shared(name, list);
    let kept = !main(&lock) && (!policy || stale.iter().any(held));
    let unlisted = new.first().map(|name| name.as_str());
    if kept {
        return Err(drift(dev, lock.first(project, list), None, ""));
    }
    if mode == Mode::Check || !test && !recorded && is_test_source(&modules[0].path) {
        return refused(unlisted);
    }
    if aside {
        return Ok(data);
    }
    let removed: Vec<String> = if recorded {
        base.difference(&found.names).cloned().collect()
    } else {
        vec![]
    };
    let grants: Vec<&String> = has
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, held)| found.names.contains(*name) && before.get(name) != Some(held))
        .map(|(name, _)| name)
        .collect();
    let mut notice = json!({"schemaVersion":1,"notice":"KS_LOCK_UPDATED",
        "program":if test { "tests" } else { &program },
        "added":new,"removed":removed,"grants":grants});
    if !own.is_empty() {
        notice["edited"] = json!(own);
    }
    let said = !grants.is_empty() || !removed.is_empty() || !own.is_empty();
    let leads = leads || main(&lock);
    if test {
        let names = found.names.difference(&base).cloned();
        lock.tests.get_or_insert_default().extend(names);
    } else {
        lock.programs.insert(program.clone(), found.names.clone());
        lock.set(&program, &found.settings);
    }
    if leads && !test {
        lock.lead(&program, &found);
    }
    lock.record(&found);
    // A read-only checkout leaves the difference as it was found.
    if lock.write(&path).is_err() {
        return Err(drift(dev, lock.first(project, list), None, ""));
    }
    if said {
        eprintln!("{notice}");
    }
    Ok(data)
}

/// Checks the program that an editor has open. `all` holds every member of the
/// bundles its files import, and `plain` none that those files name. A member
/// that is named only now is not in the lock yet. Its package has a pin, and
/// the bytes of any file the lock does hold must match.
#[cfg(feature = "lsp")]
pub(super) fn verify_open(all: &[Module], plain: &[Module]) -> Result<()> {
    let (project, dev) = (&*all[0].project, all[0].dev);
    let test = is_test_source(&all[0].path);
    let covered = verify(plain, test, Mode::Check, Demand::Rights).map(|_| ());
    let path = project.root.join(file_name(dev));
    if !lock_exists(&path)? {
        return covered;
    }
    let Some(lock) = Lock::parse(&read(&path, &mut (LIMIT as u64))?, project, dev) else {
        return covered;
    };
    let opened = Reached::of(all)?.packages;
    let authored = authored(project, &[&opened, &lock.files]);
    for (path, file) in &opened {
        let name = file["manifest"]["name"].as_str();
        if name.is_some_and(|name| authored.contains(name)) {
            continue;
        }
        let held = lock.files.get(path);
        if held.is_some_and(|held| held["sha256"] != file["sha256"]) {
            let list = lock.first(project, List::Tests);
            return Err(drift(dev, list, Some((path, "package-changed")), ""));
        }
    }
    let program = lock_path(&project.root, &all[0].path)?;
    let Some(names) = lock.programs.get(&program).filter(|_| covered.is_err()) else {
        return covered;
    };
    // The list and the files of the program may hold members that it names.
    let found = Reached::of(plain)?;
    let same = found.names.is_subset(names)
        && (found.names.iter())
            .all(|name| records(&found.packages, name).eq(records(&lock.files, name)));
    let mut own = lock.own(&found);
    own.retain(|path, _| found.own.contains_key(path));
    for file in own.values_mut() {
        if let Some(imports) = file["imports"].as_object_mut() {
            imports.retain(|alias, _| !open::member_alias(alias));
        }
    }
    let policy = reviewed(plain[0].manifest.as_deref().unwrap_or(&Value::Null));
    let fits = if lock.entry == program {
        own == found.own
    } else {
        lock.policy().is_none_or(|held| held == policy)
    };
    if same && fits { Ok(()) } else { covered }
}

/// The programs that the development lock of a project lists.
#[cfg(feature = "lsp")]
pub(crate) fn recorded(root: &Path) -> Vec<PathBuf> {
    let lock = || {
        let app = Package::load(root.to_owned(), None, PathBuf::new()).ok()?;
        let text = read(&root.join(file_name(true)), &mut (LIMIT as u64)).ok()?;
        Lock::parse(&text, &Project::of(&app), true)
    };
    let programs = lock().map(|lock| lock.programs).unwrap_or_default();
    let programs = programs.into_keys().filter(|path| local_path(path));
    programs.map(|path| root.join(path)).collect()
}

/// Checks the lock for a command that uses a program. `--locked` fails on any
/// difference. Without it the developer's own edits refresh the lock.
pub fn lock_auto(modules: &[Module], locked: bool) -> Result<Value> {
    if locked {
        verify(modules, false, Mode::Locked, Demand::Always)
    } else {
        verify(modules, false, Mode::Refresh, Demand::Rights)
    }
}

/// What `kscript lock` changed for one program or the tests.
fn report(
    program: &str,
    old: Option<&Lock>,
    was: Option<&Names>,
    now: Option<(&Lock, &Names)>,
) -> Option<Value> {
    let none = Names::new();
    let (was, names) = (was.unwrap_or(&none), now.map_or(&none, |(_, names)| names));
    let had = old.map_or(Value::Null, |lock| rights(&lock.view(was)));
    let has = now.map_or(Value::Null, |(lock, names)| rights(&lock.view(names)));
    let moved = |from: &Value, to: &Value| {
        let mut moved = json!({});
        for (name, held) in to.as_object().into_iter().flatten() {
            let more = wider(&from[name.as_str()], held);
            if !more.is_empty() {
                moved[name] = json!(more);
            }
        }
        moved
    };
    let mut line = json!({"program":program});
    for (key, value) in [
        ("added", json!(names.difference(was).collect::<Vec<_>>())),
        ("removed", json!(was.difference(names).collect::<Vec<_>>())),
        ("rights", moved(&had, &has)),
        ("rightsRemoved", moved(&has, &had)),
    ] {
        if value != json!([]) && value != json!({}) {
            line[key] = value;
        }
    }
    if now.is_none() {
        line["missing"] = json!(true);
    }
    (now.is_none() || line.as_object().is_some_and(|line| line.len() > 1)).then_some(line)
}

/// Writes the lock after a review.
///
/// The main program re-reads every recorded program and the tests, and may
/// change any record. Another program or the tests (`test`) change their own
/// list only, and stop when that would change a record another list relies on.
/// A program whose file is gone leaves the lock.
fn relock(
    project: &Project,
    dev: bool,
    program: &str,
    test: bool,
    found: &Reached,
) -> Result<Value> {
    let path = project.root.join(file_name(dev));
    let old = if lock_exists(&path)? {
        let text = read(&path, &mut (LIMIT as u64))?;
        Some(Lock::parse(&text, project, dev))
    } else {
        None
    };
    let garbled = matches!(old, Some(None));
    let old = old.flatten();
    let leads = !test
        && match project.main() {
            Some(main) => main == program,
            None => old
                .as_ref()
                .is_none_or(|lock| lock.entry == program || lock.entry.is_empty()),
        };
    if garbled && !leads {
        // Its lists may be another program's, so this one does not drop them.
        return Err(drift(dev, List::Program(""), None, ""));
    }
    let mut lock = Lock {
        entry: old.as_ref().map_or(program, |lock| &lock.entry).to_owned(),
        programs: BTreeMap::new(),
        tests: None,
        permit: None,
        settings: BTreeMap::new(),
        files: Files::new(),
        dev,
    };
    let list = if test {
        List::Tests
    } else {
        List::Program(program)
    };
    let mut gone = vec![];
    if let Some(old) = &old {
        for (other, names) in &old.programs {
            if other == program || holds(project, other)? {
                lock.programs.insert(other.clone(), names.clone());
                lock.set(other, old.declares(other));
            } else {
                gone.push(other.clone());
            }
        }
        lock.tests.clone_from(&old.tests);
        lock.permit.clone_from(&old.permit);
        lock.files.clone_from(&old.files);
        if !leads {
            for name in &found.names {
                if !lock.shared(name, list)
                    || records(&found.packages, name).eq(records(&old.files, name))
                {
                    continue;
                }
                let path = changed(&old.files, &found.packages, name);
                let blocked = match &path {
                    Some(path) => (path.as_str(), "package-changed"),
                    None => (name.as_str(), "grant-widened"),
                };
                return Err(drift(dev, old.first(project, list), Some(blocked), ""));
            }
        }
    }
    if test {
        lock.tests = Some(found.names.clone());
        if let Some(permit) = &found.permit {
            lock.permit.clone_from(permit);
        }
    } else {
        lock.programs
            .insert(program.to_owned(), found.names.clone());
        lock.set(program, &found.settings);
    }
    if leads {
        // Everything else is read again as it is now.
        lock.files = found.own.clone();
        program.clone_into(&mut lock.entry);
        let others: Vec<String> = lock
            .programs
            .keys()
            .filter(|p| *p != program)
            .cloned()
            .collect();
        let mut fresh = vec![];
        for other in others {
            let graph = load(&project.root.join(&other), dev)?;
            let reached = Reached::of(&graph)?;
            lock.set(&other, &reached.settings);
            lock.programs.insert(other, reached.names.clone());
            fresh.push(reached);
        }
        #[cfg(feature = "testing")]
        if lock.tests.is_some() {
            let reached = crate::test_runner::reached(&project.root)?;
            lock.tests = Some(reached.names.clone());
            fresh.push(reached);
        }
        // Without the test runner their list stays as it was reviewed.
        #[cfg(not(feature = "testing"))]
        if let (Some(tests), Some(old)) = (&lock.tests, &old) {
            for name in tests {
                let files = records(&old.files, name);
                lock.files
                    .extend(files.map(|(p, f)| (p.clone(), f.clone())));
            }
        }
        for reached in fresh {
            lock.record(&reached);
        }
    } else if !test && (lock.entry == program || !lock.programs.contains_key(&lock.entry)) {
        lock.lead(program, found);
    } else if !lock.programs.contains_key(&lock.entry) {
        // The program that led the lock is gone, and the tests have no files
        // of their own in it.
        lock.lead(project.main().unwrap_or_default(), &Reached::default());
    }
    lock.record(found);
    lock.write(&path)?;
    let mut lines = vec![];
    for program in &gone {
        let was = old.as_ref().and_then(|old| old.programs.get(program));
        lines.extend(report(program, old.as_ref(), was, None));
    }
    for (program, names) in &lock.programs {
        let was = old.as_ref().and_then(|old| old.programs.get(program));
        lines.extend(report(program, old.as_ref(), was, Some((&lock, names))));
    }
    if let Some(names) = &lock.tests {
        let was = old.as_ref().and_then(|old| old.tests.as_ref());
        lines.extend(report("tests", old.as_ref(), was, Some((&lock, names))));
    }
    Ok(json!(lines))
}

/// The locks of a project as `lib update` finds them, before it moves a
/// library. It renews every one of them or none.
#[cfg(feature = "ide")]
pub(super) struct Renewal {
    root: PathBuf,
    /// Each lock that exists: whether it is the development one, and its text.
    locks: Vec<(bool, String)>,
    /// The digest of kscript.json as it is now.
    manifest: Value,
}

#[cfg(feature = "ide")]
impl Renewal {
    pub(super) fn of(app: &Package) -> Self {
        let locks = [false, true].into_iter().filter_map(|dev| {
            let path = app.root.join(file_name(dev));
            // One that cannot be read is there too, and holds nothing.
            let text = match lock_exists(&path) {
                Ok(false) => return None,
                Ok(true) => read(&path, &mut (LIMIT as u64)).unwrap_or_default(),
                Err(_) => String::new(),
            };
            Some((dev, text))
        });
        let manifest = app.manifest.as_deref();
        Self {
            root: app.root.clone(),
            locks: locks.collect(),
            manifest: manifest.map_or(Value::Null, |m| m["sha256"].clone()),
        }
    }

    /// Each program that a lock lists.
    pub(super) fn programs(&self) -> Vec<PathBuf> {
        let mut found = BTreeSet::new();
        for (_, text) in &self.locks {
            let lock = serde_json::from_str::<Value>(text).unwrap_or_default();
            for (program, _) in lock["programs"].as_object().into_iter().flatten() {
                let mut parts = Path::new(program).components();
                if parts.all(|part| matches!(part, Component::Normal(_))) {
                    found.insert(self.root.join(program));
                }
            }
        }
        found.into_iter().collect()
    }

    /// What happens to the locks, now that the libraries have moved. `moved`
    /// are those, and `clean` the ones whose folders hold what their pins name.
    /// `blocked` is why none can be renewed, when the update knows one already.
    pub(super) fn renew(self, moved: &Names, clean: &Names, blocked: Option<Value>) -> Value {
        if self.locks.is_empty() {
            return Value::Null;
        }
        let names: Vec<&str> = self.locks.iter().map(|(dev, _)| file_name(*dev)).collect();
        let why = match blocked.map_or_else(|| self.read_again(moved, clean), Err) {
            Ok(new) => match write_all(&new) {
                Ok(()) => return json!({"renewed": names}),
                Err(_) => json!({"why": "write"}),
            },
            Err(why) => why,
        };
        let run = self.locks.iter().map(|(dev, text)| {
            let tests = serde_json::from_str::<Value>(text)
                .is_ok_and(|lock| lock["programs"].as_object().is_some_and(Map::is_empty));
            let list = if tests {
                List::Tests
            } else {
                List::Program("")
            };
            command(list, *dev)
        });
        let mut kept = why;
        kept["kept"] = json!(names);
        kept["run"] = json!(run.collect::<Vec<_>>());
        kept
    }

    /// Every lock as it would be now, or why one of them may not be written.
    fn read_again<'a>(
        &'a self,
        moved: &Names,
        clean: &Names,
    ) -> Result<Vec<(PathBuf, &'a str, Lock)>> {
        let different = || json!({"why": "different"});
        let failed = |_| json!({"why": "compile"});
        let app = Package::load(self.root.clone(), None, PathBuf::new()).map_err(failed)?;
        let project = Project::of(&app);
        let mut all = vec![];
        for (dev, text) in &self.locks {
            let old = Lock::parse(text, &project, *dev).ok_or_else(different)?;
            // It was written for another kscript.json than the update found.
            let held = old.files.get(&old.entry);
            if held.is_some_and(|file| file["manifest"]["sha256"] != self.manifest) {
                return Err(different());
            }
            let new = old.reread(&project).map_err(failed)?;
            let new = new.ok_or_else(different)?;
            if let Some(why) = old.refusal(&new, moved, clean) {
                return Err(why);
            }
            all.push((project.root.join(file_name(*dev)), text.as_str(), new));
        }
        Ok(all)
    }
}

/// Writes each lock, or puts back the ones that were written.
#[cfg(feature = "ide")]
fn write_all(locks: &[(PathBuf, &str, Lock)]) -> Result<()> {
    for (at, (path, _, lock)) in locks.iter().enumerate() {
        if let Err(e) = lock.write(path) {
            for (path, old, _) in &locks[..at] {
                commit_lock(path, old)?;
            }
            return Err(e);
        }
    }
    Ok(())
}

#[cfg(feature = "ide")]
impl Lock {
    /// This lock with every program it lists, and the tests, read again as they
    /// are now. Nothing, when one of them cannot be.
    fn reread(&self, project: &Project) -> Result<Option<Self>> {
        let mut new = Self {
            entry: self.entry.clone(),
            programs: BTreeMap::new(),
            tests: None,
            permit: self.permit.clone(),
            settings: BTreeMap::new(),
            files: Files::new(),
            dev: self.dev,
        };
        let (mut leader, mut others) = (None, vec![]);
        for program in self.programs.keys() {
            if !holds(project, program)? {
                return Ok(None);
            }
            let reached = Reached::of(&load(&project.root.join(program), self.dev)?)?;
            new.set(program, &reached.settings);
            new.programs.insert(program.clone(), reached.names.clone());
            if *program == new.entry {
                new.files.extend(reached.own.clone());
                leader = Some(reached);
            } else {
                others.push(reached);
            }
        }
        if self.tests.is_some() {
            #[cfg(feature = "testing")]
            {
                let reached = crate::test_runner::reached(&project.root)?;
                new.tests = Some(reached.names.clone());
                others.push(reached);
            }
            #[cfg(not(feature = "testing"))]
            return Ok(None);
        }
        // As `kscript lock` does, the leader's records last.
        for reached in others.iter().chain(&leader) {
            new.record(reached);
        }
        Ok(Some(new))
    }

    /// Why `new` may not take the place of this lock after `lib update`: a list
    /// gains a right, or something differs that the update did not move.
    fn refusal(&self, new: &Self, moved: &Names, clean: &Names) -> Option<Value> {
        let programs = self.programs.iter();
        let programs = programs.map(|(program, was)| (was, new.programs.get(program)));
        let tests = self.tests.iter().map(|was| (was, new.tests.as_ref()));
        for (was, now) in programs.chain(tests) {
            let Some(now) = now else { continue };
            let (had, has) = (rights(&self.view(was)), rights(&new.view(now)));
            for (name, held) in has.as_object().into_iter().flatten() {
                let more = wider(&had[name.as_str()], held);
                if !more.is_empty() {
                    return Some(json!({"why": "right", "package": name, "rights": more}));
                }
            }
        }
        // The digest of kscript.json moves with the pins in it.
        let unpinned = |file: &Value| {
            let mut file = file.clone();
            if let Some(manifest) = file.get_mut("manifest").and_then(Value::as_object_mut) {
                manifest.remove("sha256");
            }
            file
        };
        let differs = new.files.iter().find(|(path, file)| {
            let old = self.files.get(*path);
            !match new.package(file) {
                Some(name) if moved.contains(name) => true,
                Some(name) => old.map_or(clean.contains(name), |old| old == *file),
                None => old.is_some_and(|old| unpinned(old) == unpinned(file)),
            }
        });
        match differs {
            Some((path, _)) => Some(json!({"why": "different", "file": path})),
            None if new.settings != self.settings => Some(json!({"why": "different"})),
            None => None,
        }
    }
}

/// `kscript lock` for the main program and `kscript lock FILE` for another.
pub fn lock_program(modules: &[Module]) -> Result<Value> {
    let (project, dev) = (&*modules[0].project, modules[0].dev);
    let found = Reached::of(modules)?;
    let program = lock_path(&project.root, &modules[0].path)?;
    let lines = relock(project, dev, &program, false, &found)?;
    let mut data = found.data(&program, dev);
    data["programs"] = lines;
    // One `kscript lock` renews the development lock of the project too. The
    // production lock is written by now, so a failure here is reported.
    if !dev && project.main() == Some(&program) {
        let kept = |why: Value| Some(json!({"kept": file_name(true), "why": why}));
        if let Some(done) = renew_development(project, &program).unwrap_or_else(kept) {
            data["development"] = done;
        }
    }
    Ok(data)
}

/// Renews kscript.dev.lock, when the project has one that the main program or
/// only the tests are on. Says why when it is there and stays as it was.
fn renew_development(project: &Project, main: &str) -> Result<Option<Value>> {
    let path = project.root.join(file_name(true));
    if !lock_exists(&path)? {
        return Ok(None);
    }
    let kept = |why: &str| Ok(Some(json!({"kept": file_name(true), "why": why})));
    let renewed = |lines: Value| Ok(Some(json!({"programs": lines})));
    let Some(old) = Lock::parse(&read(&path, &mut (LIMIT as u64))?, project, true) else {
        return kept("It cannot be read as a lock of this project");
    };
    if old.programs.contains_key(main) {
        let found = Reached::of(&load(&project.root.join(main), true)?)?;
        return renewed(relock(project, true, main, false, &found)?);
    }
    #[cfg(feature = "testing")]
    if old.programs.is_empty() && old.tests.is_some() {
        let found = crate::test_runner::reached(&project.root)?;
        return renewed(relock(project, true, "", true, &found)?);
    }
    kept("It does not list the main program")
}

/// The digest of `tests.json` that the lock of the tests records.
#[cfg(feature = "testing")]
pub(crate) fn permitted(root: &Path) -> Option<String> {
    let text = read(&root.join(file_name(true)), &mut (LIMIT as u64)).ok()?;
    let data: Value = serde_json::from_str(&text).ok()?;
    data["permit"].as_str().map(str::to_owned)
}

/// `kscript lock --tests`: what every test file and example of the project
/// reaches, in kscript.dev.lock.
#[cfg(feature = "testing")]
pub fn lock_tests(dir: &Path) -> Result<Value> {
    let dir = dir.canonicalize().map_err(|_| denied())?;
    let root = project_root(&dir)?.unwrap_or(&dir).to_owned();
    let mut found = crate::test_runner::reached(&root)?;
    found.permit = Some(crate::test_runner::permit_digest(&root)?);
    let app = Package::load(root, None, PathBuf::new())?;
    let lines = relock(&Project::of(&app), true, "", true, &found)?;
    Ok(json!({"tests":found.names,"programs":lines}))
}

/// Follow the graph generated from the parsed sources only after comparing
/// the entire lock. No paths or hashes are taken from an untrusted lockfile.
pub fn why(modules: &[Module], package: &str) -> Result<Value> {
    let data = verify(modules, false, Mode::Locked, Demand::Always)?;
    if package != MCP && !identity(package) {
        return Err(error(
            "KS_PACKAGE_ID",
            "Use a qualified name such as acme/math",
        ));
    }
    let files = data["files"].as_object().unwrap();
    let missing = || {
        error(
            "KS_PACKAGE_NOT_FOUND",
            "No reachable dependency with that name",
        )
    };
    let name = |m: &Module| {
        m.manifest
            .as_ref()
            .map_or(Value::Null, |v| v["name"].clone())
    };
    if name(&modules[0]) == package {
        return Err(missing());
    }

    // Breadth-first traversal with sorted aliases gives one stable shortest
    // explanation even for shared modules with many possible import chains.
    // Walk the parsed graph: the lock no longer lists the app's own imports,
    // and the comparison above already pinned every package edge in it.
    let mut parents = BTreeMap::new();
    let mut seen = BTreeSet::from([0]);
    let mut queue = VecDeque::from([0]);
    let found = loop {
        let id = queue.pop_front().ok_or_else(missing)?;
        if name(&modules[id]) == package {
            break id;
        }
        for (alias, &child) in &modules[id].imports {
            if seen.insert(child) {
                parents.insert(child, (id, alias));
                queue.push_back(child);
            }
        }
    };
    let root = &modules[0].project.root;
    let entry = lock_path(root, &modules[found].path)?;
    let entry = files.get_key_value(&entry).ok_or_else(missing)?.0.as_str();
    let mut chain = Vec::new();
    let mut to = found;
    while let Some(&(from, alias)) = parents.get(&to) {
        let mut edge = json!({
            "from":lock_path(root, &modules[from].path)?, "alias":alias,
            "to":lock_path(root, &modules[to].path)?, "package":name(&modules[to])
        });
        // The bundle that offers a member. It is no importer of it.
        let bundle = alias
            .rsplit_once('.')
            .and_then(|(bundle, _)| modules[from].imports.get(bundle));
        if let Some(&bundle) = bundle {
            edge["via"] = name(&modules[bundle]);
        }
        chain.push(edge);
        to = from;
    }
    chain.reverse();
    let manifest = &files[entry]["manifest"];
    let sources = files
        .iter()
        .filter(|(_, file)| file["manifest"]["name"] == package);
    let sources = ordered(sources.map(|(path, file)| (path, &file["sha256"])));
    let mut detail = json!({
        "package":package, "version":manifest["version"], "origin":"local",
        "entry":entry, "manifestSha256":manifest["sha256"], "sourceSha256":sources,
        "effectiveGrants":[], "chain":chain
    });
    if let Some(parts) = manifest.get("parts") {
        detail["contractSha256"] = parts.clone();
    }
    #[cfg(feature = "host")]
    if let Some(grants) = manifest.get("hostDelegated") {
        detail["effectiveGrants"] = grants.clone();
    }
    for key in [
        "serviceDelegated",
        "listenDelegated",
        "writeDelegated",
        "editDelegated",
        "handlersDelegated",
    ] {
        if manifest[key] == true {
            detail[key] = json!(true);
        }
    }
    Ok(detail)
}
