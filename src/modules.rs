//! Resolve local source imports once, before binding. The entry's directory is
//! the project root. Like the copy prototype, this assumes a stationary tree.
use crate::json::json;
use crate::maps::{BTreeMap, BTreeSet, distinct, ordered};
#[cfg(feature = "host")]
use crate::syntax::E;
use crate::syntax::{self, S, Stmt};
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::VecDeque,
    fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    rc::Rc,
};

#[cfg(all(feature = "host", feature = "ide"))]
mod at_once;
#[cfg(feature = "host")]
mod blocks;
#[cfg(feature = "lsp")]
pub(crate) mod buffers;
pub(crate) mod defaults;
#[cfg(feature = "host")]
pub(crate) mod environment;
#[cfg(feature = "host")]
mod grants;
#[cfg(feature = "host")]
pub(crate) mod http;
pub(crate) mod index;
#[cfg(all(feature = "host", feature = "ide"))]
mod jobs;
#[cfg(any(feature = "host", feature = "lsp"))]
mod library_copy;
#[cfg(feature = "host")]
mod live;
mod locks;
pub(crate) mod route_table;
mod source;
pub use source::Source;
mod manifest;
#[cfg(feature = "testing")]
pub(crate) use manifest::TestSettings;
pub(crate) use manifest::release;
pub(crate) use manifest::test_settings;
#[cfg(feature = "host")]
pub(crate) use manifest::{escaped, nearest};
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) use manifest::{series, set_version_pin};
mod members;
pub(crate) mod mistakes;
mod named;
pub(crate) mod named_rules;
mod publisher;
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) mod shell;
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) use at_once::{at_once, take_at_once};
#[cfg(feature = "ide")]
pub(crate) use blocks::load_call;
#[cfg(feature = "host")]
pub(crate) mod site;
#[cfg(feature = "host")]
pub(crate) use grants::Grants;
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) use jobs::{WORK, Worker, load_worker};
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) use locks::file_name as lock_name;
#[cfg_attr(not(feature = "testing"), allow(unused_imports))]
pub(crate) use locks::{Mode, verify};
#[cfg(feature = "testing")]
pub(crate) use locks::{Reached, lock_tests};
pub(crate) use locks::{lock_auto, lock_program, why};
use members::Loader;
pub(crate) use members::{Member, word};
use mistakes::Mistakes;
#[cfg(feature = "lsp")]
#[path = "modules/open.rs"]
pub(crate) mod open;

/// The project a program belongs to. Its locks are beside its kscript.json.
#[derive(Debug, Default)]
pub(crate) struct Project {
    pub(crate) root: PathBuf,
    /// `main` of the manifest.
    main: Option<String>,
    /// The name of the library under test.
    #[cfg(feature = "host")]
    tested: Option<String>,
    /// Its folder.
    #[cfg(feature = "host")]
    pub(crate) folder: Option<PathBuf>,
    /// The program is a test of a library, and the project is the one around
    /// that library. Such a test sees nothing else of it.
    pub(crate) library: bool,
}

impl Project {
    fn of(app: &Package) -> Self {
        Self {
            root: app.root.clone(),
            main: app.main.clone(),
            #[cfg(feature = "host")]
            tested: None,
            #[cfg(feature = "host")]
            folder: None,
            library: false,
        }
    }

    /// The main program as a path from the root: `main` of the manifest, else
    /// main.kscript, as `kscript run` without a file chooses it.
    fn main(&self) -> Option<&str> {
        const MAIN: &str = "main.kscript";
        let found = || self.root.join(MAIN).symlink_metadata().is_ok();
        self.main.as_deref().or_else(|| found().then_some(MAIN))
    }
}

#[derive(Debug)]
#[cfg_attr(feature = "lsp", derive(Clone))]
pub struct Module {
    pub(crate) project: Rc<Project>,
    pub path: PathBuf,
    #[cfg(feature = "lsp")]
    pub(crate) parts: Vec<(PathBuf, String)>,
    // The file sits inside a dependency the application pins, so its bytes
    // are fixed by that pin and no editor refactor may write to them.
    #[cfg(feature = "lsp")]
    pub(crate) pinned: bool,
    // F17: the literal path and hidden alias of each file an `app` block lists.
    #[cfg(feature = "lsp")]
    pub(crate) listed: Vec<(String, String)>,
    manifest: Option<Rc<Value>>,
    // The resolver placed this file in the application package itself, not
    // in a dependency. Never derived from a path or the lockfile.
    local: bool,
    // The file is a package's. A library's own test reads its files without
    // the application's rights, so those are neither local nor a package's.
    package: bool,
    /// Whether the file may give the database SQL that it built itself: see
    /// `Graph::builds_sql`.
    pub(crate) builds_sql: bool,
    dev: bool,
    pub source: Source,
    pub imports: BTreeMap<String, usize>,
    /// Each listed name and the alias of the import that lists it.
    pub(crate) named: BTreeMap<String, String>,
    /// The libraries a bundle offers, by the name it gives each.
    pub(crate) members: Vec<Member>,
    /// Where the file first names each member of a bundle, by its alias.
    #[cfg(feature = "host")]
    pub(crate) brought: Vec<(String, (usize, usize))>,
    pub stmts: Vec<Stmt>,
    // Statement offsets are relative to each part, not the package entry.
    part_starts: Vec<(usize, PathBuf)>,
    #[cfg(feature = "host")]
    pub(crate) service_access: bool,
    #[cfg(feature = "host")]
    pub(crate) listen_access: bool,
    // May keep files through a reviewed adapter: new ones, or over others.
    #[cfg(feature = "host")]
    write_access: bool,
    #[cfg(feature = "host")]
    edit_access: bool,
    // May run what the application's own files gave it, with their rights.
    #[cfg(feature = "host")]
    handlers: bool,
    // The application itself names this package and its folder. A name alone
    // says nothing: any library can bring a package called like another one.
    #[cfg(feature = "host")]
    chosen: bool,
    #[cfg(feature = "host")]
    pub(crate) grants: Grants,
}

impl Module {
    /// Whether a function of this library takes a model's records or names
    /// their columns, as a database library does. A block that only holds
    /// values, such as settings, is filled by data and stays as it is.
    pub(crate) fn keeps_records(&self) -> bool {
        const TAKES: [&str; 5] = [
            "Self.Field",
            "Self.Partial",
            "Self.New",
            "Self.Filter",
            "list<Self.Field>",
        ];
        self.stmts.iter().any(|stmt| {
            let S::Fn(f) = &stmt.kind else {
                return false;
            };
            f.params
                .iter()
                .any(|p| TAKES.iter().any(|ty| p.ty.starts_with(ty)))
        })
    }

    /// Whether a method lookup sees `name` through the import `alias`.
    pub(crate) fn exposes(&self, alias: &str, name: &str) -> bool {
        !syntax::is_hidden_alias(alias) || self.named.get(name).is_some_and(|a| a == alias)
    }

    /// The module and the rest of a name written after an import alias. The
    /// alias of a bundle's member has a dot of its own, so the longest wins.
    pub(crate) fn qualified<'a>(&self, name: &'a str) -> Option<(usize, &'a str)> {
        let mut dots = name.rmatch_indices('.');
        dots.find_map(|(at, _)| Some((*self.imports.get(&name[..at])?, &name[at + 1..])))
    }

    /// The package and the file in it, the same on every host.
    #[cfg(feature = "host")]
    fn place(&self) -> String {
        let file = match self.path.strip_prefix(&self.project.root) {
            Ok(file) if self.local => file.to_string_lossy(),
            _ => self.path.file_name().unwrap_or_default().to_string_lossy(),
        };
        format!("{}:{file}", self.package().unwrap_or_default())
    }

    /// Whether both files came with one package.
    pub(crate) fn same_package(&self, other: &Module) -> bool {
        self.manifest.is_some() && self.package == other.package && self.manifest == other.manifest
    }

    /// The identity of the package the file belongs to.
    /// The further databases that the application lists on this package.
    pub(crate) fn databases(&self) -> impl Iterator<Item = &str> {
        let listed = self.manifest.as_ref();
        let listed = listed.and_then(|m| m["databasesDelegated"].as_array());
        listed.into_iter().flatten().filter_map(Value::as_str)
    }

    pub(crate) fn package(&self) -> Option<&str> {
        self.manifest.as_ref()?["name"].as_str()
    }
}

#[cfg(feature = "host")]
const ROUTES: &str = "kscript/routes";

/// Test status belongs to the defining file, never a directory, import
/// alias, command-line profile or the caller's suite.
pub(crate) fn is_test_source(path: &Path) -> bool {
    path.as_os_str()
        .as_encoded_bytes()
        .ends_with(b".test.kscript")
}

// A case-insensitive file system opens a test module under any spelling of
// its suffix. Production imports refuse every such spelling on all hosts.
fn test_spelling(path: &Path) -> bool {
    const SUFFIX: &[u8] = b".test.kscript";
    let name = path.as_os_str().as_encoded_bytes();
    name.len() >= SUFFIX.len() && name[name.len() - SUFFIX.len()..].eq_ignore_ascii_case(SUFFIX)
}

impl Module {
    /// A digest of everything this module was read from. The manifest holds
    /// the digests of its contract files.
    pub(crate) fn fingerprint(&self) -> String {
        let manifest = self.manifest.as_ref().map(|m| m.to_string());
        let source = digest(&self.source);
        digest(&format!("{source} {}", manifest.unwrap_or_default()))
    }

    /// What a lock records of the manifest. Its digest covers the settings, so
    /// no lock repeats a value.
    fn pinned_manifest(&self) -> Option<Value> {
        let mut manifest = self.manifest.as_deref()?.clone();
        if let Some(fields) = manifest.as_object_mut() {
            fields.remove("lineEnds");
            for (read, exact) in [("lockSha256", "sha256"), ("lockParts", "parts")] {
                if let Some(value) = fields.remove(read) {
                    fields.insert(exact.into(), value);
                }
            }
            for key in ["settings", "environments", "port", "log"] {
                fields.remove(key);
            }
            // How an application is checked changes nothing that it runs.
            if !self.package {
                fields.remove("check");
                fields.remove("fmt");
                fields.remove("agents");
            }
        }
        // The program holds the text of the own 500 page, so the lock does too.
        if !self.package
            && let Some(file) = manifest["httpPolicy"]["errorPage"][0].as_str()
            && let Ok(page) = error_page(&self.project.root, file)
        {
            manifest["httpPolicy"]["errorPageSha256"] = json!(digest(&page));
        }
        Some(manifest)
    }

    /// What a running site never takes over by itself: the port, what
    /// kscript.json gives to packages, and the packages. Another one than
    /// before means a restart.
    #[cfg(all(feature = "host", feature = "ide"))]
    pub(crate) fn fixed(modules: &[Self]) -> (String, BTreeMap<PathBuf, (String, bool)>) {
        let first = &modules[0];
        let mut manifest = first.pinned_manifest().unwrap_or_default();
        if let Some(fields) = manifest.as_object_mut() {
            for key in ["http", "httpPolicy"] {
                fields.remove(key);
            }
        }
        let chosen = environment::chosen();
        let port = first.port(chosen.as_ref().map(|(name, _)| name.as_str()));
        let packages = modules.iter().filter(|m| m.package).map(|m| {
            let rights = m.grants.any() || m.listen_access || m.write_access || m.edit_access;
            (
                m.path.clone(),
                (m.fingerprint(), rights || m.service_access),
            )
        });
        (digest(&format!("{port:?} {manifest}")), packages.collect())
    }

    /// Every file it was read from.
    #[cfg(all(feature = "host", feature = "ide"))]
    pub(crate) fn files(&self) -> impl Iterator<Item = &Path> {
        let parts = self.part_starts.iter().map(|(_, part)| part.as_path());
        parts.chain([self.path.as_path()])
    }

    /// The folder of kscript.json.
    #[cfg(feature = "host")]
    pub(crate) fn root(&self) -> &Path {
        &self.project.root
    }

    /// Choose the environment this program runs in, when the project has any.
    #[cfg(feature = "host")]
    pub(crate) fn start_environment(&self) -> Result<()> {
        let manifest = self.manifest.as_deref();
        if manifest.is_some_and(|m| m.get("environments").is_some()) {
            environment::start(&self.project.root, manifest)?;
        }
        Ok(())
    }

    /// Say where in kscript.json, or in the launch setup, a setting is wrong.
    #[cfg(feature = "host")]
    pub(crate) fn in_manifest(&self, mut found: Value, layer: Option<&str>) -> Value {
        let path = self.project.root.join(MANIFEST);
        let Some(layer) = layer else {
            return at(found, &path.with_file_name("environments.kscript"), None);
        };
        let key = found["key"].as_str().unwrap_or_default();
        let pointer = format!("{layer}{key}");
        if let Ok(text) = read(&path, &mut (64 * 1024)) {
            let value = found["reason"] != "unknownKey";
            found = manifest::locate(found, &text, &pointer, value);
        }
        found["file"] = json!(path.to_string_lossy());
        found
    }

    /// The `check` of the kscript.json of this file.
    pub(crate) fn check_settings(&self) -> Option<&Value> {
        self.manifest.as_ref()?.get("check")
    }

    /// What `log` in kscript.json says, as the flags that would say it: the
    /// project's, then the chosen environment's in its place.
    #[cfg(feature = "host")]
    pub(crate) fn log(&self, environment: Option<&str>) -> Vec<(&'static str, &str)> {
        let Some(manifest) = self.manifest.as_deref() else {
            return vec![];
        };
        let own = environment.map(|name| &manifest["environments"][name]["log"]);
        [Some(&manifest["log"]), own]
            .into_iter()
            .flatten()
            .flat_map(|log| {
                [("--log-level", "level"), ("--log-format", "format")]
                    .into_iter()
                    .filter_map(|(flag, key)| Some((flag, log[key].as_str()?)))
            })
            .collect()
    }

    /// The function that `log.send` names: the chosen environment's, else the
    /// project's. Only the application's own file is read.
    #[cfg(feature = "host")]
    pub(crate) fn log_send(&self, environment: Option<&str>) -> Option<&str> {
        let manifest = self.manifest.as_deref()?;
        let own =
            environment.and_then(|name| manifest["environments"][name]["log"]["send"].as_str());
        own.or_else(|| manifest["log"]["send"].as_str())
    }

    /// The port kscript.json gives the chosen environment, or the project.
    #[cfg(feature = "host")]
    pub(crate) fn port(&self, environment: Option<&str>) -> Option<u64> {
        let manifest = self.manifest.as_ref()?;
        let own = environment.and_then(|name| manifest["environments"][name]["port"].as_u64());
        own.or_else(|| manifest["port"].as_u64())
    }

    /// The application's own file, not a package's.
    pub(crate) fn is_local(&self) -> bool {
        self.local
    }

    /// The identity of each library this one offers, by its name here.
    pub(crate) fn offers(&self) -> Value {
        let mut offers = serde_json::Map::new();
        for member in &self.members {
            offers.insert(member.name.clone(), json!(member.id));
        }
        Value::Object(offers)
    }

    /// The library this one offers as `name`.
    pub(crate) fn member(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.name == name)
    }

    /// The entry file's own statements, without contract parts, whose
    /// offsets point into other files.
    pub(crate) fn own_statements(&self) -> &[Stmt] {
        let end = self.part_starts.first().map_or(self.stmts.len(), |p| p.0);
        &self.stmts[..end.min(self.stmts.len())]
    }

    pub(crate) fn statement_file(&self, index: usize) -> &Path {
        self.part_starts
            .iter()
            .rev()
            .find(|(first, _)| *first <= index)
            .map_or(&self.path, |(_, path)| path)
    }

    // A workspace overlay has the same paths, but its content and statement
    // counts may differ. Never carry trust from the on-disk adapter across it.
    #[cfg(feature = "lsp")]
    pub(crate) fn overlay_part(&mut self, index: usize, text: &str) -> Option<()> {
        let (first, path) = self.part_starts.get_mut(index)?;
        *first = self.stmts.len();
        let name = path.file_name()?.to_str()?;
        let manifest = Rc::make_mut(self.manifest.as_mut()?);
        *manifest.get_mut("parts")?.get_mut(name)? = json!(digest(text));
        Some(())
    }
}

/// The packages of KScript that write SQL of their own: see `Graph::builds_sql`.
const SQL_PACKAGES: [&str; 4] = [
    "kscript/database",
    "kscript/migration",
    "kscript/orm",
    "kscript/sql",
];

// An application may pass data to these reviewed adapters. A dependency
// cannot acquire their host interface by copying a name or changing code.
#[cfg(feature = "host")]
impl Module {
    // Delegation permits calls into the reviewed adapter only. It never
    // enables raw host primitives in the caller.
    pub(crate) fn allows_adapter(&self, target: &Module) -> bool {
        match target.manifest.as_ref().and_then(|m| m["name"].as_str()) {
            Some("kscript/service") => self.service_access,
            Some("kscript/http" | "kscript/socket") => self.listen_access,
            // Only its questions need a right: see `RIGHTS`.
            Some("kscript/terminal") => true,
            _ => false,
        }
    }

    /// A refusal for want of the rights that calls into `target` need.
    pub(crate) fn lacks(&self, target: &Module, mut refusal: Value) -> Value {
        let adapter = target.host_adapter() && !self.allows_adapter(target);
        let service = target.package() == Some("kscript/service");
        let service = adapter && service || target.service_access && !self.service_access;
        let listen = matches!(target.package(), Some("kscript/http" | "kscript/socket"));
        let listen = adapter && listen || target.listen_access && !self.listen_access;
        let host = self.grants.lacking(&target.grants);
        self.wants(
            &mut refusal,
            host,
            &[("listen", listen), ("service", service)],
        );
        refusal
    }

    /// A refusal to run a function of the application with its rights.
    pub(crate) fn lacks_handlers(&self, at: (usize, usize)) -> Value {
        let mut refusal = syntax::diagnostic_at(
            "KS_GRANT",
            "This library calls a function of the application that uses a right the library does not have",
            at.0,
            at.1,
        );
        self.wants(&mut refusal, vec![], &[("handlers", true)]);
        refusal
    }

    /// Records the package a refusal is about, the rights it `needs`, and what
    /// the application may add to its declaration to `allow` them.
    pub(crate) fn wants(&self, refusal: &mut Value, host: Vec<String>, adapters: &[(&str, bool)]) {
        let mut allow = json!({});
        let mut needs = host.clone();
        let off = self.manifest.as_deref().map(|info| &info["refusedRights"]);
        let off = off.and_then(Value::as_array);
        for (field, _) in adapters.iter().filter(|(_, lacks)| *lacks) {
            // Nothing offers to turn a `false` of the project into `true`.
            if off.is_some_and(|off| off.iter().any(|right| right == field)) {
                refusal["off"] = json!(field);
                continue;
            }
            allow[field] = json!(true);
            needs.push((*field).into());
        }
        if !host.is_empty() {
            allow["host"] = json!([self.grants.names(), host].concat());
        }
        refusal["package"] = json!(self.package());
        if self
            .manifest
            .as_ref()
            .is_some_and(|info| info["otherVersion"] == true)
        {
            refusal["otherVersion"] = json!(true);
        }
        refusal["needs"] = json!(needs);
        refusal["allow"] = allow;
    }

    /// The manifest gave this package the `listen` right or delegation.
    pub(crate) fn may_listen(&self) -> bool {
        self.listen_access || self.grants.listens()
    }

    /// The manifest lets this package save new files.
    pub(crate) fn may_write(&self) -> bool {
        self.write_access || self.grants.writes()
    }

    /// The manifest lets this package replace files.
    pub(crate) fn may_edit(&self) -> bool {
        self.edit_access || self.grants.edits()
    }

    /// The program that belongs to this package: see `own.rs`. The application
    /// has none, whatever its name is, nor has a package that only a library
    /// brought.
    pub(crate) fn program(&self) -> Option<&'static str> {
        let package = self.package().filter(|_| self.chosen && !self.local)?;
        let owner = crate::own::OWNERS.iter().find(|(name, _)| *name == package);
        owner.map(|(_, program)| *program)
    }

    /// Whether this is the `kscript/routes` that the application itself names.
    /// Neither a file of the application is, whatever it exports, nor a package
    /// of that name which only a library brought.
    pub(crate) fn chosen_routes(&self) -> bool {
        self.chosen && !self.local && self.package() == Some(ROUTES)
    }

    /// The same, or a file of `kscript/routes` in a test of that library, which
    /// has no application to name it.
    pub(crate) fn trusted_routes(&self) -> bool {
        let tested = !self.package && !self.local && self.package() == Some(ROUTES);
        self.chosen_routes() || tested
    }

    /// Whether the application's functions keep its rights when this package
    /// calls them, as its button handlers do.
    pub(crate) fn runs_handlers(&self) -> bool {
        self.handlers || self.program().is_some()
    }

    #[cfg(feature = "host")]
    pub(crate) fn http_adapter(&self) -> bool {
        self.host_adapter()
            && self
                .manifest
                .as_ref()
                .is_some_and(|m| m["name"] == "kscript/http")
    }

    /// Reviewed adapters whose `listed` and (where defined) `errorPage`
    /// return empty values with no policy. Count even environment headers.
    #[cfg(feature = "host")]
    pub(crate) fn empty_http_policy(&self, root: &Module) -> bool {
        self.http_adapter()
            && HTTP_ADAPTERS[5..].contains(&self.source.digest())
            && root
                .manifest
                .as_ref()
                .and_then(|m| m.get("httpPolicy"))
                .is_none_or(|p| p.as_object().is_some_and(|fields| fields.is_empty()))
    }

    #[cfg(feature = "host")]
    pub(crate) fn files_adapter(&self) -> bool {
        self.package() == Some("kscript/io") && self.host_adapter()
    }

    /// The one library that reads the application's settings, or a package the
    /// application delegates `settings` to.
    pub(crate) fn settings_library(&self) -> bool {
        self.grants.settings() || self.names_settings() && self.host_adapter()
    }

    /// What `allowPlainHttp` of this application lists, one a line.
    #[cfg(feature = "host")]
    pub(crate) fn plain_http(&self) -> Option<String> {
        let listed = self.manifest.as_ref()?["allowPlainHttp"].as_array()?;
        let listed: Vec<_> = listed.iter().filter_map(Value::as_str).collect();
        (!listed.is_empty()).then(|| listed.join("\n"))
    }

    /// Whether a service of this application writes a line for every request.
    #[cfg(feature = "host")]
    pub(crate) fn logs_requests(&self) -> bool {
        let manifest = self.manifest.as_ref();
        manifest.is_some_and(|m| m["httpPolicy"]["log"].is_array())
    }

    /// The package has the name of that library, whatever it holds.
    pub(crate) fn names_settings(&self) -> bool {
        let manifest = self.manifest.as_ref();
        manifest.is_some_and(|m| m["name"] == "kscript/settings")
    }

    /// The package of that name as the application declares it, or a file of
    /// the project itself under that name, as in a library's own test.
    #[cfg(feature = "host")]
    pub(crate) fn declared_as(&self, name: &str) -> bool {
        (self.chosen || !self.package) && self.package() == Some(name)
            // Its own test may read a file of the library by a path.
            || !self.local && !self.package && self.project.tested.as_deref() == Some(name)
    }

    /// A file of the one package that may ask the program of a project.
    #[cfg(all(feature = "host", feature = "testing"))]
    pub(crate) fn asks_app(&self) -> bool {
        self.declared_as(crate::test_app::PACKAGE)
    }

    /// A file of the library whose functions ask the runner of a test.
    #[cfg(feature = "host")]
    pub(crate) fn tests(&self) -> bool {
        self.declared_as("kscript/test")
    }

    /// A file of the client of web services, which can be faked in a test.
    #[cfg(feature = "host")]
    pub(crate) fn calls_web(&self) -> bool {
        self.declared_as("kscript/client")
    }

    /// Every library may read the clock, draw random bytes and log, with no
    /// right (docs/security.md#clock-and-environment, #what-a-log-line-holds).
    /// The files of the application use a library for each of them, as for any
    /// host operation.
    /// Whether the file is the application's own, not a package's.
    #[cfg(feature = "host")]
    pub(crate) fn own(&self) -> bool {
        self.local
    }

    #[cfg(feature = "host")]
    pub(crate) fn free_host(&self, name: &str) -> bool {
        // The worker's own file gives a job with `timeout:` its time.
        #[cfg(feature = "ide")]
        if name == "hostRunning" && self.path == Path::new(WORK) {
            return true;
        }
        !self.local
            && (matches!(
                name,
                "hostClock"
                    | "hostSleep"
                    | "hostRandom"
                    | "hostSetClock"
                    | "hostLog"
                    | "hostLogs"
                    | "hostLogged"
            ) || name.starts_with("hostTest") && (self.tests() || self.calls_web()))
            // It gives a task its time, which no other package may take away.
            || name == "hostRunning" && self.declared_as("kscript/schedule")
    }

    /// A file of the one package that may hold the clock of a test.
    #[cfg(feature = "host")]
    pub(crate) fn sets_clock(&self) -> bool {
        self.declared_as("kscript/clock")
    }

    /// A file of the one package that draws components.
    #[cfg(feature = "host")]
    pub(crate) fn draws(&self) -> bool {
        self.declared_as("kscript/component")
    }

    /// Whether this file may call the functions of [`Module::draws`] that say
    /// what was pressed and what the page keeps. Another package could sign a
    /// state that no visitor reached.
    #[cfg(feature = "host")]
    pub(crate) fn steers(&self) -> bool {
        self.local || self.draws() || self.trusted_routes()
    }

    /// Whether this file may call `name` of this module. The wider policy of a
    /// live page is for the package that knows whether one was drawn, and only
    /// that package sends a script which a visitor did not write.
    #[cfg(feature = "host")]
    pub(crate) fn opens(&self, name: &str, caller: &Module) -> bool {
        !matches!(name, "respondLive" | "respondScript")
            || self.package() != Some("kscript/http")
            || caller.package() == Some("kscript/http")
            || caller.trusted_routes()
    }

    pub(crate) fn host_adapter(&self) -> bool {
        self.manifest.as_ref().is_some_and(|m| {
            m["name"]
                .as_str()
                .is_some_and(|name| reviewed(name, &self.source, m.get("parts")))
        })
    }

    /// The name of an adapter whose files are not the reviewed ones: another
    /// version of it, or a changed copy.
    pub(crate) fn unreviewed(&self) -> Option<&str> {
        let name = self.package()?;
        let known = REVIEWED.iter().any(|(package, ..)| *package == name);
        (known && !self.host_adapter()).then_some(name)
    }
}

/// Only the application gives a right, so a library that lacks one is reported
/// at the statement of the application that brings the library in: its import,
/// or the first use of a bundle's member. The library's own place stays as
/// `related`.
#[cold]
pub(crate) fn explained(modules: &[Module], mut e: Value) -> Value {
    if let Some(also) = e.get_mut("also").and_then(Value::as_array_mut) {
        for other in also {
            *other = explained(modules, other.take());
        }
    }
    #[cfg(feature = "lsp")]
    let e = open::suggested(modules, e);
    #[cfg(feature = "host")]
    if let Some(e) = line_ends(modules, &e) {
        return e;
    }
    #[cfg(feature = "host")]
    return grant_place(modules, &e).unwrap_or(e);
    #[cfg(not(feature = "host"))]
    {
        let _ = modules;
        e
    }
}

/// The refusal of a copy that is what was reviewed or signed, but for the line
/// ends that Git gave it.
#[cfg(feature = "host")]
fn line_ends(modules: &[Module], e: &Value) -> Option<Value> {
    let package = e["package"].as_str()?;
    let folder = modules.iter().find_map(|module| {
        let info = module.manifest.as_deref()?;
        let folder = info.get("lineEnds")?.as_str()?;
        (info["name"] == package).then_some(folder)
    })?;
    let mut e = e.clone();
    e["message"] = json!(format!(
        "Git changed the line ends of {package} from LF to CRLF, so it is no longer the copy \
         that was signed"
    ));
    e["help"] = json!(line_ends_help(folder));
    Some(e)
}

/// How to get the signed bytes back. A foreign project chooses the name of a
/// folder, so it goes into a command to paste only when it is a plain one.
#[cfg(feature = "host")]
fn line_ends_help(folder: &str) -> String {
    let plain = folder.split('/').all(|part| {
        !matches!(part, "" | "." | "..")
            && !part.starts_with('-')
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    });
    let start = format!(
        "Add the line {} to .gitattributes of the project and commit it. Then",
        crate::starters::LINE_ENDS
    );
    match plain {
        true => format!(
            "{start} get the files again, which discards changes in that folder that are not \
             committed: git rm -r -q --cached \"{folder}\" and git checkout HEAD -- \"{folder}\""
        ),
        false => format!(
            "{start} remove the files of that library's folder from the index of Git and check \
             them out again from the last commit, which discards changes there that are not \
             committed."
        ),
    }
}

#[cfg(feature = "host")]
fn grant_place(modules: &[Module], e: &Value) -> Option<Value> {
    let needs = e["needs"].as_array()?;
    let package = e["package"].as_str()?;
    // The nearest file of the application, breadth first.
    let mut reached: BTreeMap<usize, (usize, &str)> = BTreeMap::new();
    let mut queue: VecDeque<usize> = (0..modules.len()).filter(|&m| modules[m].local).collect();
    let target = loop {
        let id = queue.pop_front()?;
        if !modules[id].local && modules[id].package() == Some(package) {
            break id;
        }
        for (alias, &next) in &modules[id].imports {
            if !modules[next].local && !reached.contains_key(&next) {
                reached.insert(next, (id, alias));
                queue.push_back(next);
            }
        }
    };
    let (mut from, mut alias) = reached[&target];
    while !modules[from].local {
        (from, alias) = reached[&from];
    }
    let module = &modules[from];
    let import = |s: &Stmt| matches!(&s.kind, S::Import { alias: a, .. } if a == alias);
    let (start, end) = match module.brought.iter().find(|(a, _)| a == alias) {
        Some((_, at)) => *at,
        None => module
            .stmts
            .iter()
            .find(|s| import(s))
            .map(|s| (s.start, s.end))?,
    };
    let words: Vec<&str> = needs.iter().filter_map(Value::as_str).collect();
    let mut add = String::new();
    for (field, value) in e["allow"].as_object()? {
        add = format!("{add}, \"{field}\": {value}");
    }
    let help = if let Some(right) = e["off"].as_str() {
        format!(
            "kscript.json says \"{right}\": false for \"{package}\", so it does not have that \
             right. Remove the line only if the package may have it."
        )
    } else if e["otherVersion"] == true {
        format!(
            "This {package} is not the version that the signed list of this KScript names. Run \
             kscript lib update {package}."
        )
    } else if words.is_empty() {
        // The function is one of the application, which a library calls.
        let own = match package {
            "kscript/job" => "run your jobs with kscript worker, which needs no worker(..) block",
            _ => "do this in your own code",
        };
        format!("No right in kscript.json lets {package} do this. Instead, {own}.")
    } else {
        format!(
            "{package} needs {}. To allow it, add {} to \"{package}\" in kscript.json, then run kscript lib get and kscript lock.",
            words.join(", "),
            add.trim_start_matches(", ")
        )
    };
    let mut e = e.clone();
    e["related"] = json!([{"file": e["file"], "start": e["start"], "end": e["end"]}]);
    e["file"] = json!(module.path.to_string_lossy());
    e["start"] = json!(start);
    e["end"] = json!(end);
    e["help"] = json!(help);
    Some(e)
}

/// The root manifest's HTTP policy as `key<TAB>value` lines. The manifest
/// check refuses tabs and line breaks inside a value.
#[cfg(feature = "host")]
pub(crate) fn policy_lines(root: &Module) -> std::result::Result<String, &'static str> {
    let policy = root.manifest.as_ref().map(|m| &m["httpPolicy"]);
    let mut lines = Vec::new();
    for header in site_headers(root) {
        lines.push(format!("headers\t{header}"));
    }
    for (key, values) in policy.and_then(Value::as_object).into_iter().flatten() {
        if site::owns(key) || key == "headers" || key.starts_with("headers.") {
            continue;
        }
        for value in values.as_array().into_iter().flatten() {
            let Some(value) = value.as_str() else {
                continue;
            };
            if key == "errorPage" {
                lines.push(format!("{key}\t{}", error_page(root.root(), value)?));
            } else {
                lines.push(format!("{key}\t{value}"));
            }
        }
    }
    Ok(lines.join("\n"))
}

/// The page of `errorPage` as one line, with `\x01` for each line feed. It is a
/// regular file below the project, and no part of its path is a link.
fn error_page(root: &Path, file: &str) -> std::result::Result<String, &'static str> {
    const MOST: u64 = 64 * 1024;
    let why = "http.errorPage names a UTF-8 file of up to 64KB inside the project, without links";
    let mut path = root.to_path_buf();
    let mut meta = None;
    for part in file.split('/') {
        path.push(part);
        meta = Some(regular(&path).map_err(|_| why)?);
    }
    if !meta.is_some_and(|m| m.is_file() && m.len() <= MOST) {
        return Err(why);
    }
    let page = std::fs::read_to_string(path).map_err(|_| why)?;
    Ok(page.replace(['\r', '\x01'], "").replace('\n', "\x01"))
}

/// The headers of every answer: those of the project, where the environment
/// that the program is compiled for does not give one of the same name.
#[cfg(feature = "host")]
fn site_headers(root: &Module) -> Vec<String> {
    let policy = root.manifest.as_ref().map(|m| &m["httpPolicy"]);
    let of = |key: &str| -> Vec<&str> {
        let lines = policy.and_then(|m| m[key].as_array());
        lines
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect()
    };
    let own = environment::current().map_or_else(Vec::new, |name| of(&format!("headers.{name}")));
    let name = |line: &str| {
        line.split(':')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    let kept = of("headers")
        .into_iter()
        .filter(|line| !own.iter().any(|other| name(other) == name(line)));
    kept.chain(own.iter().copied()).map(str::to_owned).collect()
}

/// What the policy that kscript.json gives every answer does to the live
/// components of this program, in the bits of `system::SCRIPT` and
/// `system::CONNECT`. A handler's own header is its own matter.
#[cfg(feature = "host")]
pub(crate) fn live_policy(modules: &[Module]) -> u8 {
    let lines = site_headers(&modules[0]);
    let mut values = lines.iter().filter_map(|line| line.split_once(": "));
    let found = values.find(|(name, _)| name.eq_ignore_ascii_case("content-security-policy"));
    // Only a live component brings a function of this name.
    let live = |s: &Stmt| matches!(&s.kind, S::Fn(f) if f.name.ends_with(".@keep"));
    match found {
        Some((_, policy)) if modules.iter().any(|m| m.stmts.iter().any(live)) => {
            http::blocks_live(policy)
        }
        _ => 0,
    }
}

/// The name of the folders that the system keeps for an application: that of
/// its project, or `kscript/FILE` for a script of its own. Empty when neither
/// tells it from another application.
#[cfg(feature = "host")]
pub(crate) fn app_name(root: &Module) -> String {
    let file = root.path.file_stem().and_then(|stem| stem.to_str());
    let file = file.filter(|stem| !matches!(*stem, "main" | "index"));
    let name = match (root.package(), file) {
        (Some(name), _) => name.to_owned(),
        (_, Some(file)) => format!("kscript/{file}"),
        _ => String::new(),
    };
    // A folder of this name has to work on every system.
    let fits = |part: &str| {
        let known = |c: char| c.is_ascii_alphanumeric() || "-_. ".contains(c);
        crate::system::plain(part) && !part.starts_with(['.', ' ']) && part.chars().all(known)
    };
    match name.split('/').all(fits) {
        true => name,
        false => String::new(),
    }
}

// 0.3.0-rc.10 has headers for every answer, other sites and body limits, and
// says what an answer got wrong with `hostTell`. 0.3.0-rc.11 does the same for
// fewer instructions, and passes its request to `hostPeer`. 0.3.0-rc.13 is that
// one and 0.3.0-rc.12 below, which knows none of these keys, in one.
// 0.3.0-rc.14 is 0.3.0-rc.13 with the site of a request, as 0.3.0-rc.8 has it.
// 0.3.0-rc.15 tags an answer that a browser may keep, reads `Expect` and has
// cookies for one visit of the browser. 0.3.0-rc.16 adds the path of a cookie
// and `SameSite=None`.
#[cfg(feature = "host")]
const HTTP_ADAPTERS: [&str; 8] = [
    "13bf3946f5eb7d5ad86dc3e5c0f9b504a9eeab34b1b77f366d9c1a9b5bfe1eee",
    "525f0f4f1e7266052a1aeab3869501419b55fd3810a49e4b8a9a17a8feef99b8",
    "0b3bab2f7083a35352c605c46a51eb90305135f6b61e5d7c3731474608311978",
    "0af0613f68c24d35e7ea93788f07c392bab9c94faea705b458f533f3a6fa5c89",
    "2f86a4e2ed5f098e3a3f8908307867cfe15707dbf06b3902a93d9bb166f0ea96",
    "c6a4b7df7f883f55c256762766751c9ecd37e89c9571b85b8ce6ddda58b92f6a",
    // 0.3.0-rc.17: the own 500 page, `assetUrl` and `servePage`.
    "1515dccb288502c9fce460adc749b4a359bc4ba9bb24f12050c3f60a03ca5af4",
    // 0.3.0-rc.18: the browser holds the sign-in cookie under `http.sessionCookie`.
    "4bccaf658f47f76d7b91e048c0232626c0e61b135445ff15f2207eeec5319546",
];

/// The adapters that tell the program which site a request came to:
/// 0.3.0-rc.8, 0.3.0-rc.14 and later.
#[cfg(feature = "host")]
const SITE_ADAPTERS: [&str; 6] = [
    "703c20e6b20c3cb52efdbeea360ad4cb36cfb5f1fdaeb90f00c013dd79ef19e3",
    HTTP_ADAPTERS[3],
    HTTP_ADAPTERS[4],
    HTTP_ADAPTERS[5],
    HTTP_ADAPTERS[6],
    HTTP_ADAPTERS[7],
];

// Only a reviewed adapter is known to apply the policy of an application.
// Another one could ignore it and send Lax cookies, so it is refused.
#[cfg(feature = "host")]
fn session_policy(modules: &[Module]) -> Result<()> {
    let policy = modules[0].manifest.as_ref().map(|m| &m["httpPolicy"]);
    let declared = |key: &str| policy.is_some_and(|p| p.get(key).is_some());
    let across = ["corsOrigins", "headers", "bodyLimit", "uploadLimit"];
    let own = policy.and_then(Value::as_object);
    let own = own.is_some_and(|p| p.keys().any(|key| key.starts_with("headers.")));
    let newest = across
        .into_iter()
        .find(|key| declared(key) || own && *key == "headers");
    let ignored = |known: fn(&Module) -> bool| {
        modules.iter().any(|module| {
            let manifest = module.manifest.as_ref();
            manifest.is_some_and(|m| m["name"] == "kscript/http") && !known(module)
        })
    };
    let newer =
        |module: &Module| module.host_adapter() && HTTP_ADAPTERS.contains(&module.source.digest());
    if let Some(key) = newest.filter(|_| ignored(newer)) {
        return Err(error(
            "KS_MANIFEST",
            &format!("http.{key} needs kscript/http 0.3.0-rc.10 or later"),
        ));
    }
    let limits = |module: &Module| {
        module.host_adapter() && HTTP_ADAPTERS[4..].contains(&module.source.digest())
    };
    if declared("formLimit") && ignored(limits) {
        return Err(error(
            "KS_MANIFEST",
            "http.formLimit needs kscript/http 0.3.0-rc.15 or later",
        ));
    }
    if declared("sessionSameSite") && ignored(Module::host_adapter) {
        return Err(error(
            "KS_MANIFEST",
            "http.sessionSameSite needs a reviewed kscript/http",
        ));
    }
    // Another adapter would keep the usual name, beside libraries that do not.
    let named = |module: &Module| {
        module.host_adapter() && HTTP_ADAPTERS[7..].contains(&module.source.digest())
    };
    if declared("sessionCookie") && ignored(named) {
        return Err(error(
            "KS_MANIFEST",
            "http.sessionCookie needs kscript/http 0.3.0-rc.18 or later",
        ));
    }
    // Only these adapters keep cookies to the address of the site.
    let keys = policy.and_then(Value::as_object);
    let sited = keys.is_some_and(|p| p.keys().any(|key| site::owns(key)));
    let told = |module: &Module| {
        module.host_adapter() && SITE_ADAPTERS.contains(&digest(&module.source).as_str())
    };
    if sited && ignored(told) {
        return Err(error(
            "KS_MANIFEST",
            "http.origin needs kscript/http 0.3.0-rc.14 or later",
        ));
    }
    Ok(())
}

/// Up to 32 bucket names, or origins written whole, as `http://search:7700`.
/// No wildcard, path or credentials.
fn plain_http(listed: &Value) -> bool {
    let name = |text: &str| {
        !text.is_empty()
            && text.len() <= 32
            && text
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
    };
    let origin = |text: &str| {
        text.strip_prefix("http://").is_some_and(|authority| {
            !authority.is_empty()
                && authority.len() <= 255
                && authority
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
        })
    };
    listed.as_array().is_some_and(|all| {
        all.len() <= 32
            && all
                .iter()
                .all(|one| one.as_str().is_some_and(|text| name(text) || origin(text)))
    })
}

/// A package, the digest of its entry file, and its other files with theirs.
#[cfg(feature = "host")]
type Adapter = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

// Authority belongs to the compiler. Installing a new catalogue cannot
// whitelist an altered host adapter, even if it reuses a package name.
// The files of an adapter are reviewed together, since a declaration can
// change validation just as an implementation can.
#[cfg(feature = "host")]
#[rustfmt::skip]
const REVIEWED: [Adapter; 37] = [
    ("kscript/http", "7466ddc79a76831433660b58df0bc5bd6712b7b98f5b53f03dcfd7b3957fe505", &[
        ("status.kscript", "bbb7c91035bce9f97499f597d43d7f065f2e081ff375121b80e80bdf2112aa50"),
        ("types.kscript", "adad1408254bd6bd9f74cfdb959345c57a262e72c9502fe8845bb8527e9f246d"),
    ]),
    // 0.3.0-rc.5 sends and takes files.
    ("kscript/http", "3d6f9b0745858dc1fc5db2984d1f8018e985724d905ef0568e07e1e54a7efc5d", &[
        ("status.kscript", "bbb7c91035bce9f97499f597d43d7f065f2e081ff375121b80e80bdf2112aa50"),
        ("types.kscript", "bfc54f9f5c317794e0efaf346bc85d363edf0e7e1e8d0ab94099e606ff1d2ef7"),
    ]),
    // 0.3.0-rc.6 answers with any status from 400.
    ("kscript/http", "546b629209e851e3e58df87509c838232d7c2c82ebd1379a1a204db56102b936", &[
        ("status.kscript", "bbb7c91035bce9f97499f597d43d7f065f2e081ff375121b80e80bdf2112aa50"),
        ("types.kscript", "bfc54f9f5c317794e0efaf346bc85d363edf0e7e1e8d0ab94099e606ff1d2ef7"),
    ]),
    ("kscript/http", HTTP_ADAPTERS[0], &[
        ("status.kscript", "09e4717632283a2e2f97f2fbc7f0084c3bdb376261d394c4592e02844121a837"),
        ("types.kscript", "2ce598d22a617d3a41592e5ff47e94583409807e112b1454a044ab2bb21d7b1b"),
    ]),
    ("kscript/http", HTTP_ADAPTERS[1], &[
        ("status.kscript", "09e4717632283a2e2f97f2fbc7f0084c3bdb376261d394c4592e02844121a837"),
        ("types.kscript", "2ce598d22a617d3a41592e5ff47e94583409807e112b1454a044ab2bb21d7b1b"),
    ]),
    ("kscript/http", HTTP_ADAPTERS[2], &[
        ("status.kscript", "09e4717632283a2e2f97f2fbc7f0084c3bdb376261d394c4592e02844121a837"),
        ("types.kscript", "2ce598d22a617d3a41592e5ff47e94583409807e112b1454a044ab2bb21d7b1b"),
    ]),
    // 0.3.0-rc.12 sends the page and the client of live components, and no other script.
    ("kscript/http", "f8fd2824dd6a2a7845e58818281151739a7732718273e8ac7d449b76ed1ca9af", &[
        ("status.kscript", "bbb7c91035bce9f97499f597d43d7f065f2e081ff375121b80e80bdf2112aa50"),
        ("types.kscript", "bfc54f9f5c317794e0efaf346bc85d363edf0e7e1e8d0ab94099e606ff1d2ef7"),
    ]),
    // 0.3.0-rc.8 has `site`, and cookies that work on http://localhost.
    ("kscript/http", SITE_ADAPTERS[0], &[
        ("status.kscript", "bbb7c91035bce9f97499f597d43d7f065f2e081ff375121b80e80bdf2112aa50"),
        ("types.kscript", "2bc71b60013edd41ec67704f43ef14c907261b018d23ea674cf4ef85e62ebf4b"),
    ]),
    // 0.3.0-rc.14 joins 0.3.0-rc.8 and 0.3.0-rc.13.
    ("kscript/http", HTTP_ADAPTERS[3], &[
        ("status.kscript", "09e4717632283a2e2f97f2fbc7f0084c3bdb376261d394c4592e02844121a837"),
        ("types.kscript", "2bab27276311c39863de24ccef568a9c55a00fc93b4cf535b11d14fa478793b9"),
    ]),
    ("kscript/http", HTTP_ADAPTERS[4], &[
        ("status.kscript", "09e4717632283a2e2f97f2fbc7f0084c3bdb376261d394c4592e02844121a837"),
        ("types.kscript", "50182843736acba2125d88f3a693c647e1e4f09f161e1cc0bf885cbf1955c068"),
    ]),
    ("kscript/http", HTTP_ADAPTERS[5], &[
        ("status.kscript", "09e4717632283a2e2f97f2fbc7f0084c3bdb376261d394c4592e02844121a837"),
        ("types.kscript", "f1e9454ae77995cb0b83141c6bad4a7722c62a4c85a602d6a3adb490b0c4bb10"),
    ]),
    ("kscript/http", HTTP_ADAPTERS[6], &[
        ("status.kscript", "09e4717632283a2e2f97f2fbc7f0084c3bdb376261d394c4592e02844121a837"),
        ("types.kscript", "f1e9454ae77995cb0b83141c6bad4a7722c62a4c85a602d6a3adb490b0c4bb10"),
    ]),
    ("kscript/http", HTTP_ADAPTERS[7], &[
        ("status.kscript", "09e4717632283a2e2f97f2fbc7f0084c3bdb376261d394c4592e02844121a837"),
        ("types.kscript", "f1e9454ae77995cb0b83141c6bad4a7722c62a4c85a602d6a3adb490b0c4bb10"),
    ]),
    ("kscript/service", "5ba1af08e1a66169a7018b85107eb9378baa0c70b73c87b8b699eb402ac54f6e", &[
        ("types.kscript", "c0878b349a0c4025197a0a1344dcdb78ae8fd9d3053328c7890d96190ad6024c"),
    ]),
    // 0.1.0-rc.4 carries bytes.
    ("kscript/service", "4847959d7c2752f93ec971aafc26fc0a554fb06b32814bba4e91aef2b344f9b7", &[
        ("types.kscript", "a7588c26065cf1a83ad2bab20408b451d6ae960804a0d3949238c0b044d93c2c"),
    ]),
    // 0.1.0-rc.5 adds `inRequest`.
    ("kscript/service", "1de79e5f26580eeccf6f5a41f23d59c0cd02a45968f4f466d33648bb3651f7e0", &[
        ("types.kscript", "a7588c26065cf1a83ad2bab20408b451d6ae960804a0d3949238c0b044d93c2c"),
    ]),
    // orimovo.co.uk is built with 0.1.1. Catalogue 542.1 has 0.2.0.
    ("kscript/io", "dcc7f7df6518a2bb2eb853d1b62ca09441eeabf8c9c9324f03818c07dfa153a7", &[]),
    ("kscript/io", "94076a7220ef74fc26a48cb7adf5c86eb7f3e37269102b09de94e656331d157a", &[]),
    // 0.3.0 reads and writes bytes.
    ("kscript/io", "24296f8b7e39a85e4f5558ad08f97c13f1d3955997551afcaa8aa3798bf43cba", &[]),
    // 0.4.0 reads the lines of a file in parts.
    ("kscript/io", "362b510477b2aac8af86d6901f950da7160c54477b5539fddccaf8a214c61506", &[]),
    // 0.5.0 has the folders of the application.
    ("kscript/io", "feddeff64e79d04d78991f43e1fb2823c6ed84223446f2a6eaaf8e15a7e868e4", &[]),
    // 0.5.3 tells when a file was made.
    ("kscript/io", "186c764d47fa27440a3bfa4c7ed6604cc650e8f888dc6326ed2a926a6e47e8d8", &[]),
    // 0.5.6 names each old log after the newest one.
    ("kscript/io", "404fd818bc1a2ebc11bd02212bf6bda5deaff655a6ac1548472d42f506129573", &[]),
    // 0.5.7 reads the lines of a file as a list, and says whether a name is a file or a folder.
    ("kscript/io", "24d1513aa21bd8cea58bf18fbc7fd5674c78d5135e688bcba499abf78f81f448", &[]),
    // 0.1.0-rc.1 has no host operation, so it needs no review.
    ("kscript/terminal", "09f40e10a387d7dd463f01cb376605c37e03087900b8c36ce104eded51baf8dd", &[]),
    // 0.1.0-rc.3 asks for a type of the script's own.
    ("kscript/terminal", "50f7932911310778dc93c8defff49f3822a41f1517ac6efea3f8eda0ee0843ee", &[]),
    // 0.1.0-rc.6 draws a progress bar.
    ("kscript/terminal", "214f1a939f03bcd71d95a778565acd947d859dc40135454f26c55b11483eecbb", &[]),
    // 0.1.0-rc.7 waits for a key.
    ("kscript/terminal", "a4c7eb419137f5bec977423d5145fa02dbdb2f8d88dc3432b11d6d3480a66758", &[]),
    // 0.1.0-rc.8 clears a terminal and gives a piped progress bar one line.
    ("kscript/terminal", "ad757e5e36fa089bb802f47fe1920cd51058c435f9ae8e85e078c2cb7fc68355", &[]),
    ("kscript/settings", "7f29634129d5e2abe2e5de7cad678dc7b3d1f8d5150f5b976a2b382bdaa1cde9", &[]),
    ("kscript/net", "0432916e55530f2d2fcbc4442c4181127078f38b9290ee9f2e4805757afed7af", &[]),
    ("kscript/redis", "e2e5e7ed7ba490f4d2b95e693228fdc33195f29ef5ee02f02c44c0194eb83a60", &[]),
    ("kscript/socket", "26786860ef6b66c6463d46deebadad5a978ed8c378c073e71bf926ecfe5001ca", &[]),
    // 0.1.0-rc.4 gives a reason with a close.
    ("kscript/socket", "a6e1f1b99a34010cb3349b47edcf5cc0efb7573987b4351ea1212e19b8588f37", &[]),
    ("kscript/process", "df80f6b458eb16cee1dae7370df23c15d037e4f7cd8f0c07aca186e754028f66", &[]),
    // 0.2.0 names the program and says how it runs.
    ("kscript/process", "952f05875ed3e0da3cd54ee7649c388dd0d06f2ab43ec4e1d1887368a6d4935e", &[]),
    // 0.3.0 starts a program beside the script.
    ("kscript/process", "af738092f36f616d29c014de7e5047d3232275849e55aeb07fd1406e47ce387c", &[]),
];

/// Whether this is a reviewed adapter. `parts` holds the digest of each file
/// beside the entry file.
#[cfg(feature = "host")]
pub(crate) fn reviewed(name: &str, source: &Source, parts: Option<&Value>) -> bool {
    entries(name, parts).any(|entry| source.digest() == entry)
}

/// The digests of the entry files that make a package with these other files
/// a reviewed adapter.
#[cfg(feature = "host")]
fn entries(name: &str, parts: Option<&Value>) -> impl Iterator<Item = &'static str> {
    let rows = REVIEWED.iter();
    let rows = rows.filter(move |(package, _, files)| *package == name && same_files(files, parts));
    rows.map(|(_, entry, _)| *entry)
}

/// Exactly these files with these digests, and no `parts` at all without one.
#[cfg(feature = "host")]
fn same_files(files: &[(&str, &str)], parts: Option<&Value>) -> bool {
    let Some(parts) = parts else {
        return files.is_empty();
    };
    !files.is_empty()
        && parts.as_object().is_some_and(|o| o.len() == files.len())
        && files.iter().all(|(file, digest)| parts[*file] == *digest)
}

#[cfg(all(test, feature = "host"))]
#[test]
fn an_altered_service_adapter_is_not_reviewed() {
    // The pinned types do not carry trust to other code that reads or calls.
    let types = json!({
        "types.kscript": "c0878b349a0c4025197a0a1344dcdb78ae8fd9d3053328c7890d96190ad6024c"
    });
    for source in [
        "export fn read(fields: list<string>): Reply => hostServiceRead(fields)\n",
        "export fn read(fields: list<string>): Reply => hostService(fields)\n",
    ] {
        assert!(!reviewed("kscript/service", &source.into(), Some(&types)));
        assert!(!reviewed("kscript/service", &source.into(), None));
    }
}

#[cfg(all(test, feature = "host"))]
#[test]
fn an_altered_redis_adapter_is_not_reviewed() {
    for source in [
        "",
        "export fn get(key: string): string => hostRedisRead([\"GET\", key])\n",
        "export fn get(key: string): string => hostExchange(key, \"\")\n",
    ] {
        assert!(!reviewed("kscript/redis", &source.into(), None));
    }
}

#[cfg(all(test, feature = "host"))]
#[test]
fn an_altered_socket_adapter_is_not_reviewed() {
    // Only the reviewed bytes may call the socket host operation.
    assert!(!reviewed(
        "kscript/socket",
        &"export fn x() => 1".into(),
        None
    ));
    assert!(!reviewed("acme/socket", &"".into(), None));
}

#[cfg(all(test, feature = "host"))]
#[test]
fn an_adapter_passes_only_with_exactly_the_files_of_its_row() {
    for (package, entry, files) in REVIEWED {
        let found = |name: &str, parts: Option<&Value>| entries(name, parts).any(|e| e == entry);
        let refused = |parts: &Value| assert!(!found(package, Some(parts)), "{package} {parts}");
        let mut whole = json!({});
        for (file, digest) in files {
            whole[*file] = json!(digest);
        }
        let own = (!files.is_empty()).then_some(&whole);
        assert!(found(package, own), "{package}");
        assert!(!found("acme/http", own), "{package}");
        // A changed, missing or further file, each beside the others unchanged.
        for (file, _) in files {
            let mut parts = whole.clone();
            parts[*file] = json!("0".repeat(64));
            refused(&parts);
            parts.as_object_mut().unwrap().remove(*file);
            refused(&parts);
            assert!(!found(package, None), "{package}");
        }
        let mut more = whole.clone();
        more["more.kscript"] = json!("0".repeat(64));
        refused(&more);
        if files.is_empty() {
            refused(&whole);
        }
    }
}

type Result<T> = std::result::Result<T, Value>;
pub(crate) const MANIFEST: &str = "kscript.json";
const TOOL_VERSION: &str = "0.1.0";
const LSP: &str = "kscript/lsp";
/// The releases of the language server library that this compiler works with,
/// the oldest first. A catalogue holds one of them.
const LSP_VERSIONS: [&str; 2] = ["0.3.2", "0.3.3"];
#[path = "inventory.rs"]
mod inventory;
pub use inventory::lib_list;
const MCP: &str = "kscript/mcp";
const FMT: &str = "kscript/fmt";
#[cfg(feature = "ide")]
#[path = "commands.rs"]
pub(crate) mod commands;

const SELECTION: &str = "kscript.libs.lock";
const DEV_LABELS: [&str; 2] = ["dev", "local"];
const FMT_LABELS: [&str; 2] = ["dev", "ci"];
pub(crate) const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// No path resolution, file reads, implicit imports or ambient project.
#[cfg(any(feature = "host", feature = "mcp", feature = "lsp"))]
pub(crate) fn memory(source: &str) -> Result<Module> {
    memory_source(source, false)
}

pub(crate) fn memory_source(source: &str, test: bool) -> Result<Module> {
    if source.len() as u64 > MAX_BYTES {
        return Err(error("KS_MODULE_LIMIT", text!("Module exceeds size limit")));
    }
    let stmts = syntax::parse_source(source, test)?;
    if let Some(stmt) = stmts
        .iter()
        .find(|s| matches!(s.kind, S::Import { .. } | S::Reexport { .. }))
    {
        return Err(syntax::diagnostic_at(
            "KS_IMPORT",
            text!("Imports are disabled for isolated sources"),
            stmt.start,
            stmt.end,
        ));
    }
    let path = if test {
        "<buffer>.test.kscript"
    } else {
        "<embedded>"
    };
    Ok(isolated(path.into(), source, stmts))
}

/// A module that no project holds.
fn isolated(path: PathBuf, source: &str, stmts: Vec<Stmt>) -> Module {
    Module {
        path,
        #[cfg(feature = "lsp")]
        parts: Vec::new(),
        #[cfg(feature = "lsp")]
        listed: Vec::new(),
        part_starts: Vec::new(),
        manifest: None,
        project: Rc::default(),
        local: true,
        package: false,
        builds_sql: false,
        #[cfg(feature = "lsp")]
        pinned: false,
        dev: false,
        #[cfg(feature = "host")]
        service_access: false,
        #[cfg(feature = "host")]
        listen_access: false,
        #[cfg(feature = "host")]
        write_access: false,
        #[cfg(feature = "host")]
        edit_access: false,
        #[cfg(feature = "host")]
        handlers: false,
        #[cfg(feature = "host")]
        chosen: false,
        #[cfg(feature = "host")]
        grants: Grants::default(),
        source: source.into(),
        imports: BTreeMap::new(),
        named: BTreeMap::new(),
        members: vec![],
        #[cfg(feature = "host")]
        brought: vec![],
        stmts,
    }
}
// The first statement of a contract file that is not a declaration. The
// constructor a record generates is one: it returns its parameters, whose
// defaults are literals, so it runs nothing.
pub(crate) fn code_in(declarations: &[Stmt]) -> Option<&Stmt> {
    use syntax::E;
    declarations.iter().find(|stmt| match &stmt.kind {
        S::Type(_) | S::Constant { .. } | S::AddOn(_) => false,
        S::Fn(f) => !(declarations
            .iter()
            .any(|d| matches!(&d.kind, S::Type(t) if t.name == f.name))
            && f.params.iter().all(|p| {
                p.default.as_ref().is_none_or(|d| {
                    match &d.kind {
                        E::Null | E::Bool(_) | E::Int(_) | E::Float(_) | E::Str(_) => true,
                        E::List(items) => items.is_empty(),
                        E::Map(items, _) => items.is_empty(),
                        _ => false,
                    }
                })
            })
            && matches!(f.body.as_slice(), [Stmt { kind: S::Return(Some(syntax::Expr { kind: E::Map(items, _), .. })), .. }]
                if items.iter().all(|(_, v)| matches!(v.kind, E::Name(_) | E::Str(_))))),
        _ => true,
    })
}
#[cfg(any(feature = "mcp", feature = "lsp"))]
pub(crate) fn embedded(source: &str) -> Result<Module> {
    let module = memory(source)?;
    if module.stmts.iter().any(|s| {
        !matches!(
            s.kind,
            S::Fn(_) | S::Type(_) | S::AddOn(_) | S::Constant { .. }
        ) && !matches!(&s.kind, S::Bind { mode, .. } if mode == "const")
    }) {
        return Err(error(
            "KS_MODULE_BODY",
            "Expected a function, type or exported constant",
        ));
    }
    Ok(module)
}

use crate::diagnostic as error;

/// Build a package graph from installed catalogue text, without a project,
/// file paths or grants. Imports resolve only to declared `kscript/*`
/// dependencies. `analysis` delegates the reviewed adapters' service and
/// listen interfaces so their callers compile for inspection. Never run an
/// analysis program.
#[cfg(feature = "docs")]
pub(crate) fn catalogue_graph(
    catalogue: &crate::catalogue::Catalogue,
    name: &str,
    analysis: bool,
) -> Result<Vec<Module>> {
    let mut modules = Vec::new();
    let mut seen = BTreeMap::new();
    // Host primitives never compile in a root module, so an analysis graph
    // places the library at index 1 beneath an empty importer.
    // The importer is a test: some libraries are only for tests.
    if analysis {
        let mut root = memory_source("", true)?;
        root.imports.insert("library".into(), 1);
        modules.push(root);
    }
    catalogue_visit(catalogue, name, analysis, 0, &mut modules, &mut seen)?;
    link_factories(&mut modules)?;
    Ok(modules)
}

/// The installed catalogue as the source of a bundle's members.
#[cfg(feature = "docs")]
struct Shelf<'a> {
    catalogue: &'a crate::catalogue::Catalogue,
    analysis: bool,
    modules: &'a mut Vec<Module>,
    seen: &'a mut BTreeMap<String, Option<usize>>,
}

#[cfg(feature = "docs")]
impl Loader for Shelf<'_> {
    fn modules(&mut self) -> &mut Vec<Module> {
        self.modules
    }
    fn member(&mut self, owner: usize, name: &str, depth: usize) -> Result<usize> {
        let member = self.modules[owner].member(name);
        let id = member.map(|m| m.id.clone()).unwrap_or_default();
        catalogue_visit(
            self.catalogue,
            &id,
            self.analysis,
            depth,
            self.modules,
            self.seen,
        )
    }
}

#[cfg(feature = "docs")]
fn catalogue_visit(
    catalogue: &crate::catalogue::Catalogue,
    name: &str,
    analysis: bool,
    depth: usize,
    modules: &mut Vec<Module>,
    seen: &mut BTreeMap<String, Option<usize>>,
) -> Result<usize> {
    if let Some(id) = seen.get(name) {
        return id.ok_or_else(|| error("KS_IMPORT_CYCLE", text!("Cyclic module import")));
    }
    if depth > 32 || modules.len() >= 256 {
        return Err(error(
            "KS_MODULE_LIMIT",
            text!("Too many modules or imports too deeply nested"),
        ));
    }
    let (raw, source) = catalogue.package(name)?;
    let mut manifest: Value = serde_json::from_str(raw).map_err(|_| manifest_error())?;
    let folder = format!("kscript-{}", &name["kscript/".len()..]);
    let path = PathBuf::from(format!("{folder}/src/index.kscript"));
    let mut stmts = syntax::parse_source(source, false).map_err(|e| at(e, &path, None))?;
    let mut part_starts = Vec::new();
    let mut contracts = Vec::new();
    let names = part_names(&manifest)?
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if !names.is_empty() {
        let mut hashes = BTreeMap::new();
        for part in names {
            let file = PathBuf::from(format!("{folder}/{part}"));
            let text = catalogue.file(&format!("{folder}/{part}"))?;
            let declarations = syntax::parse_source(text, false).map_err(|e| at(e, &file, None))?;
            if let Some(stmt) = code_in(&declarations) {
                return Err(at(
                    error(
                        "KS_MODULE_BODY",
                        text!(
                            "Contract files may only declare types, interfaces, enums and constants"
                        ),
                    ),
                    &file,
                    Some(stmt),
                ));
            }
            hashes.insert(part["src/".len()..].to_owned(), digest(text));
            part_starts.push((stmts.len(), file.clone()));
            contracts.push((file, text.to_owned()));
            stmts.extend(declarations);
        }
        manifest["parts"] = json!(hashes);
    }
    let dependencies = manifest["dependencies"]
        .as_object()
        .map(|o| distinct(o.keys().cloned()))
        .unwrap_or_default();
    let shared = |id: &str| dependencies.contains(id);
    let entry = part_starts.first().map_or(stmts.len(), |p| p.0);
    let members = members::offered(true, shared, &path, source, &stmts, entry)?;
    let id = modules.len();
    seen.insert(name.to_owned(), None);
    modules.push(Module {
        path: path.clone(),
        #[cfg(feature = "lsp")]
        parts: contracts.clone(),
        manifest: Some(Rc::new(manifest)),
        project: Rc::default(),
        local: false,
        package: true,
        // It came from the catalogue.
        builds_sql: true,
        #[cfg(feature = "lsp")]
        pinned: false,
        dev: false,
        source: source.into(),
        imports: BTreeMap::new(),
        named: BTreeMap::new(),
        members,
        #[cfg(feature = "host")]
        brought: vec![],
        listed: Vec::new(),
        stmts: Vec::new(),
        part_starts,
        #[cfg(feature = "host")]
        service_access: analysis,
        #[cfg(feature = "host")]
        listen_access: analysis,
        #[cfg(feature = "host")]
        write_access: analysis,
        #[cfg(feature = "host")]
        edit_access: analysis,
        #[cfg(feature = "host")]
        handlers: analysis,
        #[cfg(feature = "host")]
        chosen: true,
        #[cfg(feature = "host")]
        grants: Grants::default(),
    });
    let mut imports = BTreeMap::new();
    for stmt in &stmts {
        if let S::Import {
            path: spec, alias, ..
        } = &stmt.kind
        {
            let here = |e| at(e, &path, Some(stmt));
            if imports.contains_key(alias) {
                return Err(here(error(
                    "KS_DUPLICATE_IMPORT",
                    text!("Repeated import or module alias"),
                )));
            }
            if !dependencies.contains(spec) {
                return Err(here(error(
                    "KS_IMPORT",
                    "Catalogue packages import only declared catalogue dependencies",
                )));
            }
            let target = catalogue_visit(catalogue, spec, analysis, depth + 1, modules, seen)?;
            imports.insert(alias.clone(), target);
        }
    }
    let mut shelf = Shelf {
        catalogue,
        analysis,
        modules,
        seen,
    };
    shelf.members(id, &path, &mut stmts, &mut imports, &contracts, depth)?;
    modules[id].imports = imports;
    modules[id].stmts = stmts;
    seen.insert(name.to_owned(), Some(id));
    Ok(id)
}

fn at(diagnostic: Value, path: &Path, stmt: Option<&Stmt>) -> Value {
    at_span(diagnostic, path, stmt.map(|s| (s.start, s.end)))
}

fn at_span(mut diagnostic: Value, path: &Path, span: Option<(usize, usize)>) -> Value {
    if diagnostic.get("file").is_none() {
        diagnostic["file"] = json!(path.to_string_lossy());
        if let Some((start, end)) = span {
            diagnostic["start"] = json!(start);
            diagnostic["end"] = json!(end);
        }
    }
    diagnostic
}

/// `at_span` of an import, once for every way that it can fail.
#[inline(never)]
#[cold]
fn at_import(diagnostic: Value, path: &Path, written: (usize, usize)) -> Value {
    at_span(diagnostic, path, Some(written))
}

/// A cycle is reported in the file that closes it. Its importer adds where it
/// imports that file.
#[cold]
#[inline(never)]
fn cycle(mut diagnostic: Value, importer: &Path, line: usize) -> Value {
    // Of that message alone, and once: what is added ends the match.
    if diagnostic["message"] == "Cyclic module import"
        && diagnostic["file"] != importer.to_string_lossy().as_ref()
    {
        let file = importer.file_name().unwrap_or_default().to_string_lossy();
        let text = [
            "Cyclic module import: ",
            &file,
            " imports this file at line ",
            &line.to_string(),
        ];
        diagnostic["message"] = json!(text.concat());
    }
    diagnostic
}

/// Only test modules may import test modules.
fn test_only(from: &Path, to: &Path) -> Result<()> {
    if !is_test_source(from)
        && (test_spelling(to) || to.canonicalize().is_ok_and(|p| test_spelling(&p)))
    {
        return Err(error(
            "KS_TEST_ONLY",
            text!("Only .test.kscript files can import test modules"),
        ));
    }
    Ok(())
}

/// One copy of the sort for every list of JSON values.
#[inline(never)]
pub(crate) fn sort_values(
    items: &mut [Value],
    compare: &mut dyn FnMut(&Value, &Value) -> std::cmp::Ordering,
) {
    crate::maps::arrange(items, compare);
}

fn denied() -> Value {
    error(
        "KS_IMPORT_PATH",
        "Expected a local path inside the package without links",
    )
}

pub(crate) fn regular(path: &Path) -> Result<fs::Metadata> {
    let meta = path.symlink_metadata().map_err(|_| denied())?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(denied());
        }
    }
    if meta.is_symlink() || !(meta.is_dir() || meta.is_file()) {
        return Err(denied());
    }
    Ok(meta)
}

pub(crate) fn has_manifest(dir: &Path) -> Result<bool> {
    match dir.join(MANIFEST).symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(_) => Err(denied()),
    }
}

fn read(path: &Path, budget: &mut u64) -> Result<String> {
    let meta = regular(path)?;
    if !meta.is_file() {
        return Err(denied());
    }
    let limit = || error("KS_MODULE_LIMIT", text!("Module graph exceeds size limit"));
    if meta.len() > *budget {
        return Err(limit());
    }
    let mut text = String::new();
    fs::File::open(path)
        .and_then(|f| f.take(*budget + 1).read_to_string(&mut text))
        .map_err(|_| error("KS_INPUT", text!("Cannot read UTF-8 source")))?;
    *budget = budget.checked_sub(text.len() as u64).ok_or_else(limit)?;
    Ok(match path.ends_with(MANIFEST) {
        true => crate::jsonc::plain(text),
        false => text,
    })
}

/// Refuses to write over a kscript.json that holds comments, which a new text
/// would not have.
pub(crate) fn keeps_comments(path: &Path) -> Result<()> {
    let lost = path.ends_with(MANIFEST)
        && fs::read_to_string(path).is_ok_and(|text| crate::jsonc::commented(&text));
    match lost {
        true => Err(error(
            "KS_MANIFEST",
            text!(
                "This would drop the comments or last commas of kscript.json. Edit the file by hand"
            ),
        )),
        false => Ok(()),
    }
}

// Manifest paths always descend. A source can also use ../ up to its
// own package root. Reject Windows drive prefixes and alternate streams
// on every host so an accepted import stays portable.
pub(crate) fn local_path(path: &str) -> bool {
    path.len() <= 1024
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !part.contains([':', '\\'])
                && !part.chars().any(char::is_control)
        })
}

fn resolve_path(owner: &Package, mut dir: &Path, mut spec: &str, package: bool) -> Result<PathBuf> {
    if !package {
        while let Some(rest) = spec.strip_prefix("../") {
            if dir == owner.root {
                return Err(denied());
            }
            dir = dir.parent().ok_or_else(denied)?;
            spec = rest;
        }
    }
    let spec = spec.strip_prefix("./").unwrap_or(spec);
    if !local_path(spec) || (!package && !spec.ends_with(".kscript")) {
        return Err(denied());
    }
    let mut path = dir.to_owned();
    let mut parts = spec.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        if (!package || parts.peek().is_some()) && owner.dependency_roots.contains(&path) {
            return Err(denied());
        }
        if parts.peek().is_some() {
            if !regular(&path)?.is_dir() || has_manifest(&path)? {
                return Err(denied());
            }
        } else if package && !regular(&path)?.is_dir() {
            return Err(denied());
        }
    }
    Ok(path)
}

struct Package {
    manifest: Option<Rc<Value>>,
    name: Option<String>,
    root: PathBuf,
    entry: PathBuf,
    main: Option<String>,
    dependencies: BTreeMap<String, Dependency>,
    dependency_roots: BTreeSet<PathBuf>,
    parts: Vec<PathBuf>,
    has_commands: bool,
    // F23: `paths` names a folder for each folder a library declares.
    paths: BTreeMap<String, String>,
    // F23: the folders a library asks the application to load.
    folders: Vec<String>,
    /// Its files are held in memory, and its paths are not looked up.
    held: bool,
}

type Labels = BTreeSet<String>;

/// Refuses every line without `path` at once, so that one try names them all.
#[cfg(not(any(feature = "host", feature = "lsp")))]
fn no_line_without_path(manifest: &serde_json::Map<String, Value>) -> Result<()> {
    let lines = ["dependencies", "devDependencies"].into_iter();
    let lines = lines.filter_map(|field| manifest.get(field)?.as_object());
    let without = lines.flatten().filter(|(_, line)| {
        let pin = line.get("pin");
        pin.is_some_and(|pin| pin.get("digest").is_some())
    });
    let mut all: Vec<&str> = without.map(|(id, _)| id.as_str()).collect();
    all.sort_unstable();
    all.dedup();
    if all.is_empty() {
        return Ok(());
    }
    // Only a name of the usual form is shown. Any other is counted.
    let named: Vec<&str> = (all.iter().copied())
        .filter(|id| id.len() <= 256 && identity(id))
        .collect();
    let mut shown = named.join(", ");
    let others = all.len() - named.len();
    if others > 0 {
        let and = if shown.is_empty() { "" } else { " and " };
        shown = format!("{shown}{and}{others} with a malformed name");
    }
    let mut e = error(
        "KS_MANIFEST",
        &format!("This command takes no library without a path: {shown}"),
    );
    if let Some(first) = named.first() {
        e["package"] = json!(first);
    }
    e["packages"] = json!(named);
    // With a reason it is not explained again as a wrong value.
    e["reason"] = json!("noPublisher");
    e["help"] = json!(
        "Run a program made with kscript build, or run kscript lib vendor in the project with the developer CLI"
    );
    Err(e)
}

struct Dependency {
    tool_version: Option<String>,
    service: bool,
    listen: bool,
    write: bool,
    edit: bool,
    handlers: bool,
    /// The rights that the line says `false` to, so that the signed list of the
    /// first-party libraries does not give them.
    #[cfg(feature = "host")]
    refused: Vec<&'static str>,
    databases: Vec<String>,
    #[cfg(feature = "host")]
    grants: Grants,
    // Only source libraries have a local path. Tools never enter a source graph.
    path: Option<String>,
    labels: Labels,
    pin: Option<Value>,
    // The line of a package from GitHub: see `publisher`.
    published: Option<Value>,
    /// A line without `path`: see `library_copy`.
    #[cfg(any(feature = "host", feature = "lsp"))]
    stored: Option<library_copy::Stored>,
}

impl Dependency {
    /// Those of the listed rights that the line neither types nor refuses.
    #[cfg(feature = "host")]
    fn adds(&self, given: &[&'static str]) -> Vec<&'static str> {
        let typed = [
            ("edit", self.edit),
            ("handlers", self.handlers),
            ("listen", self.listen),
            ("service", self.service),
            ("write", self.write),
        ];
        let adds = |right: &&&str| {
            !self.refused.contains(*right) && !typed.iter().any(|(t, on)| t == *right && *on)
        };
        given.iter().filter(adds).copied().collect()
    }

    /// Where its files are, from the project. Those of a line without `path`
    /// are read through `Package::line_manifest` and the loader alone.
    fn folder(&self) -> Option<&str> {
        #[cfg(any(feature = "host", feature = "lsp"))]
        if let Some(stored) = &self.stored {
            return Some(&stored.folder);
        }
        self.path.as_deref()
    }

    /// Declared as `{"shared": true}`: the application chooses the package.
    fn shared(&self) -> bool {
        self.folder().is_none() && self.tool_version.is_none()
    }

    fn dev_only(&self) -> bool {
        self.labels
            .iter()
            .any(|label| matches!(label.as_str(), "dev" | "local" | "ci"))
    }

    fn parse(id: &str, value: &Value, dev: bool, application: bool) -> Result<Self> {
        let fields = value.as_object().ok_or_else(manifest_error)?;
        let shared = fields.get("shared");
        let service = fields.get("service");
        let listen = fields.get("listen");
        let (write, edit) = (fields.get("write"), fields.get("edit"));
        let handlers = fields.get("handlers");
        let on = |value: Option<&Value>| value.is_some_and(|value| value == true);
        // The further databases that the program may reach, by name. Only
        // beside the grant of the service, on the package that has `sql.on`.
        let databases = match fields.get("databases") {
            None => Vec::new(),
            Some(list) if application && id == SQL && service.is_some_and(|on| on == true) => {
                database_names(list).ok_or_else(manifest_error)?
            }
            Some(_) => return Err(manifest_error()),
        };
        let published = fields.contains_key("sha256") || fields.contains_key("commit");
        if published && !(application && publisher::line(id, value)) {
            return Err(manifest_error());
        }
        // The application has its files in a folder of the project.
        let without = fields
            .get("pin")
            .is_some_and(|pin| pin.get("digest").is_some());
        let local = published || without || fields.contains_key("path");
        #[cfg(feature = "host")]
        let grants = match fields.get("host") {
            None => Grants::default(),
            Some(v) if application && local && !id.starts_with("kscript/") => Grants::parse(v)?,
            Some(_) => return Err(manifest_error()),
        };
        // A library may say where a package that it shares is, and which
        // versions of it fit.
        let origin = !published && fields.contains_key("git");
        let range = |v: &Value| {
            let any = crate::version::Version::parse("0.0.0");
            let range = v.as_str().filter(|s| s.len() <= 256);
            range.is_some_and(|s| any.is_ok_and(|v| v.satisfies(s).is_ok()))
        };
        if origin
            && !(shared.is_some()
                && publisher::origin(value)
                && fields.get("version").is_some_and(range))
        {
            return Err(manifest_error());
        }
        let from =
            usize::from(fields.contains_key("git")) + usize::from(fields.contains_key("dir"));
        let origin = from + usize::from(origin);
        if shared.is_some_and(|v| v != true || application || !identity(id))
            || [service, listen, write, edit, handlers]
                .into_iter()
                .flatten()
                .any(|v| !v.is_boolean() || !application || !local)
        {
            return Err(manifest_error());
        }
        let explicit = fields.get("labels");
        let pin = fields.get("pin");
        // A line without a path, whose library comes from the store.
        #[cfg(any(feature = "host", feature = "lsp"))]
        let stored = match pin.and_then(|pin| library_copy::line(id, pin)) {
            None => None,
            Some(read) => {
                let other = ["path", "shared", "host", "version", "commit", "sha256"];
                let other = other.iter().any(|key| fields.contains_key(*key));
                Some(
                    read.filter(|_| application && !other)
                        .ok_or_else(manifest_error)?,
                )
            }
        };
        // The command of production has no code that checks a publisher:
        // `validate` refuses such a line before it comes here.
        #[cfg(not(any(feature = "host", feature = "lsp")))]
        let stored: Option<()> = None;
        // Its own pin, apart from that of a copy in a folder.
        let pin = pin.filter(|_| stored.is_none());
        if let Some(v) = pin
            && (!fields.contains_key("path")
                || !application
                || v.as_object().is_none_or(|o| o.len() != 3)
                || v["version"]
                    .as_str()
                    .is_none_or(|s| crate::version::Version::parse(s).is_err())
                || !["manifestSha256", "sourceSha256"].iter().all(|k| {
                    v[k].as_str()
                        .is_some_and(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
                }))
        {
            return Err(manifest_error());
        }
        #[cfg(feature = "host")]
        let extra = usize::from(grants.any());
        #[cfg(not(feature = "host"))]
        let extra = 0;
        // Its version, commit and sha256, or one of path, version and shared.
        if fields.len() + usize::from(stored.is_some())
            != if published { 3 + from } else { 1 + origin }
                + usize::from(stored.is_some())
                + extra
                + usize::from(explicit.is_some())
                + usize::from(pin.is_some())
                + usize::from(service.is_some())
                + usize::from(listen.is_some())
                + usize::from(write.is_some())
                + usize::from(edit.is_some())
                + usize::from(handlers.is_some())
                + usize::from(fields.contains_key("databases"))
        {
            return Err(manifest_error());
        }
        let mut labels = match explicit {
            Some(values) => parse_labels(values).ok_or_else(manifest_error)?,
            None => Labels::new(),
        };
        if dev {
            labels.extend(DEV_LABELS.map(str::to_owned));
        }
        let source_mcp = application && id == MCP && fields.contains_key("path");
        let path = if stored.is_some() {
            None
        } else if published {
            Some(publisher::folder(id))
        } else if shared.is_some() {
            None
        } else if (matches!(id, MCP | FMT) && !source_mcp)
            || (application
                && matches!(id, LSP | "kscript/debug")
                && fields.contains_key("version"))
        {
            let known = value["version"].as_str().is_some_and(|version| match id {
                LSP => LSP_VERSIONS.contains(&version),
                _ => version == TOOL_VERSION,
            });
            if !application || !known {
                return Err(manifest_error());
            }
            if explicit.is_none() {
                let defaults = if id == FMT { FMT_LABELS } else { DEV_LABELS };
                labels.extend(defaults.map(str::to_owned));
            }
            None
        } else {
            if source_mcp {
                labels.extend(DEV_LABELS.map(str::to_owned));
            } else if !identity(id) {
                return Err(manifest_error());
            }
            let path = value["path"].as_str().ok_or_else(manifest_error)?;
            let path = path.strip_prefix("./").unwrap_or(path);
            // The cache of copies is never a source.
            if !local_path(path) || application && at_the_cache(Path::new(path)) {
                return Err(denied());
            }
            Some(path.to_owned())
        };
        Ok(Self {
            #[cfg(any(feature = "host", feature = "lsp"))]
            stored,
            path,
            labels,
            pin: pin.cloned(),
            service: on(service),
            listen: on(listen),
            write: on(write),
            edit: on(edit),
            handlers: on(handlers),
            #[cfg(feature = "host")]
            refused: ["edit", "handlers", "listen", "service", "write"]
                .into_iter()
                .filter(|right| fields.get(*right).is_some_and(|v| v == false))
                .collect(),
            databases,
            #[cfg(feature = "host")]
            grants,
            tool_version: value["version"]
                .as_str()
                .filter(|_| !published && shared.is_none())
                .map(str::to_owned),
            published: published.then(|| value.clone()),
        })
    }
}

/// How many libraries the help of a missing one puts into a command.
const NAMED: usize = 8;

/// Whether a folder of the project lies in `.kscript/libraries`, or holds it,
/// also on a file system that ignores case.
fn at_the_cache(folder: &Path) -> bool {
    let cache = [".kscript", "libraries"];
    let mut parts = folder.components();
    parts
        .by_ref()
        .zip(cache)
        .all(|(part, name)| part.as_os_str().eq_ignore_ascii_case(name))
}

/// Nothing is there below `root`, and no link on the way says otherwise.
fn absent(root: &Path, path: &str) -> bool {
    let mut at = root.to_owned();
    for part in path.split('/') {
        at.push(part);
        match at.symlink_metadata() {
            Ok(meta) if meta.is_dir() => {}
            Err(e) => return e.kind() == ErrorKind::NotFound,
            Ok(_) => return false,
        }
    }
    false
}

/// A path of the project, which may hold anything: in quotes, and without
/// what would change how a terminal shows the line.
fn quoted(path: &str) -> String {
    let mut out = "\"".to_owned();
    for c in path.chars() {
        let turns = matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}');
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c.is_control() || turns => out.push_str(&format!("\\u{{{:x}}}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The package whose `sql.on(NAME)` reaches a further database.
pub(crate) const SQL: &str = "kscript/sql";

/// `"databases": ["reports"]`: 1 to 16 names, each once and as the settings of
/// the provider allow them.
fn database_names(list: &Value) -> Option<Vec<String>> {
    let plain =
        |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_-".contains(&byte);
    let mut names = Vec::new();
    for name in list.as_array()? {
        let name = name.as_str()?;
        if !(1..=64).contains(&name.len())
            || !name.bytes().all(plain)
            || names.iter().any(|taken| taken == name)
        {
            return None;
        }
        names.push(name.to_owned());
    }
    (1..=16).contains(&names.len()).then_some(names)
}

fn identifier_part(part: &str) -> bool {
    !part.is_empty()
        && !part.starts_with('-')
        && !part.ends_with('-')
        && part
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether `name` is one that `dependencies` can name and an import can spell.
#[cfg(feature = "lsp")]
pub(crate) fn package_name(name: &str) -> bool {
    identity(name) || matches!(name, MCP | FMT)
}

fn identity(name: &str) -> bool {
    let Some((owner, package)) = name.split_once('/') else {
        return false;
    };
    !matches!(name, MCP | FMT)
        && owner != "std"
        && identifier_part(owner)
        && identifier_part(package)
}

/// What a bundle may list: other packages of this catalogue, each by its plain
/// name. No folder, version or anything else that `lib add` would follow.
pub(crate) fn bundle_list(fields: &serde_json::Map<String, Value>) -> Result<()> {
    let own = fields.get("name").and_then(Value::as_str);
    let listed = match fields.get("dependencies") {
        Some(listed) => Some(listed.as_object().ok_or_else(manifest_error)?),
        None => None,
    };
    let plain = |(id, dep): (&String, &Value)| {
        id.strip_prefix("kscript/").is_some_and(identifier_part)
            && own != Some(id)
            && *dep == json!({"shared": true})
    };
    if fields.contains_key("devDependencies") || !listed.into_iter().flatten().all(plain) {
        return Err(manifest_error());
    }
    Ok(())
}

fn parse_labels(value: &Value) -> Option<Labels> {
    let mut labels = Labels::new();
    for label in value.as_array()? {
        let text = label.as_str()?;
        if !identifier_part(text) || !labels.insert(text.to_owned()) {
            return None;
        }
    }
    Some(labels)
}

// serde_json keeps the last occurrence of a repeated key. Count object
// members before and after decoding to catch even differently escaped keys.
pub(crate) fn member_count(text: &str) -> usize {
    let mut quoted = false;
    let mut bytes = text.bytes();
    let mut count = 0;
    while let Some(b) = bytes.next() {
        match b {
            b'\\' if quoted => {
                bytes.next();
            }
            b'"' => quoted = !quoted,
            b':' if !quoted => count += 1,
            _ => {}
        }
    }
    count
}

/// The last part of a folder's path is the name a project uses for it.
fn folder_name(folder: &str) -> &str {
    folder.rsplit('/').next().unwrap_or(folder)
}

// A script selected by a manifest must share its directory, package and lock.
fn script_name(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|s| local_path(s) && !s.contains('/') && s.ends_with(".kscript"))
}

fn command_spec(value: &Value) -> bool {
    let function = |v: &Value| {
        v.as_str().is_some_and(|s| {
            !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        })
    };
    function(value)
        // A program in the project, `{"program": "command"}`.
        || (cfg!(feature = "host")
            && value.as_object().is_some_and(|m| m.len() == 1)
            && function(&value["program"]))
        || (value.as_object().is_some_and(|m| m.len() == 4)
            && function(&value["handler"])
            && function(&value["export"])
            && script_name(&value["file"])
                .and_then(|s| s.strip_suffix(".kscript"))
                .is_some_and(local_path)
            && value["option"]
                .as_str()
                .and_then(|s| s.strip_prefix("--"))
                .is_some_and(|s| {
                    identifier_part(s)
                        && !matches!(
                            s,
                            "list" | "lock" | "plan" | "exec" | "pass-env" | "json" | "locked"
                        )
                }))
}

/// Fails with `KS_PACKAGE_VERSION` when this compiler is outside a library's
/// `"kscript"` range. The diagnostic carries both versions as data.
pub(crate) fn compiler_meets(range: &str) -> Result<()> {
    let compiler = env!("CARGO_PKG_VERSION");
    let current = crate::version::Version::parse(compiler).map_err(|_| manifest_error())?;
    match current.satisfies(range) {
        Ok(true) => Ok(()),
        Ok(false) => {
            let mut diagnostic = error(
                "KS_PACKAGE_VERSION",
                text!("This library requires a different KScript compiler"),
            );
            diagnostic["required"] = json!(range);
            diagnostic["compiler"] = json!(compiler);
            Err(diagnostic)
        }
        Err(_) => Err(manifest_error()),
    }
}

fn manifest_error() -> Value {
    error(
        "KS_MANIFEST",
        text!("Invalid local kscript.json or unsupported fields"),
    )
}

// Contract files are separate sources. They may only declare types and
// cannot import code, acquire host privileges or execute at package load.
pub(crate) fn part_names(manifest: &Value) -> Result<Vec<&str>> {
    let Some(value) = manifest.get("parts") else {
        return Ok(Vec::new());
    };
    let names = value
        .as_array()
        .filter(|v| !v.is_empty() && v.len() <= 32)
        .ok_or_else(manifest_error)?;
    let mut parts = Vec::new();
    for name in names {
        let name = name.as_str().ok_or_else(manifest_error)?;
        let stem = name
            .strip_prefix("src/")
            .and_then(|s| s.strip_suffix(".kscript"))
            .ok_or_else(manifest_error)?;
        if !identifier_part(stem) || stem == "index" || parts.contains(&name) {
            return Err(manifest_error());
        }
        parts.push(name);
    }
    Ok(parts)
}

fn package_digest(entry: &str, parts: &[String]) -> String {
    if parts.is_empty() {
        return digest(entry);
    }
    let mut hashes = digest(entry);
    for part in parts {
        hashes.push_str(&digest(part));
    }
    digest(&hashes)
}

impl Package {
    fn empty(root: PathBuf, entry: PathBuf) -> Self {
        Self {
            manifest: None,
            name: None,
            root,
            entry,
            main: None,
            dependencies: BTreeMap::new(),
            dependency_roots: BTreeSet::new(),
            has_commands: false,
            paths: BTreeMap::new(),
            folders: Vec::new(),
            held: false,
            parts: Vec::new(),
        }
    }

    fn load(root: PathBuf, expected: Option<&str>, entry: PathBuf) -> Result<Self> {
        let mut package = Self::empty(root, entry);
        if expected.is_none() {
            // The user-wide installation can be absent. Never follow a link
            // in place of the project directory to read or publish a selection.
            match package.root.symlink_metadata() {
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(package),
                Ok(_) if regular(&package.root)?.is_dir() => {}
                _ => return Err(denied()),
            }
            if !has_manifest(&package.root)? {
                return Ok(package);
            }
        }
        let path = package.root.join(MANIFEST);
        let text = read(&path, &mut (64 * 1024)).map_err(|e| at(e, &path, None))?;
        package
            .validate(&text, expected)
            .map_err(|e| match e.get("start") {
                None if e["code"] == "KS_MANIFEST" && e.get("reason").is_none() => {
                    let again = || Self::empty(package.root.clone(), package.entry.clone());
                    let check = |text: &str| again().validate(text, expected);
                    manifest::explain(&text, expected.is_some(), &check)
                }
                _ => e,
            })
            .map_err(|e| at(e, &path, None))?;
        Ok(package)
    }

    /// The package of a line without `path`, from its checked manifest.
    fn held(app: &Self, id: &str, manifest: &str) -> Result<Self> {
        let folder = app.dependencies.get(id).and_then(Dependency::folder);
        let root = app.root.join(folder.ok_or_else(manifest_error)?);
        let mut package = Self::empty(root, PathBuf::new());
        package.held = true;
        package.validate(manifest, Some(id))?;
        Ok(package)
    }

    /// A source file that the manifest names. The paths of a held package
    /// passed the rules of a package file.
    fn file(&self, spec: &str) -> Result<PathBuf> {
        let plain = spec.strip_prefix("./").unwrap_or(spec);
        match self.held {
            true if local_path(plain) && !plain.contains("..") => Ok(self.root.join(plain)),
            true => Err(denied()),
            false => resolve_path(self, &self.root, spec, false),
        }
    }

    fn validate(&mut self, text: &str, expected: Option<&str>) -> Result<()> {
        let data: Value = serde_json::from_str(text).map_err(|_| manifest_error())?;
        let fields = data.as_object().ok_or_else(manifest_error)?;
        // A C# project names its program here. Ours holds what a packaged app is.
        let older = |app: &Value| app.get("main").is_some() || app.get("paths").is_some();
        if fields.get("app").is_some_and(older) {
            return Err(error(
                "KS_RENAMED",
                text!("kscript.json no longer has a main in app: use a top-level main and paths"),
            ));
        }
        if data["schemaVersion"] != 1
            || !fields.keys().all(|key| manifest::known(key))
            || member_count(text) != member_count(&data.to_string())
            || ["build", "http", "settings", "environments", "log"]
                .iter()
                .any(|k| fields.contains_key(*k) && (!cfg!(feature = "host") || expected.is_some()))
            || (expected.is_some()
                && ["devDependencies", "app", "repositories"]
                    .iter()
                    .any(|k| fields.contains_key(*k)))
            || fields.get("app").is_some_and(|app| !app.is_object())
            || fields.get("capabilities").is_some_and(|v| v != &json!([]))
        {
            return Err(manifest_error());
        }
        if let Some(range) = fields.get("kscript") {
            // A library states the compilers it needs. Check before any
            // dependency or source is read so an unmet range changes nothing.
            // An application asks for a release or a series, which the
            // installed command reads before it chooses one. Nothing else.
            let range = range
                .as_str()
                .filter(|r| (1..=256).contains(&r.len()))
                .ok_or_else(manifest_error)?;
            if expected.is_some() {
                compiler_meets(range)?;
            } else if manifest::release(range).is_none() && !manifest::series(range) {
                return Err(manifest_error());
            }
        }
        if let Some(main) = fields.get("main") {
            if expected.is_some() {
                return Err(manifest_error());
            }
            let main = script_name(main).ok_or_else(manifest_error)?;
            self.main = Some(main.to_owned());
            if cfg!(feature = "host") && self.entry.as_os_str().is_empty() {
                self.entry = self.root.join(main);
            }
        }
        if let Some(folders) = fields.get("folders") {
            let list = folders
                .as_array()
                .filter(|l| expected.is_some() && l.len() <= 8);
            for f in list.ok_or_else(manifest_error)? {
                let f = f
                    .as_str()
                    .filter(|f| f.split('/').all(identifier_part) && f.len() <= 64)
                    .ok_or_else(manifest_error)?;
                let name = folder_name(f);
                // These names already mean something to the project.
                if self.folders.iter().any(|g| folder_name(g) == name)
                    || matches!(
                        name,
                        "routes" | "policies" | "bootstrap" | "tests" | "src" | "libraries"
                    )
                {
                    return Err(manifest_error());
                }
                self.folders.push(f.to_owned());
            }
        }
        if let Some(paths) = fields.get("paths") {
            let paths = paths.as_object().ok_or_else(manifest_error)?;
            if expected.is_some() || paths.len() > 32 {
                return Err(manifest_error());
            }
            for (name, dir) in paths {
                let dir = dir.as_str().filter(|d| {
                    local_path(d)
                        && !d.starts_with("..")
                        && !d.split('/').any(|p| p == ".." || p == ".")
                });
                let Some(dir) = dir else {
                    return Err(manifest_error());
                };
                if !identifier_part(name) || name.len() > 64 {
                    return Err(manifest_error());
                }
                self.paths.insert(name.clone(), dir.to_owned());
            }
        }
        self.has_commands = fields.contains_key("commands");
        if let Some(entries) = fields.get("commands") {
            let commands = entries.as_object().ok_or_else(manifest_error)?;
            if expected.is_none()
                || commands.is_empty()
                || commands.len() > 32
                || commands
                    .iter()
                    .any(|(key, v)| !identifier_part(key) || key.len() > 64 || !command_spec(v))
            {
                return Err(manifest_error());
            }
        }
        let name = data["name"].as_str();
        if fields.contains_key("name")
            && !name.is_some_and(identity)
            && !(name == Some(MCP) && expected == Some(MCP))
        {
            return Err(manifest_error());
        }
        self.name = name.map(str::to_owned);
        #[cfg_attr(not(feature = "host"), allow(unused_mut))]
        let pinned = manifest::pinned(text, &data, expected.is_none());
        let mut info = json!({"name":name,"version":data["version"],"sha256":digest(&pinned)});
        if let Cow::Owned(text) = lock_text(text) {
            let pinned = manifest::pinned(&text, &data, expected.is_none());
            info["lockSha256"] = json!(digest(&pinned));
        }
        if let Some(check) = fields.get("check") {
            if !crate::lint::valid(check, identity) {
                return Err(manifest_error());
            }
            info["check"] = check.clone();
        }
        if fields
            .get("fmt")
            .is_some_and(|fmt| crate::fmt_settings::read(fmt).is_none())
        {
            return Err(manifest_error());
        }
        if fields
            .get("test")
            .is_some_and(|test| test_settings(test).is_none())
        {
            return Err(manifest_error());
        }
        if fields.get("repositories").is_some_and(|list| {
            !list
                .as_array()
                .is_some_and(|list| list.iter().all(Value::is_string))
        }) {
            return Err(manifest_error());
        }
        if fields.get("agents").is_some_and(|list| {
            !list
                .as_array()
                .is_some_and(|list| list.iter().all(Value::is_string))
        }) {
            return Err(manifest_error());
        }
        // A build without `host` refuses `http` above as an unknown field.
        #[cfg(feature = "host")]
        if fields.contains_key("http") || fields.contains_key("environments") {
            // Only the root application may loosen HTTP policy. A dependency
            // manifest that declares it is refused above, never ignored.
            let mut policy = fields.get("http").cloned().unwrap_or_else(|| json!({}));
            if let Some(port) = policy.as_object_mut().and_then(|p| p.remove("port")) {
                if !environment::port(&port) {
                    return Err(manifest_error());
                }
                info["port"] = port;
            }
            let at = |key: &str| manifest::locate(manifest_error(), text, key, true);
            let origins =
                site::taken(&mut policy, fields.get("environments")).map_err(|key| at(&key))?;
            let wrong = |(key, help): http::Wrong| {
                let mut found = manifest::locate(manifest_error(), text, &key, true);
                if !help.is_empty() {
                    let name = key.trim_start_matches("/http/");
                    found["reason"] = json!("value");
                    found["message"] = json!(format!(
                        "{name} in kscript.json has a value that is not allowed"
                    ));
                    found["help"] = json!(help);
                }
                found
            };
            let own = http::environment_headers(fields.get("environments")).map_err(wrong)?;
            let mut policy = http::policy(&policy).map_err(wrong)?;
            if let Some(all) = policy.as_object_mut() {
                all.extend(origins);
                all.extend(own);
            }
            if policy.as_object().is_some_and(|p| !p.is_empty()) || info.get("port").is_none() {
                info["httpPolicy"] = policy;
            }
        }
        #[cfg(feature = "host")]
        for (key, valid) in [
            ("log", manifest::log_settings as fn(&Value) -> bool),
            ("settings", Value::is_object),
            ("environments", environment::declared),
        ] {
            if let Some(value) = fields.get(key) {
                if !valid(value) {
                    return Err(manifest_error());
                }
                info[key] = value.clone();
            }
        }
        // Only the application may let its provider skip TLS. A package that
        // declares it is refused, never ignored.
        if let Some(listed) = fields.get("allowPlainHttp") {
            if !cfg!(feature = "host") || expected.is_some() || !plain_http(listed) {
                return Err(manifest_error());
            }
            info["allowPlainHttp"] = listed.clone();
        }
        self.manifest = Some(Rc::new(info));
        if expected.is_some() || fields.contains_key("version") {
            let version = data["version"].as_str().ok_or_else(manifest_error)?;
            if version.starts_with(['v', 'V']) || crate::version::Version::parse(version).is_err() {
                return Err(manifest_error());
            }
        }
        // A bundle only lists packages, which the application then declares
        // itself. It depends on none, so none has to be there for it.
        let bundle = expected.is_some() && fields.get("bundle").is_some_and(Value::is_object);
        if bundle {
            bundle_list(fields)?;
        }
        for (field, dev) in [("dependencies", false), ("devDependencies", true)] {
            let Some(deps) = fields.get(field).filter(|_| !bundle) else {
                continue;
            };
            #[cfg(not(any(feature = "host", feature = "lsp")))]
            no_line_without_path(fields)?;
            for (id, declaration) in deps.as_object().ok_or_else(manifest_error)? {
                let dependency = Dependency::parse(id, declaration, dev, expected.is_none())?;
                if self.dependencies.contains_key(id) {
                    return Err(manifest_error());
                }
                if let Some(path) = dependency.folder()
                    && !self.dependency_roots.insert(self.root.join(path))
                {
                    return Err(denied());
                }
                self.dependencies.insert(id.clone(), dependency);
            }
        }
        // Reserve labelled roots even when absent or omitted. A second package
        // cannot reach inside one or make its own root contain one.
        for dep in self
            .dependencies
            .values()
            .filter(|dep| !dep.labels.is_empty())
        {
            let Some(path) = dep.folder() else { continue };
            let root = self.root.join(path);
            if root
                .ancestors()
                .skip(1)
                .any(|p| self.dependency_roots.contains(p))
                || self
                    .dependency_roots
                    .range(root.clone()..)
                    .nth(1)
                    .is_some_and(|other| other.starts_with(&root))
            {
                return Err(denied());
            }
        }
        if let Some(id) = expected {
            if name != Some(id) || data["kind"] != "library" {
                return Err(error(
                    "KS_PACKAGE_ID",
                    text!("Expected the declared library identity"),
                ));
            }
            let exports = data["exports"]
                .as_object()
                .filter(|e| e.len() == 1)
                .ok_or_else(manifest_error)?;
            let export = exports
                .get(".")
                .and_then(Value::as_str)
                .ok_or_else(manifest_error)?;
            self.entry = self.file(export)?;
            for part in part_names(&data)? {
                let path = self.file(part)?;
                if path == self.entry {
                    return Err(manifest_error());
                }
                self.parts.push(path);
            }
        } else if fields.contains_key("exports")
            || fields.contains_key("parts")
            || fields.get("kind").is_some_and(|k| k != "application")
        {
            return Err(manifest_error());
        }
        Ok(())
    }

    /// The manifest of the library of a line without `path`, checked like every
    /// load of it, or none for another line. Whatever reads such a library
    /// beside the compiler takes it from here, never from the folder.
    fn line_manifest(&self, id: &str) -> Result<Option<String>> {
        Ok(self.line_manifests(&[id])?.remove(id))
    }

    /// The same for several lines. What the computer lacks of them is
    /// downloaded together, and one error names all that is not there.
    fn line_manifests(&self, ids: &[&str]) -> Result<BTreeMap<String, String>> {
        #[cfg(any(feature = "host", feature = "lsp"))]
        {
            let stored = |id: &&str| {
                let (id, dep) = self.dependencies.get_key_value(*id)?;
                Some((id.as_str(), dep.stored.as_ref()?))
            };
            let lines: Vec<_> = ids.iter().filter_map(stored).collect();
            if !lines.is_empty() {
                let files = library_copy::open(&self.root, &lines)?;
                let manifest = |&(id, stored): &(&str, &library_copy::Stored)| {
                    let manifest = files.get(&self.root.join(&stored.folder).join(MANIFEST));
                    let manifest = manifest.ok_or_else(manifest_error)?.clone();
                    Ok((id.to_owned(), crate::jsonc::plain(manifest)))
                };
                return lines.iter().map(manifest).collect();
            }
        }
        let _ = ids;
        Ok(BTreeMap::new())
    }

    // Only a deliberate lib get may replace a stale selection. Always check
    // its complete schema before writing, including on a refresh.
    fn selection(&self, refresh: bool) -> Result<Labels> {
        let path = self.root.join(SELECTION);
        if !lock_exists(&path)? {
            return Ok(Labels::new());
        }
        let invalid = || {
            at(
                error("KS_LOCK", text!("Invalid kscript.libs.lock")),
                &path,
                None,
            )
        };
        let text = read(&path, &mut (64 * 1024))?;
        let data: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
        let hash = data["manifestSha256"].as_str().ok_or_else(invalid)?;
        if data["schemaVersion"] != 1
            || data.as_object().is_none_or(|fields| {
                fields.len() != 3 + usize::from(fields.contains_key("packages"))
            })
            || member_count(&text) != member_count(&data.to_string())
            || hash.len() != 64
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(invalid());
        }
        if !refresh {
            let pins = self.dependencies.iter();
            let pins = ordered(pins.filter_map(|(id, dep)| Some((id, dep.pin.as_ref()?))));
            if (!pins.is_empty() && data["packages"] != json!(pins))
                || (pins.is_empty() && data.get("packages").is_some())
            {
                return Err(invalid());
            }
        }
        let omit = parse_labels(&data["omit"]).ok_or_else(invalid)?;
        if !refresh && !(self.manifest.as_ref()).is_some_and(|m| *locked_sha256(m) == hash) {
            let mut changed = error(
                "KS_LOCK_DRIFT",
                text!("Project manifest changed. Review it and run lib get again."),
            );
            // `kscript lock` alone stops here too, so the order counts.
            changed["help"] =
                json!("Review the change, then run kscript lib get, then kscript lock");
            return Err(at(changed, &path, None));
        }
        Ok(omit)
    }
}

/// Whether this command may download a library that is not on the computer.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn allow_download(fetch: bool) {
    library_copy::allow(fetch);
}

/// Fetches the lists where the program at `path` needs them, before programs
/// that each would ask for themselves are started.
#[cfg(all(feature = "host", feature = "ide", feature = "testing"))]
pub(crate) fn fetch_lists(path: &Path) {
    let Ok((app, _)) = application(path) else {
        return;
    };
    // Only a load says whether the program uses such a library, and asks then.
    if may_fetch()
        && app.dependencies.values().any(|dep| dep.stored.is_some())
        && crate::listed::lacking()
    {
        let _ = load(path, true);
    }
}

/// Whether this command may still use the network for libraries, which a
/// program that it starts is told.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn may_fetch() -> bool {
    library_copy::may_fetch()
}

/// `lib get`: every library of a line without `path`, of the tests too and
/// whether a program loads it or not, then the check of the whole selection.
/// The newest signed lists come first, where the network gives them.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn fetch_libraries(root: &Path, omit: &[String], locked: bool) -> Result<Value> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let lines: Vec<_> = app
        .dependencies
        .iter()
        .filter(|(_, dep)| !omit.iter().any(|label| dep.labels.contains(label)))
        .filter_map(|(id, dep)| Some((id.as_str(), dep.stored.as_ref()?)))
        .collect();
    let ids: Vec<&str> = lines.iter().map(|(id, _)| *id).collect();
    if !lines.is_empty() {
        library_copy::refresh_lists();
        library_copy::open(&app.root, &lines)?;
    }
    match locked {
        // It refuses what a run refuses, such as a withdrawn version.
        true => selection(root, omit, false).map(|_| json!({"libraries": ids})),
        false => lib_get(root, omit),
    }
}

/// Whether the manifest names the assistant server, whatever this computer selects.
#[cfg(feature = "host")]
pub(crate) fn declares_mcp(root: &Path) -> Result<bool> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    Ok(app
        .dependencies
        .get(MCP)
        .is_some_and(|dep| dep.path.is_none()))
}

/// Verify the tool declaration without loading any source libraries.
pub fn require_mcp(root: &Path) -> Result<()> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let omit = app.selection(false)?;
    if app
        .dependencies
        .get(MCP)
        .is_some_and(|dep| dep.path.is_none() && dep.labels.is_disjoint(&omit))
    {
        return Ok(());
    }
    Err(at(
        error(
            "KS_MCP_DEPENDENCY",
            text!("Declare kscript/mcp version 0.1.0 and include it in the library selection"),
        ),
        &root.join(MANIFEST),
        None,
    ))
}

// Selecting a package never allows project code to replace a tool executable.
pub fn check_tool(root: &Path, id: &str, code: &str) -> Result<()> {
    // Package maintainers can run developer commands from a library root.
    // This does not enable a library to replace a tool or declare its grants.
    if has_manifest(root)? && regular(root)?.is_dir() {
        let text = read(&root.join(MANIFEST), &mut 65536)?;
        let manifest: Value = serde_json::from_str(&text).map_err(|_| manifest_error())?;
        if manifest["kind"] == "library" {
            let name = manifest["name"].as_str().ok_or_else(manifest_error)?;
            Package::load(root.to_owned(), Some(name), PathBuf::new())?.selection(false)?;
            return Ok(());
        }
    }
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let omit = app.selection(false)?;
    let selected = match app.dependencies.get(id) {
        Some(dep) => dep.labels.is_disjoint(&omit),
        None => !DEV_LABELS.iter().any(|label| omit.contains(*label)),
    };
    if !selected {
        return Err(error(
            code,
            text!("Library selection excludes the requested developer tool"),
        ));
    }
    Ok(())
}

/// The standalone formatter is available without a project declaration.
/// A project can still exclude it by its default or explicitly declared labels.
pub fn check_fmt(root: &Path) -> Result<()> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let omit = app.selection(false)?;
    let selected = match app.dependencies.get(FMT) {
        Some(dep) => dep.labels.is_disjoint(&omit),
        None => !FMT_LABELS.iter().any(|label| omit.contains(*label)),
    };
    if !selected {
        return Err(error(
            "KS_FMT_OMITTED",
            text!("Library selection excludes kscript/fmt"),
        ));
    }
    Ok(())
}

/// Validate the selected local packages before publishing any new selection.
/// No application entry point, network, package scripts or executable tools
/// are needed to check the manifests and exported sources.
pub fn lib_get(root: &Path, omit: &[String]) -> Result<Value> {
    selection(root, omit, true)
}

/// `lib_get`, which `write` alone lets change the selection.
fn selection(root: &Path, omit: &[String], write: bool) -> Result<Value> {
    if omit.iter().any(|label| !identifier_part(label)) {
        return Err(error(
            "KS_LABEL",
            text!("Use lowercase letters, digits and interior hyphens in labels"),
        ));
    }
    let app = Rc::new(Package::load(root.to_owned(), None, PathBuf::new())?);
    let manifest = app
        .manifest
        .as_ref()
        .ok_or_else(|| at(manifest_error(), &root.join(MANIFEST), None))?;
    app.selection(true)?;
    let omit: Labels = distinct(omit.iter().cloned());
    let sha256 = locked_sha256(manifest);
    let mut lock = json!({"schemaVersion":1,"manifestSha256":sha256,"omit":omit});
    let pins = app.dependencies.iter();
    let pins = ordered(pins.filter_map(|(id, dep)| Some((id, dep.pin.as_ref()?))));
    if !pins.is_empty() {
        lock["packages"] = json!(pins);
    }
    let text = locks::canonical(&lock);
    if text.len() > 64 * 1024 {
        return Err(error("KS_LOCK", text!("Library selection too large")));
    }
    let mut graph = Graph::new(&app, omit, true, None);
    let mut queue = VecDeque::from([(Rc::clone(&app), 0)]);
    let mut queued = BTreeSet::new();
    let mut selected = BTreeSet::new();
    let mut omitted = BTreeSet::new();
    while let Some((owner, depth)) = queue.pop_front() {
        for (id, dep) in &owner.dependencies {
            if graph.omitted(id, dep) {
                omitted.insert(id.clone());
                continue;
            }
            selected.insert(id.clone());
            if dep.tool_version.is_some() {
                continue;
            }
            let library = graph.library(&owner, id)?;
            // Visit a library as an import, never as an application. The same
            // graph accounts for shared imports only once across all roots.
            graph.visit(&library, library.entry.clone(), depth + 1)?;
            if queued.insert(id.clone()) {
                queue.push_back((library, depth + 1));
            }
        }
    }
    if !selected.is_disjoint(&omitted) {
        return Err(error(
            "KS_PACKAGE_CONFLICT",
            text!("Conflicting library selections for the same package identity"),
        ));
    }
    if write {
        commit_lock(&root.join(SELECTION), &text)?;
    }
    lock["selected"] = json!(selected);
    lock["omitted"] = json!(omitted);
    Ok(lock)
}

struct Graph<'a> {
    app: &'a Package,
    project: Rc<Project>,
    /// The library whose test or example this is. The program's relative
    /// imports are that library's files, and stay inside it.
    library: Option<PathBuf>,
    omit: Labels,
    dev: bool,
    partial: Option<Vec<Stmt>>,
    /// Source text for an entry that is not a file (`kscript test` examples).
    text: Option<String>,
    /// The mistakes so far, whose statements this read leaves out.
    mistakes: Option<&'a mut Mistakes>,
    #[cfg(feature = "lsp")]
    reads: Option<&'a mut buffers::Reads>,
    modules: Vec<Module>,
    // A pending index marks the current DFS chain, distinguishing cycles
    // from a shared dependency that has already been parsed.
    seen: BTreeMap<PathBuf, Option<usize>>,
    packages: BTreeMap<String, Rc<Package>>,
    /// The folders of `SQL_PACKAGES` that another one of them brought.
    brought_sql: BTreeSet<PathBuf>,
    budget: u64,
    /// The checked files of the libraries of lines without `path`.
    held: BTreeMap<PathBuf, String>,
    /// The files that a shell has read, and those that this line reads.
    #[cfg(all(feature = "host", feature = "ide"))]
    texts: Option<(shell::Texts, shell::Texts)>,
    /// The library whose command this program is.
    #[cfg(feature = "host")]
    command: Option<String>,
    // The next module visited is a route file an `app` block lists, which
    // may hold one top-level block.
    #[cfg(feature = "host")]
    part: bool,
    // The part is a listed routes file: only it may import one.
    #[cfg(feature = "host")]
    route_part: bool,
    // Listed routes files: only the application and other routes files import them.
    #[cfg(feature = "host")]
    routes: BTreeSet<usize>,
}

impl<'a> Graph<'a> {
    fn new(app: &'a Rc<Package>, omit: Labels, dev: bool, partial: Option<Vec<Stmt>>) -> Self {
        let mut packages = BTreeMap::new();
        if let Some(name) = &app.name {
            packages.insert(name.clone(), Rc::clone(app));
        }
        Self {
            held: BTreeMap::new(),
            app,
            project: Rc::new(Project::of(app)),
            library: None,
            omit,
            dev,
            partial,
            text: None,
            mistakes: None,
            #[cfg(feature = "lsp")]
            reads: None,
            modules: Vec::new(),
            seen: BTreeMap::new(),
            packages,
            brought_sql: BTreeSet::new(),
            budget: MAX_BYTES,
            #[cfg(all(feature = "host", feature = "ide"))]
            texts: None,
            #[cfg(feature = "host")]
            command: None,
            #[cfg(feature = "host")]
            part: false,
            #[cfg(feature = "host")]
            route_part: false,
            #[cfg(feature = "host")]
            routes: BTreeSet::new(),
        }
    }

    /// Makes the program a test or an example of `library`, if there is one.
    fn within(&mut self, library: Option<PathBuf>) {
        if let Some(library) = &library {
            let mut project = Project::of(self.app);
            project.library = true;
            #[cfg(feature = "host")]
            {
                let name = library_manifest(library);
                project.tested = name.and_then(|m| m["name"].as_str().map(str::to_owned));
                project.folder = Some(library.clone());
            }
            #[cfg(not(feature = "host"))]
            let _ = library;
            self.project = Rc::new(project);
        }
        self.library = library;
    }

    /// The application's own line for this very folder.
    fn chosen(&self, package: &Package) -> Option<&'a Dependency> {
        let dep = self.app.dependencies.get(package.name.as_ref()?)?;
        let path = dep.folder()?;
        (self.app.root.join(path) == package.root).then_some(dep)
    }

    /// Whether this is one of `SQL_PACKAGES` that the application lists, or
    /// that such a package brings. A name alone, as in the folder of another
    /// library, gives nothing.
    fn sql_package(&self, package: &Package) -> bool {
        let name = package.name.as_deref();
        name.is_some_and(|name| SQL_PACKAGES.contains(&name))
            && !std::ptr::eq(package, self.app)
            && (self.chosen(package).is_some() || self.brought_sql.contains(&package.root))
    }

    /// Whether a file may give the database SQL that it built: one of an
    /// `sql_package`, or the entry of a package that the application pins,
    /// which is all that a pin covers. No file of the application may, by
    /// any name. `compiler/written.rs` holds every other file to SQL that is
    /// written in it.
    fn builds_sql(&self, package: &Package, path: &Path) -> bool {
        let pinned = |dep: &Dependency| dep.pin.is_some() || dep.published.is_some();
        self.sql_package(package)
            || (!std::ptr::eq(package, self.app)
                && path == package.entry
                && self.chosen(package).is_some_and(pinned))
    }

    /// Whether the application took this package from GitHub.
    fn published(&self, package: &Package) -> bool {
        let line = package.name.as_ref();
        let line = line.and_then(|id| self.app.dependencies.get(id));
        package.root != self.app.root && line.is_some_and(|dep| dep.published.is_some())
    }

    fn import(
        &mut self,
        package: &Package,
        from: &Path,
        spec: &str,
        depth: usize,
    ) -> Result<usize> {
        if spec.starts_with("./") || spec.starts_with("../") {
            // Its line locks no file beside the manifest, entry and parts.
            if self.published(package) || package.held {
                return Err(denied());
            }
            let path = resolve_path(package, from.parent().ok_or_else(denied)?, spec, false)?;
            let library = self.library.as_ref();
            if std::ptr::eq(package, self.app) && library.is_some_and(|l| !path.starts_with(l)) {
                return Err(denied());
            }
            return self.visit(package, path, depth);
        }
        let dependency = self.library(package, spec)?;
        self.visit(&dependency, dependency.entry.clone(), depth)
    }

    // An application exclusion follows the identity, even if a nested
    // manifest declares another copy of the package under a different path.
    fn omitted(&self, id: &str, dep: &Dependency) -> bool {
        !dep.labels.is_disjoint(&self.omit)
            || self
                .app
                .dependencies
                .get(id)
                .is_some_and(|root| !root.labels.is_disjoint(&self.omit))
    }

    fn library(&mut self, package: &Package, spec: &str) -> Result<Rc<Package>> {
        let unavailable = || {
            error(
                "KS_IMPORT",
                text!(
                    "Expected a declared dependency in this environment or a relative .kscript file"
                ),
            )
        };
        let dep = package.dependencies.get(spec).ok_or_else(unavailable)?;
        // Before the first `kscript/` library of a project that has one without
        // a path: the lists are read once, and each such library is checked
        // against them.
        #[cfg(all(feature = "host", feature = "ide"))]
        if spec.starts_with("kscript/")
            && self
                .app
                .dependencies
                .values()
                .any(|line| line.stored.is_some())
        {
            library_copy::fetch_lacking();
        }
        if self.omitted(spec, dep) {
            return Err(error(
                "KS_IMPORT",
                text!("Library excluded by lib get. Review the omitted labels."),
            ));
        }
        // A dev command may share another explicitly selected dev command.
        // Ordinary libraries cannot promote a dev-only identity to runtime.
        let nested = package.root != self.app.root;
        let shared = nested && dep.shared();
        if dep.dev_only() && !self.dev {
            return Err(unavailable());
        }
        if nested
            && self
                .app
                .dependencies
                .get(spec)
                .is_some_and(Dependency::dev_only)
        {
            let command = self.dev
                && shared
                && package.has_commands
                && package
                    .name
                    .as_ref()
                    .and_then(|id| self.app.dependencies.get(id))
                    .is_some_and(|owner| {
                        owner.dev_only()
                            && owner
                                .folder()
                                .is_some_and(|p| self.app.root.join(p) == package.root)
                    });
            if !command {
                return Err(unavailable());
            }
            let selected = self.library(self.app, spec)?;
            if !selected.has_commands {
                return Err(unavailable());
            }
            return Ok(selected);
        }
        // Re-use the root path, pin, labels and identity checks.
        if shared {
            // The project's own libraries, and their rights, are not for a
            // package from GitHub.
            let theirs = |dep: &Dependency| dep.published.is_none();
            if self.published(package)
                && !spec.starts_with("kscript/")
                && self.app.dependencies.get(spec).is_some_and(theirs)
            {
                return Err(publisher::refused());
            }
            return self.library(self.app, spec);
        }
        #[cfg(any(feature = "host", feature = "lsp"))]
        if package.root == self.app.root && dep.stored.is_some() {
            return self.stored(spec, dep.folder().unwrap_or_default());
        }
        // What the application takes from the store loads from there alone.
        #[cfg(any(feature = "host", feature = "lsp"))]
        if self
            .app
            .dependencies
            .get(spec)
            .is_some_and(|line| line.stored.is_some())
        {
            return Err(error(
                "KS_PACKAGE_CONFLICT",
                text!("Package resolves to multiple locations"),
            ));
        }
        let path = dep.path.as_ref().ok_or_else(unavailable)?;
        let inside = package.root.join(path);
        if inside.strip_prefix(&self.app.root).is_ok_and(at_the_cache) {
            return Err(denied());
        }
        if package.root == self.app.root && absent(&package.root, path) {
            return Err(self.not_there());
        }
        let root = resolve_path(package, &package.root, path, true)?;
        if SQL_PACKAGES.contains(&spec) && self.sql_package(package) {
            self.brought_sql.insert(root.clone());
        }
        if let Some(loaded) = self.packages.get(spec) {
            if loaded.root != root {
                return Err(error(
                    "KS_PACKAGE_CONFLICT",
                    text!("Package resolves to multiple locations"),
                ));
            }
            return Ok(Rc::clone(loaded));
        }
        let loaded = Rc::new(Package::load(root, Some(spec), PathBuf::new())?);
        if let Some(pin) = self.app.dependencies.get(spec).and_then(|d| d.pin.as_ref()) {
            let manifest = loaded.manifest.as_ref().ok_or_else(manifest_error)?;
            if manifest["sha256"] != pin["manifestSha256"] || manifest["version"] != pin["version"]
            {
                return Err(error(
                    "KS_LOCK_DRIFT",
                    text!("Installed package manifest differs from the selected version"),
                ));
            }
        }
        let line = self.app.dependencies.get(spec);
        if let Some(line) = line.and_then(|dep| dep.published.as_ref()) {
            publisher::check(&loaded, line)?;
        }
        self.packages.insert(spec.to_owned(), Rc::clone(&loaded));
        Ok(loaded)
    }

    /// The library of a line without `path`, from its checked bytes.
    #[cfg(any(feature = "host", feature = "lsp"))]
    fn stored(&mut self, spec: &str, path: &str) -> Result<Rc<Package>> {
        if let Some(loaded) = self.packages.get(spec) {
            // Another copy under this name came first.
            if !loaded.held || loaded.root != self.app.root.join(path) {
                return Err(error(
                    "KS_PACKAGE_CONFLICT",
                    text!("Package resolves to multiple locations"),
                ));
            }
            return Ok(Rc::clone(loaded));
        }
        // All of them at once, so that one error names every one that is not there.
        if self.held.is_empty() {
            let lines: Vec<_> = self
                .app
                .dependencies
                .iter()
                .filter(|(id, dep)| !self.omitted(id, dep))
                .filter_map(|(id, dep)| Some((id.as_str(), dep.stored.as_ref()?)))
                .collect();
            self.held = library_copy::open(&self.app.root, &lines)?
                .into_iter()
                .collect();
        }
        let manifest = self.held.get(&self.app.root.join(path).join(MANIFEST));
        let manifest = manifest.ok_or_else(manifest_error)?.clone();
        let mut package = Package::held(self.app, spec, &manifest)?;
        let pin = self
            .app
            .dependencies
            .get(spec)
            .and_then(|dep| dep.stored.as_ref());
        if let (Some(pin), Some(info)) = (pin, package.manifest.as_mut()) {
            Rc::make_mut(info)["stored"] = json!({"digest": pin.digest, "size": pin.size});
        }
        let loaded = Rc::new(package);
        self.packages.insert(spec.to_owned(), Rc::clone(&loaded));
        Ok(loaded)
    }

    /// The files of a package as the signed lists name them.
    #[cfg(any(feature = "host", feature = "lsp"))]
    fn listed_files(
        &self,
        package: &Package,
        entry: &str,
        parts: &[String],
    ) -> Result<std::collections::BTreeMap<String, String>> {
        // The manifest as it lies there, not as it is read without comments.
        let manifest = package.root.join(MANIFEST);
        let manifest = match self.held.get(&manifest) {
            Some(text) => text.clone(),
            None => {
                let bytes = crate::store::bytes(&manifest, 65536).ok_or_else(manifest_error)?;
                String::from_utf8(bytes).map_err(|_| manifest_error())?
            }
        };
        let mut files = std::collections::BTreeMap::from([
            (MANIFEST.to_owned(), manifest),
            ("src/index.kscript".to_owned(), entry.to_owned()),
        ]);
        for (file, text) in package.parts.iter().zip(parts) {
            let at = file.strip_prefix(&package.root).map_err(|_| denied())?;
            files.insert(at.to_string_lossy().replace('\\', "/"), text.clone());
        }
        Ok(files)
    }

    /// The lists of the publisher and the digest of a first-party library as
    /// it was loaded: its manifest, entry and parts, and no file beside them.
    /// Refuses what the publisher withdrew, in a folder or from the store.
    #[cfg(any(feature = "host", feature = "lsp"))]
    fn said(
        &self,
        package: &Package,
        entry: &str,
        parts: &[String],
    ) -> Result<Option<(&'static crate::listed::Published, String)>> {
        let name = package.name.as_deref();
        let Some(name) = name.filter(|name| name.starts_with("kscript/")) else {
            return Ok(None);
        };
        if std::ptr::eq(package, self.app) {
            return Ok(None);
        }
        let published = crate::listed::published()?;
        if package.held && !published.is_some_and(|published| published.withdrawals) {
            let mut e = crate::listed::no_list();
            e["package"] = json!(name);
            return Err(e);
        }
        let Some(published) = published else {
            return Ok(None);
        };
        let files = self.listed_files(package, entry, parts)?;
        let digest = crate::package_file::digest(&files);
        let version = package
            .manifest
            .as_ref()
            .and_then(|m| m["version"].as_str());
        let loaded = crate::listed::Loaded {
            name,
            version: version.unwrap_or_default(),
            digest: &digest,
        };
        if let Some(refused) = published.lists.refusal(loaded) {
            return Err(refused);
        }
        if !package.held
            && let Some(warning) = published.lists.warning(loaded)
        {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "{warning}");
        }
        Ok(Some((published, digest)))
    }

    /// Every library of the application that is not in its folder, and what
    /// brings them back: KScript its own, git those of the project.
    fn not_there(&self) -> Value {
        let gone = self.app.dependencies.iter().filter(|(id, dep)| {
            let at = dep.path.as_ref();
            !self.omitted(id, dep) && at.is_some_and(|at| absent(&self.app.root, at))
        });
        let (mut installed, mut own) = (vec![], vec![]);
        let mut all = vec![];
        for (id, dep) in gone {
            all.push(id.as_str());
            if dep.pin.is_some() || dep.published.is_some() || id.starts_with("kscript/") {
                installed.push(id.as_str());
            } else {
                own.extend(dep.path.as_deref());
            }
        }
        let mut help = vec![];
        if !installed.is_empty() {
            let tool = match cfg!(feature = "ide") {
                true => "",
                false => text!(" with the developer CLI"),
            };
            // Without names it brings all of them back.
            let names = match installed.len() <= NAMED {
                true => [" ", &installed.join(" ")].concat(),
                false => String::new(),
            };
            help.push(format!(
                "Run{tool}: kscript lib update{names}. A newer KScript moves versions up."
            ));
        }
        if !own.is_empty() {
            let mut shown: Vec<String> = own.iter().take(3).map(|path| quoted(path)).collect();
            if own.len() > 3 {
                shown.push(format!("and {} more", own.len() - 3));
            }
            help.push(format!(
                "Restore from git what is your own: {}.",
                shown.join(", ")
            ));
        }
        let mut e = error(
            "KS_LIBRARY_MISSING",
            text!("Libraries of this project are not in their folders"),
        );
        e["packages"] = json!(all);
        e["help"] = json!(help.join(" "));
        e
    }

    fn parse(&mut self, path: &Path, source: &str, test: bool) -> Result<Vec<Stmt>> {
        let parsed = syntax::parse_source(source, test);
        let Some(mistakes) = &mut self.mistakes else {
            return parsed.map_err(|e| at(e, path, None));
        };
        let mut stmts = parsed.map_err(|_| mistakes.broken(path, source, test))?;
        mistakes.apply(path, source, &mut stmts);
        Ok(stmts)
    }

    fn read(&mut self, path: &Path) -> Result<String> {
        // What was checked is what is compiled: the file is not read again.
        if let Some(text) = self.held.get(path) {
            let limit = || error("KS_MODULE_LIMIT", text!("Module graph exceeds size limit"));
            let left = self.budget.checked_sub(text.len() as u64);
            self.budget = left.ok_or_else(limit)?;
            return Ok(match path.ends_with(MANIFEST) {
                true => crate::jsonc::plain(text.clone()),
                false => text.clone(),
            });
        }
        #[cfg(feature = "lsp")]
        if let Some(reads) = &mut self.reads {
            return reads.read(path, &mut self.budget);
        }
        #[cfg(all(feature = "host", feature = "ide"))]
        if let Some((known, new)) = &mut self.texts {
            return shell::read(path, known, new, &mut self.budget);
        }
        read(path, &mut self.budget)
    }

    fn visit(&mut self, package: &Package, path: PathBuf, depth: usize) -> Result<usize> {
        #[cfg(feature = "lsp")]
        if let Some(reads) = &mut self.reads {
            reads.enter(&path);
            let done = self.visit_file(package, path, depth);
            if let Some(reads) = &mut self.reads {
                reads.leave();
            }
            return done;
        }
        self.visit_file(package, path, depth)
    }

    fn visit_file(&mut self, package: &Package, path: PathBuf, depth: usize) -> Result<usize> {
        #[cfg(feature = "host")]
        let part = std::mem::take(&mut self.part);
        #[cfg(feature = "host")]
        let route_part = std::mem::take(&mut self.route_part);
        if let Some(id) = self.seen.get(&path) {
            return id.ok_or_else(|| error("KS_IMPORT_CYCLE", text!("Cyclic module import")));
        }
        let id = self.modules.len();
        if depth > 32 || id >= 256 {
            return Err(error(
                "KS_MODULE_LIMIT",
                text!("Too many modules or imports too deeply nested"),
            ));
        }
        let source = match self.text.take() {
            Some(text) => text,
            None => self.read(&path)?,
        };
        let mut parts = Vec::new();
        if path == package.entry {
            for file in &package.parts {
                parts.push(self.read(file).map_err(|e| at(e, file, None))?);
            }
        }
        if path == package.entry
            && let Some(dep) = package
                .name
                .as_ref()
                .and_then(|id| self.app.dependencies.get(id))
            && (dep
                .pin
                .as_ref()
                .is_some_and(|pin| package_digest(&source, &parts) != pin["sourceSha256"])
                || dep.published.as_ref().is_some_and(|line| {
                    let manifest = package.manifest.as_ref();
                    let manifest = manifest.and_then(|m| m["sha256"].as_str());
                    let code = package_digest(&source, &parts);
                    line["sha256"] != publisher::sha256(manifest.unwrap_or_default(), &code)
                }))
        {
            return Err(error(
                "KS_LOCK_DRIFT",
                text!("Installed package source differs from the selected version"),
            ));
        }
        let mut stmts = if let Some(stmts) = self.partial.take() {
            stmts
        } else {
            self.parse(&path, &source, is_test_source(&path))?
        };
        let mut manifest = package.manifest.clone();
        let mut part_starts = Vec::new();
        if !parts.is_empty() {
            let mut hashes = BTreeMap::new();
            let mut locked = BTreeMap::new();
            for (file, text) in package.parts.iter().zip(&parts) {
                let declarations = self.parse(file, text, false)?;
                if let Some(stmt) = code_in(&declarations) {
                    let code = match stmt.kind {
                        S::Reexport { .. } => "KS_REEXPORT",
                        _ => "KS_MODULE_BODY",
                    };
                    return Err(at(
                        error(
                            code,
                            text!(
                                "Contract files may only declare types, interfaces, enums and constants"
                            ),
                        ),
                        file,
                        Some(stmt),
                    ));
                }
                let name = file.file_name().unwrap().to_string_lossy();
                if let Cow::Owned(text) = lock_text(text) {
                    locked.insert(name.clone(), digest(&text));
                }
                hashes.insert(name, digest(text));
                part_starts.push((stmts.len(), file.clone()));
                stmts.extend(declarations);
            }
            Rc::make_mut(manifest.as_mut().unwrap())["parts"] = json!(hashes);
            if !locked.is_empty() {
                let mut all = json!(hashes);
                for (name, digest) in locked {
                    all[name.as_ref()] = json!(digest);
                }
                Rc::make_mut(manifest.as_mut().unwrap())["lockParts"] = all;
            }
        }
        // What the publisher says of these bytes, by their version and digest.
        // Refused here in every build that has the lists; the rights are the host's.
        #[cfg(any(feature = "host", feature = "lsp"))]
        #[cfg_attr(not(feature = "host"), allow(unused_variables))]
        let said = match path == package.entry {
            true => self.said(package, &source, &parts)?,
            false => None,
        };
        let library = !std::ptr::eq(package, self.app) && path == package.entry;
        let shared = |id: &str| package.dependencies.get(id).is_some_and(Dependency::shared);
        let entry = part_starts.first().map_or(stmts.len(), |p| p.0);
        let members = members::offered(library, shared, &path, &source, &stmts, entry)?;
        #[cfg(feature = "host")]
        let entry_parts = parts.clone();
        let contracts: Vec<_> = package.parts.iter().cloned().zip(parts).collect();
        // Only the precise package entry at the application's chosen local path
        // can hold a delegation. Never inherit it in a relative source file.
        let direct = self.chosen(package).filter(|_| path == package.entry);
        // What the signed list adds to the line of the application, never to a
        // package that a library brings.
        #[cfg(feature = "host")]
        let by_version = said.as_ref().filter(|(lists, _)| lists.by_version);
        #[cfg(feature = "host")]
        let listed = direct.map_or_else(Vec::new, |d| {
            if let Some((published, held)) = by_version {
                let name = package.name.as_deref().unwrap_or_default();
                let version = manifest
                    .as_deref()
                    .and_then(|info| info["version"].as_str());
                let loaded = crate::listed::Loaded {
                    name,
                    version: version.unwrap_or_default(),
                    digest: held,
                };
                return d.adds(&crate::rights::held_to_ceiling(
                    name,
                    published.lists.rights(loaded),
                ));
            }
            let entry_digest = digest(&source);
            let loaded = manifest.as_deref().and_then(|info| {
                let parts = info["parts"].as_object().into_iter().flatten();
                Some(crate::rights::Loaded {
                    name: info["name"].as_str()?,
                    version: info["version"].as_str()?,
                    manifest: info["sha256"].as_str()?,
                    entry: &entry_digest,
                    parts: parts
                        .filter_map(|(name, held)| Some((name.clone(), held.as_str()?.into())))
                        .collect(),
                })
            });
            d.adds(loaded.as_ref().map_or(&[][..], crate::rights::of))
        });
        #[cfg(not(feature = "host"))]
        let listed: Vec<&str> = Vec::new();
        // Nothing here grants anything: it only lets a refusal say why.
        #[cfg(feature = "host")]
        if path == package.entry
            && let Some(info) = manifest.as_ref()
            && let Some(name) = info["name"].as_str()
            && (matches!(lock_text(&source), Cow::Owned(_)) || info.get("lockParts").is_some())
        {
            let entry = Source::from(lock_text(&source).into_owned());
            let lf_parts = info.get("lockParts").or_else(|| info.get("parts"));
            let adapter = !reviewed(name, &Source::from(source.as_str()), info.get("parts"))
                && reviewed(name, &entry, lf_parts);
            let parts = lf_parts.and_then(Value::as_object).into_iter().flatten();
            let parts = parts
                .filter_map(|(name, held)| Some((name.clone(), held.as_str()?.into())))
                .collect();
            // What the signed list would give these files with LF line ends.
            let signed = match direct.filter(|_| listed.is_empty()) {
                None => false,
                Some(d) => match (by_version, info["version"].as_str()) {
                    (Some((published, _)), version) => {
                        let mut files = self.listed_files(package, &source, &entry_parts)?;
                        for text in files.values_mut() {
                            *text = lock_text(text).into_owned();
                        }
                        let loaded = crate::listed::Loaded {
                            name,
                            version: version.unwrap_or_default(),
                            digest: &crate::package_file::digest(&files),
                        };
                        let rights = published.lists.rights(loaded);
                        !d.adds(&crate::rights::held_to_ceiling(name, rights))
                            .is_empty()
                    }
                    (None, version) => version.zip(locked_sha256(info).as_str()).is_some_and(
                        |(version, manifest)| {
                            !d.adds(crate::rights::of(&crate::rights::Loaded {
                                name,
                                version,
                                manifest,
                                entry: entry.digest(),
                                parts,
                            }))
                            .is_empty()
                        },
                    ),
                },
            };
            if adapter || signed {
                let folder = package.root.strip_prefix(&self.app.root).ok();
                let folder = folder.map(|f| f.to_string_lossy().replace('\\', "/"));
                Rc::make_mut(manifest.as_mut().unwrap())["lineEnds"] = json!(folder);
            }
        }
        let has = |right: &str| listed.contains(&right);
        let service_access = direct.is_some_and(|d| d.service) || has("service");
        let listen_access = direct.is_some_and(|d| d.listen) || has("listen");
        let write_access = direct.is_some_and(|d| d.write) || has("write");
        let edit_access = direct.is_some_and(|d| d.edit) || has("edit");
        let handlers = direct.is_some_and(|d| d.handlers) || has("handlers");
        if !listed.is_empty()
            && let Some(info) = manifest.as_mut()
        {
            Rc::make_mut(info)["listedRights"] = json!(listed);
        }
        // A refusal says that the project switched the right off.
        #[cfg(feature = "host")]
        if let Some(refused) = direct.map(|d| &d.refused).filter(|r| !r.is_empty())
            && let Some(info) = manifest.as_mut()
        {
            Rc::make_mut(info)["refusedRights"] = json!(refused);
        }
        #[cfg(feature = "host")]
        if direct.is_some()
            && by_version.is_none()
            && let Some(info) = manifest.as_mut()
            && let (Some(name), Some(version)) = (info["name"].as_str(), info["version"].as_str())
            && crate::rights::other_version(name, version)
        {
            Rc::make_mut(info)["otherVersion"] = json!(true);
        }
        let databases = direct.map(|d| d.databases.clone()).unwrap_or_default();
        if !databases.is_empty()
            && let Some(info) = manifest.as_mut()
        {
            Rc::make_mut(info)["databasesDelegated"] = json!(databases);
        }
        #[cfg(feature = "host")]
        let grants = direct.map(|d| d.grants.clone()).unwrap_or_default();
        #[cfg(feature = "host")]
        if grants.any()
            && let Some(info) = manifest.as_mut()
        {
            Rc::make_mut(info)["hostDelegated"] = json!(grants.names());
        }
        for (given, key) in [
            (service_access, "serviceDelegated"),
            (listen_access, "listenDelegated"),
            (write_access, "writeDelegated"),
            (edit_access, "editDelegated"),
            (handlers, "handlersDelegated"),
        ] {
            if given && let Some(info) = manifest.as_mut() {
                Rc::make_mut(info)[key] = json!(true);
            }
        }
        self.seen.insert(path.clone(), None);
        self.modules.push(Module {
            dev: self.dev,
            part_starts,
            manifest,
            project: Rc::clone(&self.project),
            local: std::ptr::eq(package, self.app) && (depth == 0 || self.library.is_none()),
            package: !std::ptr::eq(package, self.app),
            builds_sql: self.builds_sql(package, &path),
            #[cfg(feature = "lsp")]
            pinned: self.app.dependencies.values().any(|dep| {
                (dep.pin.is_some() || dep.published.is_some())
                    && dep
                        .path
                        .as_ref()
                        .is_some_and(|p| path.starts_with(self.app.root.join(p)))
            }),
            #[cfg(feature = "lsp")]
            parts: contracts.clone(),
            #[cfg(feature = "lsp")]
            listed: Vec::new(),
            #[cfg(feature = "host")]
            service_access,
            #[cfg(feature = "host")]
            listen_access,
            #[cfg(feature = "host")]
            write_access,
            #[cfg(feature = "host")]
            edit_access,
            #[cfg(feature = "host")]
            handlers,
            #[cfg(feature = "host")]
            chosen: direct.is_some(),
            #[cfg(feature = "host")]
            grants,
            path: path.clone(),
            source: source.into(),
            imports: BTreeMap::new(),
            named: BTreeMap::new(),
            members,
            #[cfg(feature = "host")]
            brought: vec![],
            stmts: Vec::new(),
        });
        let mut imports = BTreeMap::new();
        let mut targets = BTreeSet::new();
        for stmt in &stmts {
            if let S::Import {
                path: spec, alias, ..
            } = &stmt.kind
            {
                let written = syntax::written_path(&self.modules[id].source, stmt.start, stmt.end);
                let here = |e| at_import(e, &path, written);
                // A repeated import is the whole statement, which is removed.
                let duplicate = || {
                    let e = error(
                        "KS_DUPLICATE_IMPORT",
                        text!("Repeated import or module alias"),
                    );
                    at(e, &path, Some(stmt))
                };
                if imports.contains_key(alias) {
                    return Err(duplicate());
                }
                if syntax::money_literal(alias) {
                    // An expression would read the literal, never this alias.
                    return Err(here(error(
                        "KS_DUPLICATE",
                        text!("Reserved for a money literal"),
                    )));
                }
                // A cycle is found in the other file: say where it starts.
                let line = syntax::line_of(&self.modules[id].source, stmt.start);
                let target = self
                    .import(package, &path, spec, depth + 1)
                    .map_err(|e| cycle(here(e), &path, line))?;
                // The file system may fold more than ASCII case, so also
                // check the name the imported file has on disk.
                test_only(&path, &self.modules[target].path).map_err(here)?;
                // Application rights never reach a listed routes file's
                // callers, so a policies file cannot borrow them.
                #[cfg(feature = "host")]
                if !route_part && self.routes.contains(&target) {
                    return Err(here(error("KS_BOOTSTRAP", "Invalid bootstrap block")));
                }
                if !targets.insert(target) {
                    return Err(duplicate());
                }
                imports.insert(alias.clone(), target);
            }
        }
        self.members(id, &path, &mut stmts, &mut imports, &contracts, depth)?;
        #[cfg(feature = "host")]
        let mut block = false;
        for stmt in &stmts {
            let here = |e| at(e, &path, Some(stmt));
            match &stmt.kind {
                S::Import { .. } | S::Reexport { .. } => {}
                S::Fn(_) | S::Type(_) | S::AddOn(_) | S::Constant { .. } => {}
                S::Bind { mode, .. } if mode == "const" => {}
                // A view that is not exported is still only a function.
                S::Bind { value, .. } if views_block(value) => {}
                #[cfg(feature = "host")]
                S::Expr(e) if part && matches!(e.kind, E::Scope(..)) && !block => block = true,
                // A policy block (F16 B) only names functions, so an imported
                // module may hold it.
                #[cfg(feature = "host")]
                S::Expr(e) | S::Bind { value: e, .. } if self.opens_members(&imports, e) => {}
                _ if depth != 0 => {
                    return Err(here(error(
                        "KS_MODULE_BODY",
                        text!(
                            "Imported modules may only declare functions, types, constants and imports"
                        ),
                    )));
                }
                _ => {}
            }
        }
        #[cfg(feature = "host")]
        if depth == 0 {
            self.app_parts(package, id, &path, &mut stmts, &mut imports, &mut targets)?;
            // A library's test never loads the folders of the project around it.
            if self.library.is_none() {
                self.folder_parts(package, &path, &mut imports, &mut targets)?;
            }
        }
        self.modules[id].stmts = stmts;
        self.modules[id].imports = imports;
        self.seen.insert(path, Some(id));
        Ok(id)
    }

    /// Whether `e` is a block of a library with a `member` hook (F16 B).
    #[cfg(feature = "host")]
    fn opens_members(&self, imports: &BTreeMap<String, usize>, e: &syntax::Expr) -> bool {
        matches!(&e.kind, E::Scope(t, args, _) if matches!(&t.kind, E::Name(n)
            if imports.get(n).is_some_and(|&owner| member_hook(&self.modules[owner].stmts)))
            && args.first().and_then(syntax::Arg::implicit_name).is_some_and(|n| n.starts_with(|c: char| c.is_ascii_uppercase())))
    }

    /// F23 (`host` builds): a library's `folders` name folders of the
    /// application. Each `.kscript` file of such a folder joins the program as
    /// a hidden import `#folder:<name>:<i>`, so a job, queue or mail file
    /// registers without a listing. The library chooses the name; the
    /// application's `paths` may move the folder. Rules: compile time, sorted
    /// by file name, inside the project root, symlinks ignored, a missing
    /// default folder is fine and a missing configured one is `KS_FOLDER`.
    #[cfg(feature = "host")]
    fn folder_parts(
        &mut self,
        package: &Package,
        path: &Path,
        imports: &mut BTreeMap<String, usize>,
        targets: &mut BTreeSet<usize>,
    ) -> Result<()> {
        let bad = |m: &str| error("KS_FOLDER", m);
        let mut folders: Vec<String> = self
            .packages
            .iter()
            .filter(|(n, _)| package.dependencies.contains_key(*n))
            .flat_map(|(_, p)| p.folders.iter().cloned())
            .collect();
        crate::maps::sort(&mut folders);
        folders.dedup();
        let mut names: BTreeMap<&str, &str> = BTreeMap::new();
        for folder in &folders {
            let name = folder_name(folder);
            if names.insert(name, folder).is_some() {
                return Err(bad(&format!(
                    "Two libraries look for {name} in different folders"
                )));
            }
        }
        // Another program of the project need not use every folder.
        let main = self.project.main();
        let other = main.is_some_and(|main| package.root.join(main) != path);
        if let Some(extra) = package
            .paths
            .keys()
            .find(|k| !other && !names.contains_key(k.as_str()))
        {
            return Err(bad(&format!(
                "paths names a folder that no imported library declares: {extra}"
            )));
        }
        let root = package
            .root
            .canonicalize()
            .map_err(|_| bad("Unreadable project root"))?;
        for (name, folder) in names {
            let configured = package.paths.get(name);
            let dir = configured.map_or(folder, String::as_str);
            let full = package.root.join(dir);
            let found = full
                .symlink_metadata()
                .ok()
                .filter(|m| m.is_dir() && !m.file_type().is_symlink());
            let Some(_) = found else {
                if configured.is_some() {
                    return Err(bad(
                        "A configured folder is missing or not a plain directory",
                    ));
                }
                continue;
            };
            let real = full.canonicalize().map_err(|_| bad("Unreadable folder"))?;
            if !real.starts_with(&root) {
                return Err(bad("A folder must stay inside the project"));
            }
            let mut files: Vec<String> = vec![];
            for (seen, entry) in fs::read_dir(&real)
                .map_err(|_| bad("Unreadable folder"))?
                .enumerate()
            {
                if seen >= 4096 || files.len() > 256 {
                    return Err(bad("A folder holds too many entries"));
                }
                let entry = entry.map_err(|_| bad("Unreadable folder"))?;
                let kind = entry.file_type().map_err(|_| bad("Unreadable folder"))?;
                let Some(file) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if kind.is_file()
                    && full.join(&file) != path
                    && file.ends_with(".kscript")
                    && !file.ends_with(".test.kscript")
                    && local_path(&file)
                {
                    files.push(file);
                }
            }
            crate::maps::sort(&mut files);
            if files.len() > 256 {
                return Err(bad("A folder holds at most 256 files"));
            }
            for (i, file) in files.iter().enumerate() {
                let spec = format!("./{dir}/{file}");
                // A folder file may hold one top-level block, like a routes file.
                self.part = true;
                let target = self.import(package, &package.root.join(MANIFEST), &spec, 1);
                self.part = false;
                let target = target?;
                test_only(path, &self.modules[target].path)?;
                // The same file under another spelling is still one file.
                let real = self.modules[target].path.canonicalize().ok();
                let again = imports.values().any(|&m| {
                    m != target
                        && real.is_some()
                        && self.modules[m].path.canonicalize().ok() == real
                });
                if !again && targets.insert(target) {
                    imports.insert(format!("#folder:{name}:{i}"), target);
                }
            }
        }
        Ok(())
    }

    /// F17 (`host` builds, which can serve): the files an entry's
    /// `bootstrap { … }` block lists join the program
    /// as hidden imports `#app0`, `#use1`, … in order. Paths are literal and
    /// resolve like `./` imports, so they stay inside the project. The block
    /// is rewritten into one `#routes { … }` block whose children compile in
    /// each file's own module (`#module`); a `prefix:` or guard label wraps
    /// the file in a `group` whose arguments compile in the entry. A guard
    /// therefore covers its own file's routes only.
    #[cfg(feature = "host")]
    fn app_parts(
        &mut self,
        package: &Package,
        id: usize,
        path: &Path,
        stmts: &mut Vec<Stmt>,
        imports: &mut BTreeMap<String, usize>,
        targets: &mut BTreeSet<usize>,
    ) -> Result<()> {
        let is_app = |s: &Stmt| {
            matches!(&s.kind, S::Expr(e) if matches!(&e.kind, E::Scope(t, ..)
                if matches!(&t.kind, E::Name(n) if n == "bootstrap")))
                && !imports.contains_key("bootstrap")
        };
        let Some(pos) = stmts.iter().position(is_app) else {
            return Ok(());
        };
        let bad = || error("KS_BOOTSTRAP", "Invalid bootstrap block");
        if let Some(second) = stmts[pos + 1..].iter().find(|s| is_app(s)) {
            return Err(at(bad(), path, Some(second)));
        }
        let (start, end) = (stmts[pos].start, stmts[pos].end);
        let S::Expr(syntax::Expr {
            kind: E::Scope(_, args, children),
            ..
        }) = &mut stmts[pos].kind
        else {
            unreachable!()
        };
        // `after:` sees every answer. A guard covers every route.
        let (mut after, mut guards) = (vec![], vec![]);
        for arg in std::mem::take(args) {
            match arg.label.as_deref() {
                Some("after") => after.push(arg),
                None | Some("prefix") => return Err(at_span(bad(), path, Some((start, end)))),
                Some(_) => guards.push(arg),
            }
        }
        let children = std::mem::take(children);
        let mut library = None;
        let mut joined = vec![];
        // Listed policies are visible to every listed routes file, so
        // `->can(update)` finds them without an import.
        let mut policies = vec![];
        for (i, child) in children.iter().enumerate() {
            // Errors about one listing point at it.
            let span = (child.start, child.end);
            let here = |e| at_span(e, path, Some(span));
            let spec = match child.args.first().map(|a| (&a.label, &a.value.kind)) {
                Some((None, E::Str(s))) if child.children.is_none() && child.body.is_none() => s,
                _ => return Err(here(bad())),
            };
            // F23: any other child is a folder a loaded library declares. The
            // file registers like a folder file; the library gives it meaning.
            let routes = match child.name.as_str() {
                "routes" => true,
                "policies" => false,
                name if child.args.len() == 1
                    && self.packages.iter().any(|(n, p)| {
                        package.dependencies.contains_key(n)
                            && p.folders.iter().any(|f| folder_name(f) == name)
                    }) =>
                {
                    let relative = if spec.starts_with("./") {
                        spec.clone()
                    } else {
                        format!("./{spec}")
                    };
                    self.part = true;
                    let target = self.import(package, path, &relative, 1);
                    self.part = false;
                    let target = target.map_err(here)?;
                    test_only(path, &self.modules[target].path).map_err(here)?;
                    if !targets.insert(target) {
                        return Err(here(error("KS_DUPLICATE_IMPORT", "A file is listed twice")));
                    }
                    imports.insert(format!("#listed:{name}:{i}"), target);
                    continue;
                }
                _ => return Err(here(bad())),
            };
            let relative = if spec.starts_with("./") {
                spec.clone()
            } else {
                format!("./{spec}")
            };
            self.part = routes;
            self.route_part = routes;
            let target = self.import(package, path, &relative, 1);
            self.part = false;
            let target = target.map_err(here)?;
            test_only(path, &self.modules[target].path).map_err(here)?;
            if !targets.insert(target) {
                return Err(here(error("KS_DUPLICATE_IMPORT", "A file is listed twice")));
            }
            let alias = syntax::app_alias(&child.name, i);
            #[cfg(feature = "lsp")]
            self.modules[id].listed.push((spec.clone(), alias.clone()));
            imports.insert(alias, target);
            if !routes {
                if child.args.len() > 1 {
                    return Err(here(bad()));
                }
                policies.push((syntax::app_alias(&child.name, i), target));
                continue;
            }
            self.routes.insert(target);
            // The file's one block: its children move into the entry's block.
            let module = &mut self.modules[target];
            let block = module.stmts.iter().position(|s| {
                matches!(&s.kind, S::Expr(e) if matches!(&e.kind, E::Scope(t, a, _)
                    if a.is_empty() && matches!(&t.kind, E::Name(n) if module.imports.contains_key(n))))
            });
            let Some(S::Expr(syntax::Expr {
                kind: E::Scope(t, _, kids),
                ..
            })) = block.map(|b| module.stmts.remove(b).kind)
            else {
                return Err(here(bad()));
            };
            let E::Name(name) = &t.kind else {
                unreachable!()
            };
            let lib = module.imports[name];
            if *library.get_or_insert(lib) != lib {
                return Err(here(bad()));
            }
            // A prefix or guards wrap the file in `group(prefix, guards…)`,
            // whose own arguments are entry expressions.
            let mut args = child.args.clone();
            args[0].value.kind = E::Str(String::new());
            if let Some(i) = args
                .iter()
                .position(|a| a.label.as_deref() == Some("prefix"))
            {
                match args.remove(i).value.kind {
                    E::Str(p) if p.starts_with('/') => args[0].value.kind = E::Str(p),
                    _ => return Err(here(bad())),
                }
            }
            let mut inner = syntax::module_child(target, kids, span);
            if args.len() > 1 || matches!(&args[0].value.kind, E::Str(p) if !p.is_empty()) {
                let mut group = syntax::module_child(id, vec![inner], span);
                group.name = "group".into();
                group.args = args;
                inner = syntax::module_child(id, vec![group], span);
            }
            joined.push(inner);
        }
        for &route in &self.routes {
            for (alias, target) in &policies {
                self.modules[route].imports.insert(alias.clone(), *target);
            }
        }
        let Some(lib) = library else {
            stmts.remove(pos);
            return Ok(());
        };
        imports.insert("#routes".into(), lib);
        if !guards.is_empty() {
            let mut group = syntax::module_child(id, joined, (start, end));
            group.name = "group".into();
            group.args[0].value.kind = E::Str("/".into());
            group.args.extend(guards);
            joined = vec![syntax::module_child(id, vec![group], (start, end))];
        }
        let at = |kind| syntax::Expr { kind, start, end };
        stmts[pos].kind = S::Expr(at(E::Scope(
            Box::new(at(E::Name("#routes".into()))),
            after,
            joined,
        )));
        Ok(())
    }
}

#[cfg(feature = "host")]
pub(crate) fn selected_pin(root: &Path, name: &str) -> Result<bool> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let Some(dep) = app.dependencies.get(name) else {
        return Ok(false);
    };
    Ok(dep.pin.is_some() && dep.path.is_some() && dep.labels.is_disjoint(&app.selection(false)?))
}

#[cfg(feature = "host")]
pub(crate) fn depends(root: &Path, name: &str) -> Result<bool> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    Ok(app.dependencies.contains_key(name))
}

#[cfg(feature = "host")]
pub(crate) fn app_main(root: &Path) -> Result<Option<PathBuf>> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    Ok((!app.entry.as_os_str().is_empty()).then_some(app.entry))
}

pub fn load(path: &Path, dev: bool) -> Result<Vec<Module>> {
    load_with(path, None, dev)
}

/// The package whose files the program at `path` may import, and the library
/// it is a test of, if any.
fn application(path: &Path) -> Result<(Rc<Package>, Option<PathBuf>)> {
    let input = || error("KS_INPUT", text!("Cannot read source file"));
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let dir = dir.canonicalize().map_err(|_| input())?;
    let entry = spelled(dir.join(path.file_name().ok_or_else(input)?));
    entry.symlink_metadata().map_err(|_| input())?;
    let (app, library) = program_package(dir, entry)?;
    Ok((Rc::new(app), library))
}

pub fn load_with(path: &Path, partial: Option<Vec<Stmt>>, dev: bool) -> Result<Vec<Module>> {
    load_without(path, partial, dev, None)
}

/// `load`, without what the mistakes so far spoil.
pub(crate) fn load_without(
    path: &Path,
    partial: Option<Vec<Stmt>>,
    dev: bool,
    mistakes: Option<&mut Mistakes>,
) -> Result<Vec<Module>> {
    let (app, library) = application(path)?;
    let mut graph = Graph::new(&app, app.selection(false)?, dev, partial);
    graph.mistakes = mistakes;
    graph.within(library);
    graph.visit(&app, app.entry.clone(), 0)?;
    #[cfg(feature = "host")]
    graph.find_blocks()?;
    link_factories(&mut graph.modules)?;
    #[cfg(feature = "host")]
    session_policy(&graph.modules)?;
    Ok(graph.modules)
}

/// The file as its folder spells it. A file system that folds case opens it
/// under any other spelling too, and a lock lists a program once. A link is
/// left alone: it is refused later.
fn spelled(typed: PathBuf) -> PathBuf {
    let link = typed.symlink_metadata().is_ok_and(|meta| meta.is_symlink());
    let real = (!link).then(|| typed.canonicalize().ok()).flatten();
    let real = real.as_deref().and_then(Path::file_name);
    match (real, typed.file_name()) {
        // Another name of the same file is not another spelling.
        (Some(real), Some(name)) if real != name && real.eq_ignore_ascii_case(name) => {
            typed.with_file_name(real)
        }
        _ => typed,
    }
}

/// The file that an example is taken for: a test beside its source.
#[cfg(any(feature = "testing", feature = "mcp"))]
pub(crate) const EXAMPLE: &str = ".example.test.kscript";

/// Loads source that has no file as the entry of an application, or without
/// source the entry that is there.
#[cfg(feature = "ide")]
fn probe(app: &Rc<Package>, omit: Labels, source: Option<String>) -> Result<Vec<Module>> {
    let mut graph = Graph::new(app, omit, true, None);
    let file = source.is_none();
    graph.text = source;
    graph.visit(app, app.entry.clone(), 0)?;
    #[cfg(feature = "host")]
    if file {
        graph.find_blocks()?;
    }
    link_factories(&mut graph.modules)?;
    Ok(graph.modules)
}

/// Load source that has no file as a test module beside `sibling`, so that
/// relative and package imports resolve as they do for a consumer. Nothing
/// is written to disk.
#[cfg(feature = "testing")]
pub(crate) fn load_beside(sibling: &Path, source: &str) -> Result<Vec<Module>> {
    let dir = sibling
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    load_text(dir, EXAMPLE, source)
}

/// Loads source as if it were the file `name` in `dir`. It is never written.
#[cfg(any(feature = "testing", feature = "mcp"))]
pub(crate) fn load_text(dir: &Path, name: &str, source: &str) -> Result<Vec<Module>> {
    let input = || error("KS_INPUT", text!("Cannot read source file"));
    if source.len() as u64 > MAX_BYTES {
        return Err(error("KS_MODULE_LIMIT", text!("Module exceeds size limit")));
    }
    let dir = dir.canonicalize().map_err(|_| input())?;
    let entry = dir.join(name);
    let stmts =
        syntax::parse_source(source, is_test_source(&entry)).map_err(|e| at(e, &entry, None))?;
    let (app, library) = program_package(dir, entry)?;
    let omit = app.selection(false)?;
    let app = Rc::new(app);
    let mut graph = Graph::new(&app, omit, true, Some(stmts));
    graph.within(library);
    graph.text = Some(source.to_owned());
    graph.visit(&app, app.entry.clone(), 0)?;
    #[cfg(feature = "host")]
    graph.find_blocks()?;
    link_factories(&mut graph.modules)?;
    Ok(graph.modules)
}

/// How far above a file its project may be.
const PROJECT_DEPTH: usize = 8;

/// The nearest folder with a kscript.json, from `dir` up. A folder above
/// that cannot be read holds no project of this file.
pub(crate) fn project_root(dir: &Path) -> Result<Option<&Path>> {
    if has_manifest(dir)? {
        return Ok(Some(dir));
    }
    Ok(dir
        .ancestors()
        .skip(1)
        .take(PROJECT_DEPTH)
        .find(|d| has_manifest(d).unwrap_or(false)))
}

#[cfg(feature = "testing")]
/// Whether a program belongs to the project at `root`, without loading it.
/// The folder of the program has to be there.
pub(crate) fn in_project(root: &Path, program: &Path) -> Result<bool> {
    let dir = program.parent().ok_or_else(denied)?;
    let dir = dir.canonicalize().map_err(|_| denied())?;
    let near = project_root(&dir)?.unwrap_or(&dir);
    if library_manifest(near).is_none() {
        return Ok(near == root);
    }
    let program = dir.join(program.file_name().ok_or_else(denied)?);
    Ok(program_package(dir, program)?.0.root == root)
}

/// The manifest of `root` when it is a library's. `Package::load` reports
/// one that cannot be read.
fn library_manifest(root: &Path) -> Option<Value> {
    let text = read(&root.join(MANIFEST), &mut (64 * 1024)).ok()?;
    serde_json::from_str::<Value>(&text)
        .ok()
        .filter(|manifest| manifest["kind"] == "library")
}

/// The package whose files and dependencies a program may import, and the
/// library it is a test of, if any.
fn program_package(dir: PathBuf, entry: PathBuf) -> Result<(Package, Option<PathBuf>)> {
    let root = project_root(&dir)?.unwrap_or(&dir);
    let Some(manifest) = library_manifest(root) else {
        return Ok((Package::load(root.to_owned(), None, entry)?, None));
    };
    if !is_test_source(&entry) {
        // A library is not an application, so its folder is not a project
        // to any other file in it.
        return Ok((Package::load(dir, None, entry)?, None));
    }
    let root = root.to_owned();
    let app = match library_environment(&root, &manifest, &entry)? {
        Some(app) => app,
        // Nothing uses the library. Only its own files are in reach.
        None => {
            let name = manifest["name"].as_str().ok_or_else(manifest_error)?;
            let mut app = Package::load(root.clone(), Some(name), PathBuf::new())?;
            app.name = None;
            app.entry = entry;
            app.parts.clear();
            app
        }
    };
    Ok((app, Some(root)))
}

/// A library's own tests and examples import what its source imports. A
/// library cannot choose its shared dependencies, so they come from the
/// nearest enclosing project that declares them. Only the libraries this
/// package declares, and what those declare in turn, are visible. Nothing
/// else in that project is.
fn library_environment(owner: &Path, manifest: &Value, entry: &Path) -> Result<Option<Package>> {
    const LIMIT: usize = 64;
    let Some(project) = library_project(owner)? else {
        return Ok(None);
    };
    let declared = |value: &Value| -> Vec<String> {
        value["dependencies"]
            .as_object()
            .map(|d| d.keys().cloned().collect())
            .unwrap_or_default()
    };
    let mut allowed = distinct(declared(manifest));
    if allowed.len() >= LIMIT {
        return Err(error(
            "KS_MODULE_LIMIT",
            text!("Too many example dependencies"),
        ));
    }
    let own = manifest["name"].as_str().map(str::to_owned);
    allowed.extend(own.clone());
    let mut app = Package::load(project, None, entry.to_owned())?;
    // The project must list this very package. Otherwise it is not the
    // environment of this package.
    let listed = own
        .as_deref()
        .and_then(|id| app.dependencies.get(id))
        .and_then(|d| d.path.as_deref())
        .and_then(|path| resolve_path(&app, &app.root, path, true).ok());
    if listed.as_deref() != Some(owner) {
        return Ok(None);
    }
    let mut work: Vec<String> = allowed.iter().cloned().collect();
    while let Some(id) = work.pop() {
        let Some(path) = app.dependencies.get(&id).and_then(|d| d.path.as_deref()) else {
            continue;
        };
        let root = resolve_path(&app, &app.root, path, true)?;
        let library = Package::load(root, Some(&id), PathBuf::new())?;
        for next in library.dependencies.keys() {
            if allowed.len() >= LIMIT {
                return Err(error(
                    "KS_MODULE_LIMIT",
                    text!("Too many example dependencies"),
                ));
            }
            if allowed.insert(next.clone()) {
                work.push(next.clone());
            }
        }
    }
    app.dependencies.retain(|id, _| allowed.contains(id));
    Ok(Some(app))
}

/// The nearest project above a library. Another library is not one.
fn library_project(owner: &Path) -> Result<Option<PathBuf>> {
    let Some(above) = owner.parent() else {
        return Ok(None);
    };
    let project = project_root(above)?;
    Ok(project
        .filter(|root| library_manifest(root).is_none())
        .map(Path::to_owned))
}

/// The folders that the manifest of `root` declares packages in. Their tests
/// are theirs, so discovery in the project leaves them out.
#[cfg(feature = "testing")]
pub(crate) fn package_folders(root: &Path) -> Vec<PathBuf> {
    let manifest = read(&root.join(MANIFEST), &mut (64 * 1024))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_default();
    ["dependencies", "devDependencies"]
        .iter()
        .filter_map(|field| manifest[field].as_object())
        .flat_map(|all| {
            all.iter()
                .filter_map(|(id, dep)| match dep["path"].as_str() {
                    Some(path) => Some(root.join(path)),
                    None => dep.get("sha256").map(|_| root.join(publisher::folder(id))),
                })
        })
        // Under the name it has on disk, as the walk finds it.
        .map(|path| path.canonicalize().unwrap_or(path))
        .collect()
}

/// The name a consumer imports `file` by, when it is the main export of a
/// library its enclosing project declares. The example then runs against the
/// package as a consumer loads it, parts included.
#[cfg(feature = "testing")]
pub(crate) fn example_import(file: &Path) -> Option<String> {
    let dir = file.parent().filter(|p| !p.as_os_str().is_empty())?;
    let dir = dir.canonicalize().ok()?;
    let owner = project_root(&dir).ok()??;
    let manifest = library_manifest(owner)?;
    let id = manifest["name"].as_str()?;
    let main = manifest["exports"]["."].as_str()?;
    let file = dir.join(file.file_name()?);
    if owner.join(main) != file {
        return None;
    }
    let app = Package::load(library_project(owner).ok()??, None, PathBuf::new()).ok()?;
    let path = app.dependencies.get(id)?.path.as_deref()?;
    (resolve_path(&app, &app.root, path, true).ok()? == owner).then(|| id.to_owned())
}

/// An exported named block is a zero-argument factory. Use the same qualified
/// result as an explicit function returning the imported builder's interface.
pub(crate) fn link_factories(graph: &mut [Module]) -> Result<()> {
    #[cfg(feature = "host")]
    blocks::none(graph);
    link_builders(graph)?;
    index::link(graph)?;
    route_table::link(graph)?;
    link_block_types(graph);
    link_views(graph)?;
    #[cfg(feature = "host")]
    link_policies(graph)?;
    reject_stray_views(graph)?;
    let results: Vec<_> = graph
        .iter()
        .map(|module| {
            module.stmts.iter().find_map(|stmt| match &stmt.kind {
                S::Fn(f) if f.export && f.name == "block" => f.result.clone(),
                _ => None,
            })
        })
        .collect();
    let mut budget = MAX_BYTES as usize;
    for module in &mut *graph {
        for stmt in &mut module.stmts {
            let S::Fn(f) = &mut stmt.kind else { continue };
            if (f.export || f.result.as_deref() == Some(MODEL_FACTORY))
                && let [
                    Stmt {
                        kind: S::Return(Some(value)),
                        ..
                    },
                ] = f.body.as_slice()
                && let syntax::E::Scope(target, args, _) = &value.kind
                && args.first().and_then(syntax::Arg::implicit_name).is_some()
                && let syntax::E::Name(alias) = &target.kind
                && let Some(&owner) = module.imports.get(alias)
                && let Some(result) = &results[owner]
            {
                budget = budget
                    .checked_sub(alias.len() + result.len() + 1)
                    .ok_or_else(|| {
                        error(
                            "KS_MODULE_LIMIT",
                            text!("Expanded block signatures exceed size limit"),
                        )
                    })?;
                f.result = Some(format!("{alias}.{result}"));
            }
        }
    }
    // Last, so that generated types can be listed and lowered code binds.
    named::bind(graph)?;
    defaults::hoist(graph)?;
    #[cfg(all(feature = "host", feature = "ide"))]
    at_once::link(graph);
    crate::compiler::link_marks(graph);
    Ok(())
}

/// A top-level `alias Book(...) { id: int }` whose library has a typed
/// `field` hook also declares `interface Book` and `enum Book.Field` in its
/// module. Only names and type spellings are copied. The compiler checks
/// the types and the library never sees them as code.
fn link_block_types(graph: &mut [Module]) {
    let typed: Vec<bool> = graph
        .iter()
        .map(|m| {
            m.stmts
                .iter()
                .any(|s| matches!(&s.kind, S::Fn(f) if f.typed_field()))
        })
        .collect();
    let ids: Vec<_> = graph.iter().map(|m| id_types(&m.stmts)).collect();
    let targets = relation_targets(graph);
    // Exported zero-argument block factories: `export q Reading(...) {}`.
    let factories: Vec<Vec<String>> = graph.iter().map(block_factories).collect();
    for (index, module) in graph.iter_mut().enumerate() {
        let imports = module.imports.clone();
        // Listed names bind after this pass, so read the import itself.
        let listed = KEY_TYPES.map(|word| {
            module.stmts.iter().find_map(|stmt| match &stmt.kind {
                S::Import { alias, names, .. } if names.iter().any(|n| n.0 == word) => {
                    Some(alias.clone())
                }
                _ => None,
            })
        });
        let typed = |alias: &str| imports.get(alias).is_some_and(|&owner| typed[owner]);
        let id = |alias: &str, word: &str| {
            let at = KEY_TYPES.iter().position(|known| *known == word)?;
            let decl = ids[*imports.get(alias)?][at].as_ref()?;
            Some((decl, listed[at].as_deref() == Some(alias)))
        };
        let refs = BlockRefs::new(&module.stmts, &imports, &factories);
        // An exported block is a function: it rebuilds what it references.
        for stmt in &mut module.stmts {
            if let S::Fn(f) = &mut stmt.kind
                && f.export
                && f.params.is_empty()
                && let [
                    Stmt {
                        kind: S::Return(Some(value)),
                        ..
                    },
                ] = f.body.as_mut_slice()
            {
                refs.function(value, &typed, 0);
            }
        }
        let mut at = 0;
        while at < module.stmts.len() {
            at += 1;
            let Some(mut declared) = block_type(&module.stmts[at - 1], &typed, &id) else {
                continue;
            };
            // A header list's enum remembers the module each block came from.
            let source = module.stmts[at - 1].clone();
            for stmt in &mut declared {
                if let S::Type(decl) = &mut stmt.kind {
                    header_origins(&source, decl, index, &imports);
                }
            }
            declared.extend(plain_factory(&source, &targets));
            // The private factory is a function too.
            for stmt in &mut declared {
                if let S::Fn(f) = &mut stmt.kind
                    && let [
                        Stmt {
                            kind: S::Return(Some(value)),
                            ..
                        },
                    ] = f.body.as_mut_slice()
                {
                    refs.function(value, &typed, 0);
                }
            }
            // Insert after the block so diagnostics keep the file of its part.
            let count = declared.len();
            for stmt in declared.into_iter().rev() {
                module.stmts.insert(at, stmt);
            }
            for (first, _) in &mut module.part_starts {
                if *first >= at {
                    *first += count;
                }
            }
            at += count;
        }
        // Script level: bind each imported block once, before its first use.
        let mut seen = vec![];
        let mut at = 0;
        while at < module.stmts.len() {
            let mut hidden = vec![];
            let stmt = &mut module.stmts[at];
            if let S::Bind { mode, value, .. } = &mut stmt.kind
                && mode == "let"
                && names_blocks(value, &imports)
            {
                refs.script(value, &mut seen, &mut hidden);
            } else if let S::Expr(value) = &mut stmt.kind
                && names_blocks(value, &imports)
            {
                refs.script(value, &mut seen, &mut hidden);
            }
            let (start, end) = (module.stmts[at].start, module.stmts[at].end);
            for (name, value) in hidden {
                module.stmts.insert(
                    at,
                    Stmt {
                        kind: S::Bind {
                            mode: "let".into(),
                            name,
                            ty: None,
                            value,
                        },
                        start,
                        end,
                    },
                );
                for (first, _) in &mut module.part_starts {
                    if *first > at {
                        *first += 1;
                    }
                }
                at += 1;
            }
            at += 1;
        }
    }
}

/// The names a declared field gives a generic type, as in `HasMany<Post>`.
/// A model of that name may be the other side of a relation.
fn relation_targets(graph: &[Module]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut add = |ty: &str| {
        // A map of models names no relation, as a list of them does not.
        let ty = crate::refinement::innermost(ty);
        if let Some((_, args)) = ty.split_once('<') {
            for word in args.split(['<', '>', ',', '?', '[', ']']) {
                let name = word.trim().rsplit('.').next().unwrap_or_default();
                if !name.is_empty() {
                    found.insert(name.to_owned());
                }
            }
        }
    };
    for stmt in graph.iter().flat_map(|m| &m.stmts) {
        if let S::Type(decl) = &stmt.kind {
            decl.members.iter().for_each(|(_, ty)| add(ty));
        } else if let Some((_, _, value)) = named_block(stmt)
            && let syntax::E::Scope(_, _, children) = &value.kind
        {
            for (_, ty) in children.iter().filter_map(|c| c.property.as_ref()) {
                add(ty);
            }
            // `(through: PostTag)` names a link model.
            let options = children.iter().flat_map(|c| &c.modifiers);
            for arg in options.flat_map(|m| &m.args) {
                if let syntax::E::Name(name) | syntax::E::Property(_, name, ..) = &arg.value.kind {
                    add(&format!("<{name}>"));
                }
            }
        }
    }
    found
}

/// `Post.@plain`: a function building the model for a model that names it. Its
/// own relations name no further model, so two models can name each other.
fn plain_factory(stmt: &Stmt, targets: &BTreeSet<String>) -> Option<Stmt> {
    let (export, name, value) = named_block(stmt)?;
    targets.contains(name).then(|| Stmt {
        start: value.start,
        end: value.end,
        kind: S::Fn(syntax::Function {
            builder: None,
            generic: None,
            name: format!("{name}{}", crate::compiler::PLAIN),
            export,
            params: vec![],
            result: Some(MODEL_FACTORY.into()),
            body: vec![Stmt {
                start: value.start,
                end: value.end,
                kind: S::Return(Some(value.clone())),
            }],
        }),
    })
}

/// A script-level expression whose arguments may name imported blocks: a
/// named block, or an anonymous one such as `worker(queue: q.Reading) { }`,
/// which parses as a call of the library's `block`.
pub(crate) fn names_blocks(value: &syntax::Expr, imports: &BTreeMap<String, usize>) -> bool {
    use syntax::E;
    // A view's header names types, never blocks.
    if views_block(value) {
        return false;
    }
    match &value.kind {
        E::Scope(target, ..) => matches!(target.kind, E::Name(_)),
        E::Call(target, _) => matches!(&target.kind, E::Property(library, member, ..)
            if member == "block"
                && matches!(&library.kind, E::Name(alias) if imports.contains_key(alias))),
        _ => false,
    }
}

/// The header arguments that may name a block: all but an unlabelled first
/// one, which is the block's own name or a positional value.
fn header(args: &mut [syntax::Arg]) -> &mut [syntax::Arg] {
    let skip = usize::from(args.first().is_some_and(|a| a.label.is_none()));
    &mut args[skip..]
}

/// The exported functions of a module that build one named block.
fn block_factories(module: &Module) -> Vec<String> {
    module
        .stmts
        .iter()
        .filter_map(|stmt| match &stmt.kind {
            S::Fn(f) if f.export && f.params.is_empty() => match f.body.as_slice() {
                [
                    Stmt {
                        kind: S::Return(Some(value)),
                        ..
                    },
                ] if matches!(&value.kind, syntax::E::Scope(_, args, _)
                    if args.first().and_then(syntax::Arg::implicit_name) == Some(&f.name)) =>
                {
                    Some(f.name.clone())
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// A typed block header may name another block: `job Plan(queue: Reading)`.
/// A function cannot see script-level bindings, so a block's private factory
/// (and an exported block, which is a function) rebuilds the block it names:
/// a bare name that binds a block in this module becomes that block, and
/// `alias.Name` of an exported block factory becomes a call. At the script
/// level the binding is used as written, and `alias.Name` is bound once per
/// module to a hidden value that every reference shares, so a referenced
/// block is evaluated once there. A name that is not a block is left alone
/// and fails as before (`KS_NAME`, `KS_TYPE`).
struct BlockRefs<'a> {
    blocks: Vec<(String, syntax::Expr)>,
    imports: &'a BTreeMap<String, usize>,
    factories: &'a [Vec<String>],
}

impl BlockRefs<'_> {
    fn new<'a>(
        stmts: &[Stmt],
        imports: &'a BTreeMap<String, usize>,
        factories: &'a [Vec<String>],
    ) -> BlockRefs<'a> {
        use syntax::E;
        let blocks = stmts
            .iter()
            .filter_map(|stmt| match &stmt.kind {
                S::Fn(f) if f.export && f.params.is_empty() => match f.body.as_slice() {
                    [
                        Stmt {
                            kind: S::Return(Some(value)),
                            ..
                        },
                    ] if matches!(&value.kind, E::Scope(_, args, _)
                        if args.first().and_then(syntax::Arg::implicit_name) == Some(&f.name)) =>
                    {
                        Some((f.name.clone(), value.clone()))
                    }
                    _ => None,
                },
                S::Bind {
                    mode, name, value, ..
                } if mode == "let"
                    && matches!(&value.kind, E::Scope(_, args, _)
                        if args.first().and_then(syntax::Arg::implicit_name) == Some(name)) =>
                {
                    Some((name.clone(), value.clone()))
                }
                _ => None,
            })
            .collect();
        BlockRefs {
            blocks,
            imports,
            factories,
        }
    }

    /// The imported block factory an expression names, as `alias.Name`.
    fn imported(&self, value: &syntax::Expr) -> Option<String> {
        let syntax::E::Property(target, member, false, _) = &value.kind else {
            return None;
        };
        let syntax::E::Name(alias) = &target.kind else {
            return None;
        };
        let owner = self.imports.get(alias)?;
        self.factories[*owner]
            .contains(member)
            .then(|| format!("{alias}.{member}"))
    }

    /// Inside a function: inline same-module blocks, call imported ones. A
    /// list such as `queues: [Reading, Mail]` rewrites each of its items.
    fn function(&self, value: &mut syntax::Expr, typed: &dyn Fn(&str) -> bool, depth: usize) {
        use syntax::E;
        // A view's header names types, never blocks.
        if views_block(value) {
            return;
        }
        let E::Scope(target, args, _) = &mut value.kind else {
            return;
        };
        let E::Name(alias) = &target.kind else {
            return;
        };
        let typed = typed(alias);
        let alias = alias.clone();
        for arg in header(args) {
            if let E::List(items) = &mut arg.value.kind {
                for item in items {
                    self.inline(item, &alias, typed, depth);
                }
            } else {
                self.inline(&mut arg.value, &alias, typed, depth);
            }
        }
    }

    /// Any library's block can name another of its own, such as the queue of
    /// `deadLetter: Lost`.
    fn inline(&self, slot: &mut syntax::Expr, alias: &str, typed: bool, depth: usize) {
        use syntax::E;
        let (start, end) = (slot.start, slot.end);
        if self.imported(slot).is_some() {
            slot.kind = E::Call(Box::new(slot.clone()), vec![]);
        } else if let E::Name(name) = &slot.kind
            && depth < 4
            && let Some((_, block)) = self.blocks.iter().find(|(n, _)| n == name)
            && (typed
                || matches!(&block.kind, E::Scope(target, ..)
                    if matches!(&target.kind, E::Name(own) if own == alias)))
        {
            let mut block = block.clone();
            self.function(&mut block, &|_| true, depth + 1);
            block.start = start;
            block.end = end;
            *slot = block;
        }
    }

    /// At the script level: share one hidden value per imported block.
    fn script(
        &self,
        value: &mut syntax::Expr,
        seen: &mut Vec<String>,
        hidden: &mut Vec<(String, syntax::Expr)>,
    ) {
        use syntax::E;
        let (E::Scope(_, args, _) | E::Call(_, args)) = &mut value.kind else {
            return;
        };
        for arg in header(args) {
            if let E::List(items) = &mut arg.value.kind {
                for item in items {
                    self.share(item, seen, hidden);
                }
            } else {
                self.share(&mut arg.value, seen, hidden);
            }
        }
    }

    fn share(
        &self,
        slot: &mut syntax::Expr,
        seen: &mut Vec<String>,
        hidden: &mut Vec<(String, syntax::Expr)>,
    ) {
        use syntax::E;
        let Some(key) = self.imported(slot) else {
            return;
        };
        let name = format!("#ref:{key}");
        if !seen.contains(&key) {
            seen.push(key);
            hidden.push((
                name.clone(),
                syntax::Expr {
                    kind: E::Call(Box::new(slot.clone()), vec![]),
                    ..slot.clone()
                },
            ));
        }
        slot.kind = E::Name(name);
    }
}

/// Why the block cannot have this `before`. Its arguments are the first
/// parameters of each ability, so an ability has them under the same names and
/// types: matched by position alone, one with the two swapped would hand
/// `before` the wrong person. A method that the library names, such as
/// `allowed`, is no ability and is never asked about.
#[cfg(feature = "host")]
fn refused_before(
    library: &[String],
    children: &[syntax::Child],
    before: &syntax::Function,
) -> Option<&'static str> {
    if before.result.as_deref() != Some("bool?") {
        return Some("before returns bool?");
    }
    let mut abilities = 0;
    for other in children {
        let Some(method) = &other.method else {
            continue;
        };
        if other.name == "before" {
            continue;
        }
        if named_method(library, &other.name) {
            return Some("before is asked for abilities only. Put its rule into the other method");
        }
        abilities += 1;
        let same = |(one, two): (&syntax::Param, &syntax::Param)| {
            one.name == two.name && one.ty == two.ty && one.optional == two.optional
        };
        if method.params.len() < before.params.len()
            || !method.params.iter().zip(&before.params).all(same)
        {
            return Some(
                "Every ability begins with the parameters of before, with the same names and types",
            );
        }
    }
    (abilities == 0).then_some("before decides for abilities, and this block has none")
}

/// `let #before = Book.before(ctx)` and `if #before != null { return #before }`,
/// which stand before an ability. Neither name can be written in a source.
#[cfg(feature = "host")]
fn ask_before(block: &str, params: &[syntax::Param], child: &syntax::Child) -> [Stmt; 2] {
    let (start, end) = (child.start, child.start + child.name.len());
    let node = |kind| syntax::Expr { kind, start, end };
    let arguments = params.iter().map(|p| syntax::Arg {
        label: None,
        value: node(E::Name(p.name.clone())),
        start,
        end,
    });
    let call = E::Call(
        Box::new(node(E::Name(format!("{block}.before")))),
        arguments.collect(),
    );
    let answer = || node(E::Name("#before".into()));
    let decided = E::Binary(Box::new(answer()), "!=".into(), Box::new(node(E::Null)));
    let kept = Stmt {
        kind: S::Return(Some(answer())),
        start,
        end,
    };
    let bound = S::Bind {
        mode: "let".into(),
        name: "#before".into(),
        ty: None,
        value: node(call),
    };
    let checked = S::If(vec![(node(decided), vec![kept])], vec![]);
    [bound, checked].map(|kind| Stmt { kind, start, end })
}

/// A top-level `alias Book { fn update(ctx, book: Book): bool … }` whose
/// library has a `member(self, name)` hook is an open method set (F16 B). Each
/// method also becomes the exported module function `Book.update`, a name no
/// source can spell, which `->can(update)` and `Book.update` resolve. The
/// library receives only the member names.
/// Whether the library names `method` with a `requiredX` or `optionalX` hook.
#[cfg(feature = "host")]
fn named_method(hooks: &[String], method: &str) -> bool {
    // The same rule as the compiler's hook names: a lower camelCase method.
    let mut chars = method.chars();
    let Some(first) = chars.next().filter(char::is_ascii_lowercase) else {
        return false;
    };
    let rest = format!("{}{}", first.to_ascii_uppercase(), chars.as_str());
    ["required", "optional"]
        .iter()
        .any(|prefix| hooks.contains(&format!("{prefix}{rest}")))
}

#[cfg(feature = "host")]
fn member_hook(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| {
        matches!(&s.kind, S::Fn(f) if f.export && f.name == "member"
            && f.params.len() == 2 && f.params[0].name == "self")
    })
}

#[cfg(feature = "host")]
fn link_policies(graph: &mut [Module]) -> Result<()> {
    let open: Vec<bool> = graph.iter().map(|m| member_hook(&m.stmts)).collect();
    // A library with typed fields and members declares components (F14 B).
    let typed: Vec<bool> = graph
        .iter()
        .map(|m| {
            m.stmts
                .iter()
                .any(|s| matches!(&s.kind, S::Fn(f) if f.typed_field()))
        })
        .collect();
    // The names each library exports as functions.
    let hooks: Vec<Vec<String>> = graph
        .iter()
        .map(|m| {
            m.stmts
                .iter()
                .filter_map(|s| match &s.kind {
                    S::Fn(f) if f.export => Some(f.name.clone()),
                    _ => None,
                })
                .collect()
        })
        .collect();
    let html: Vec<bool> = graph.iter().map(|m| exports_html(&m.stmts)).collect();
    let events: Vec<Option<(String, String)>> =
        graph.iter().map(|m| live::words(&m.stmts)).collect();
    let looks: Vec<Option<LookHook>> = graph.iter().map(|m| look_hook(&m.stmts)).collect();
    for module in graph {
        let imports = &module.imports;
        let place = module.place();
        let listed = module.stmts.iter().filter_map(|s| match &s.kind {
            S::Import { names, .. } => Some(names),
            _ => None,
        });
        let listed: Vec<String> = listed.flatten().map(|(name, ..)| name.clone()).collect();
        let mut lifted = vec![];
        let mut refused = None;
        let mut unknown = None;
        let mut drawn_names = BTreeSet::new();
        let component = |alias: &str| {
            let owner = *imports.get(alias)?;
            (open[owner] && typed[owner]).then_some(hooks[owner].as_slice())
        };
        let shared = exported_components(&mut module.stmts, &mut module.part_starts, &component);
        for (at, stmt) in module.stmts.iter_mut().enumerate() {
            // A block that keeps a value cannot also share its other methods.
            if let Some((true, name, value)) = named_block(stmt)
                && let E::Scope(target, args, _) = &value.kind
                && let E::Name(alias) = &target.kind
                && args.first().and_then(syntax::Arg::implicit_name) == Some(name)
                && component(alias).is_some()
            {
                unknown = unknown.or(Some((
                    at,
                    (stmt.start, stmt.end),
                    "KS_MODULE_BODY",
                    "This block cannot be exported. Export functions that take its state",
                )));
            }
            // The block names a model, so it binds nothing of its own.
            // A block with a method the library names is a classic block and
            // keeps its binding.
            if let S::Bind {
                mode, name, value, ..
            } = &stmt.kind
                && mode == "let"
                && let E::Scope(target, args, kids) = &value.kind
                && let E::Name(alias) = &target.kind
                && args.first().and_then(syntax::Arg::implicit_name) == Some(name)
                && imports.get(alias).is_some_and(|&owner| open[owner])
                && !kids
                    .iter()
                    .any(|k| k.method.is_some() && named_method(&hooks[imports[alias]], &k.name))
            {
                stmt.kind = S::Expr(value.clone());
            }
            // A classic block keeps its binding, and its other methods and
            // `strict` still lift.
            let scope = match &stmt.kind {
                S::Expr(e) => e,
                S::Bind {
                    mode, name, value, ..
                } if mode == "let"
                    && matches!(&value.kind, E::Scope(_, a, _)
                        if a.first().and_then(syntax::Arg::implicit_name) == Some(name)) =>
                {
                    value
                }
                _ => continue,
            };
            let E::Scope(target, args, children) = &scope.kind else {
                continue;
            };
            let E::Name(alias) = &target.kind else {
                continue;
            };
            let Some(name) = args.first().and_then(syntax::Arg::implicit_name) else {
                continue;
            };
            if !name.starts_with(|c: char| c.is_ascii_uppercase())
                || !imports.get(alias).is_some_and(|&owner| open[owner])
            {
                continue;
            }
            // `policy Book(strict: true)` also lifts a marker the compiler reads.
            let function = |name: String, result: Option<&str>, body| {
                S::Fn(syntax::Function {
                    builder: None,
                    generic: None,
                    name,
                    export: true,
                    params: vec![],
                    result: result.map(Into::into),
                    body,
                })
            };
            let strict = args.iter().any(|a| {
                a.label.as_deref() == Some("strict") && matches!(a.value.kind, E::Bool(true))
            });
            if strict {
                let span = |kind| syntax::Expr {
                    kind,
                    start: stmt.start,
                    end: stmt.end,
                };
                let ret = Stmt {
                    kind: S::Return(Some(span(E::Bool(true)))),
                    start: stmt.start,
                    end: stmt.end,
                };
                lifted.push((
                    at,
                    Stmt {
                        kind: function(format!("{name}.@strict"), Some("bool"), vec![ret]),
                        start: stmt.start,
                        end: stmt.end,
                    },
                ));
            }
            let library = &hooks[imports[alias]];
            if typed[imports[alias]] {
                let methods: Vec<&syntax::Child> = children
                    .iter()
                    .filter(|c| {
                        c.method.is_some() && !c.computed && !named_method(library, &c.name)
                    })
                    .collect();
                let mut misnamed = false;
                for c in children.iter().filter(|c| c.computed) {
                    if let Some((code, message)) = computed_error(c, children) {
                        misnamed = true;
                        unknown = unknown.or(Some((at, (c.start, c.end), code, message)));
                    }
                }
                for c in children.iter().filter(|c| c.look) {
                    let library = word(imports, &c.name);
                    let hook = library.map(|(_, owner)| looks[owner].as_ref());
                    if let Some((code, message)) = look_error(c, children, hook) {
                        let span = (c.start, c.start + c.name.len());
                        unknown = unknown.or(Some((at, span, code, message)));
                    } else if let Some(m) = children.iter().find(|m| {
                        let name = &m.name;
                        // A method with a type parameter is no handler.
                        !m.look
                            && m.method.as_ref().is_none_or(|f| f.generic.is_none())
                            && (name == "this"
                                || imports.contains_key(name)
                                || listed.contains(name))
                    }) {
                        let message = "A look has this name already. Rename the member";
                        let span = (m.start, m.start + m.name.len());
                        unknown = unknown.or(Some((at, span, "KS_DUPLICATE", message)));
                    } else if let (Some((alias, _)), Some(Some(hook))) = (library, hook) {
                        let [inner, outer] = lower_look(name, c, children, &methods, alias, hook);
                        for mut f in [inner, outer] {
                            f.export = shared.contains(name) && !f.name.contains('@');
                            let (start, end) = (c.start, c.end);
                            let kind = S::Fn(f);
                            lifted.push((at, Stmt { kind, start, end }));
                        }
                    }
                }
                let fields: Vec<&str> = children
                    .iter()
                    .filter(|c| c.property.is_some())
                    .map(|c| c.name.as_str())
                    .collect();
                for m in &methods {
                    // `Patch` and `Action` are the generated type names.
                    if (matches!(m.name.as_str(), "Patch" | "Action")
                        || !m.name.starts_with(|c: char| c.is_ascii_lowercase()))
                        && unknown.is_none()
                    {
                        unknown = Some((
                            at,
                            (m.start, m.end),
                            "KS_DUPLICATE",
                            "Reserved component member",
                        ));
                    }
                    // The view library writes an action's name into the page.
                    if m.action
                        && (m.name.len() > 64 || !m.name.chars().all(|c| c.is_ascii_alphanumeric()))
                        && unknown.is_none()
                    {
                        unknown = Some((
                            at,
                            (m.start, m.end),
                            "KS_VIEW",
                            "An action has a camelCase name of at most 64 characters",
                        ));
                    }
                    if let Some(body) = m.method.as_ref().map(|f| &f.body)
                        && let Some(span) = unknown_patch_field(body, &fields)
                        && unknown.is_none()
                    {
                        unknown = Some((at, span, "KS_FIELD", "Unknown component field"));
                    }
                }
                let drawn = events[imports[alias]]
                    .as_ref()
                    .map(|(words, on)| (alias.as_str(), words.as_str(), on.as_str()));
                let mut plan = match view_plan(name, children, imports, &html, drawn, stmt.start) {
                    Ok(plan) => plan,
                    // The markup may only fail because of the name.
                    Err(_) if misnamed => None,
                    Err(rejection) => {
                        refused = refused.or(Some((at, rejection)));
                        None
                    }
                };
                if drawn.is_some()
                    && let Some(c) = children
                        .iter()
                        .find(|c| c.property.is_some() && c.name == "later")
                {
                    let message =
                        "later is the text that stands there while a part loads. Rename the field";
                    unknown = unknown.or(Some((at, (c.start, c.end), "KS_DUPLICATE", message)));
                }
                let acts = methods.iter().any(|m| m.action);
                if let Some(m) = methods.iter().find(|m| match m.name.as_str() {
                    "apply" => acts,
                    "view" | "dispatch" => plan.is_some(),
                    _ => false,
                }) && unknown.is_none()
                {
                    unknown = Some((
                        at,
                        (m.start, m.end),
                        "KS_DUPLICATE",
                        "Reserved component member",
                    ));
                }
                if let Some(live) = plan.as_mut().and_then(|plan| plan.live.as_mut()) {
                    live.place.clone_from(&place);
                    drawn_names.insert(name.to_string());
                }
                for mut declared in
                    lower_component(name, children, &methods, plan, stmt.start, stmt.end)
                {
                    share_component(&mut declared, name, shared.contains(name), &methods);
                    lifted.push((at, declared));
                }
                for c in children.iter().filter(|c| c.computed) {
                    let (start, end) = (c.start, c.end);
                    lifted.extend(lower_computed(name, c, children).map(|f| {
                        let kind = S::Fn(f);
                        (at, Stmt { kind, start, end })
                    }));
                }
                continue;
            }
            // `fn before(..): bool?` decides for every ability of the block,
            // unless it answers null.
            let before = children
                .iter()
                .find(|child| child.name == "before")
                .and_then(|child| Some((child, child.method.as_deref()?)));
            if let Some((child, f)) = before
                && unknown.is_none()
                && let Some(message) = refused_before(library, children, f)
            {
                unknown = Some((at, (child.start, child.end), "KS_SIGNATURE", message));
            }
            for child in children {
                // A method the library names stays a block method.
                if let Some(method) = &child.method
                    && !named_method(library, &child.name)
                {
                    let mut f = (**method).clone();
                    f.name = format!("{name}.{}", child.name);
                    f.export = true;
                    if let Some((_, before)) = before
                        && child.name != "before"
                        && f.params.len() >= before.params.len()
                    {
                        let asks = ask_before(name, &f.params[..before.params.len()], child);
                        let at = crate::syntax::prefix_count(&f);
                        f.body.splice(at..at, asks);
                    }
                    lifted.push((
                        at,
                        Stmt {
                            kind: S::Fn(f),
                            start: child.start,
                            end: child.end,
                        },
                    ));
                }
            }
        }
        if let Some((at, rejection)) = refused {
            return Err(at_span(
                error(rejection.code, &rejection.message),
                module.statement_file(at),
                Some(rejection.span),
            ));
        }
        // The library never learns of a computed value, a look or the markup:
        // none is stored, and no page can ask for it.
        for stmt in module.stmts.iter_mut() {
            let value = match &mut stmt.kind {
                S::Expr(e) | S::Bind { value: e, .. } => e,
                S::Fn(f) if f.result.as_deref() == Some(MODEL_FACTORY) => {
                    let [
                        Stmt {
                            kind: S::Return(Some(e)),
                            ..
                        },
                    ] = f.body.as_mut_slice()
                    else {
                        continue;
                    };
                    e
                }
                _ => continue,
            };
            if let E::Scope(target, args, children) = &mut value.kind
                && matches!(&target.kind, E::Name(alias)
                    if imports.get(alias).is_some_and(|&owner| open[owner] && typed[owner]))
            {
                // `component card` lifts nothing, so its look or its markup is
                // an error.
                let lifts = args
                    .first()
                    .and_then(syntax::Arg::implicit_name)
                    .is_some_and(|name| name.starts_with(|c: char| c.is_ascii_uppercase()));
                children.retain(|c| !(c.computed || lifts && (c.look || c.name == "#html")));
            }
        }
        if let Some((at, span, code, message)) = unknown {
            return Err(at_span(
                error(code, message),
                module.statement_file(at),
                Some(span),
            ));
        }
        // `Counter(count: 5)` draws it. The private factory keeps another
        // name, since the library's checks of the block are in it.
        for (_, stmt) in &mut lifted {
            let S::Fn(draw) = &stmt.kind else {
                continue;
            };
            if !drawn_names.contains(&draw.name) {
                continue;
            }
            let factory = module.stmts.iter_mut().find(|s| {
                matches!(&s.kind, S::Fn(f) if f.name == draw.name
                    && f.result.as_deref() == Some(MODEL_FACTORY))
            });
            if let Some(factory) = factory {
                std::mem::swap(factory, stmt);
                if let S::Fn(f) = &mut stmt.kind {
                    f.name.push_str(".@block");
                    f.export = false;
                }
            }
        }
        for (shift, (at, stmt)) in lifted.into_iter().enumerate() {
            let at = at + shift + 1;
            module.stmts.insert(at, stmt);
            for (first, _) in &mut module.part_starts {
                if *first >= at {
                    *first += 1;
                }
            }
        }
    }
    Ok(())
}

/// Whether `value` is a `view Name(…) { … }` block, which `link_views` turns
/// into a function or `reject_stray_views` refuses.
pub(crate) fn views_block(value: &syntax::Expr) -> bool {
    matches!(&value.kind, syntax::E::Scope(target, _, children)
        if matches!(&target.kind, syntax::E::Name(n) if n == "view" || n.ends_with(".view"))
            && children.iter().any(|c| c.name == "#html"))
}

/// The modules whose named blocks only declare names, as the loader finds them.
#[cfg(feature = "lsp")]
pub(crate) fn member_libraries(graph: &[Module]) -> Vec<bool> {
    #[cfg(feature = "host")]
    return graph.iter().map(|m| member_hook(&m.stmts)).collect();
    #[cfg(not(feature = "host"))]
    return vec![false; graph.len()];
}

/// Whether an imported module may hold this statement: a view, or a block of a
/// library in `open`.
#[cfg(feature = "lsp")]
pub(crate) fn declares_block(kind: &S, imports: &BTreeMap<String, usize>, open: &[bool]) -> bool {
    let (S::Expr(value) | S::Bind { value, .. }) = kind else {
        return false;
    };
    views_block(value)
        || matches!(&value.kind, syntax::E::Scope(target, args, _)
            if matches!(&target.kind, syntax::E::Name(alias)
                if imports.get(alias).is_some_and(|&owner| open[owner]))
            && args
                .first()
                .and_then(syntax::Arg::implicit_name)
                .is_some_and(|name| name.starts_with(|c: char| c.is_ascii_uppercase())))
}

/// Turn every `view` declaration into a function.
fn link_views(graph: &mut [Module]) -> Result<()> {
    // A view library exports `sealed type Html with [string]`.
    let html: Vec<bool> = graph.iter().map(|m| exports_html(&m.stmts)).collect();
    let mut layouts = Layouts::new();
    for (number, module) in graph.iter_mut().enumerate() {
        let imports = &module.imports;
        let mut refused = None;
        let mut wrapped = vec![];
        let mut walk = named::Walk {
            named: &BTreeMap::new(),
            members: None,
            clash: None,
            views: Some(Fences {
                typed: word(imports, "view")
                    .filter(|&(_, owner)| html[owner])
                    .map(|(alias, _)| alias),
                imports,
                scope: vec![],
                layout: None,
                refused: None,
            }),
            #[cfg(all(feature = "host", feature = "ide"))]
            jobs: None,
            mask: None,
        };
        for (at, stmt) in module.stmts.iter_mut().enumerate() {
            walk.stmt(stmt);
            if let Some(fences) = &mut walk.views {
                // The statement's own function is the last one of its walk.
                if let (S::Fn(f), Some(layout)) = (&stmt.kind, fences.layout.take()) {
                    wrapped.push((f.name.clone(), layout, at));
                }
                if let Some(rejection) = fences.refused.take() {
                    refused = refused.or(Some((at, rejection)));
                }
            }
            match lower_view_declaration(stmt, imports, &html) {
                Some(Ok((function, layout))) => {
                    if let Some(layout) = layout {
                        wrapped.push((function.name.clone(), layout, at));
                    }
                    stmt.kind = S::Fn(function);
                }
                Some(Err(rejection)) => refused = refused.or(Some((at, rejection))),
                None => {}
            }
        }
        if let Some((at, rejection)) = refused {
            return Err(at_span(
                error(rejection.code, &rejection.message),
                module.statement_file(at),
                Some(rejection.span),
            ));
        }
        for (name, layout, at) in wrapped {
            // A layout written bare may be a named import.
            let alias = layout.alias.as_ref().or_else(|| {
                module.stmts.iter().find_map(|s| match &s.kind {
                    S::Import { alias, names, .. } => {
                        names.iter().any(|n| n.0 == layout.name).then_some(alias)
                    }
                    _ => None,
                })
            });
            let target = match alias {
                Some(alias) => module.imports.get(alias).copied(),
                None => Some(number),
            };
            let Some(target) = target else { continue };
            let written = (module.statement_file(at).to_path_buf(), layout.span);
            layouts.push(((number, name), (target, layout.name), written));
        }
    }
    check_layouts(&layouts)
}

/// Whether the module exports `sealed type Html with [string]`.
fn exports_html(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| {
        matches!(&s.kind, S::Type(t) if t.export && t.sealed && t.name == "Html" && t.base == "string")
    })
}

/// Each view and the view it is wrapped in, with where that is written.
type Layouts = Vec<((usize, String), (usize, String), (PathBuf, (usize, usize)))>;

/// A layout may have a layout, eight deep. A cycle is deeper than any limit.
fn check_layouts(layouts: &Layouts) -> Result<()> {
    for (_, next, (file, span)) in layouts {
        let mut next = next;
        for depth in 1.. {
            let Some((_, after, _)) = layouts.iter().find(|(view, ..)| view == next) else {
                break;
            };
            next = after;
            if depth >= 8 {
                return Err(at_span(
                    error("KS_VIEW", text!("Layouts nest at most 8 deep")),
                    file,
                    Some(*span),
                ));
            }
        }
    }
    Ok(())
}

/// A fence child that no component lowered (a model or a library with no
/// typed members, or a production build) never reaches a library.
fn reject_stray_views(graph: &[Module]) -> Result<()> {
    for module in graph {
        for (at, stmt) in module.stmts.iter().enumerate() {
            let scope = match &stmt.kind {
                S::Expr(e) => Some(e),
                S::Bind { value, .. } => Some(value),
                S::Fn(f) => match f.body.as_slice() {
                    [
                        Stmt {
                            kind: S::Return(Some(value)),
                            ..
                        },
                    ] => Some(value),
                    _ => None,
                },
                _ => None,
            };
            if let Some(syntax::Expr {
                kind: syntax::E::Scope(_, _, children),
                ..
            }) = scope
                && let Some(child) = children.iter().find(|c| c.name == "#html")
            {
                return Err(at_span(
                    error(
                        "KS_VIEW",
                        text!(
                            "Import \"kscript/component\" as component to write html in a component"
                        ),
                    ),
                    module.statement_file(at),
                    Some((child.start, child.end)),
                ));
            }
        }
    }
    Ok(())
}

/// `fn page(x: T) => ```html … ```` returns a fence, so its result type needs
/// no writing. In a module that imports a typed view library as `view`, an
/// html one is a typed view: the same checks, escaping and `view.Html`. Any
/// other is the fence's text, a `string`. A declared type other than
/// `view.Html` keeps the text. A function inside another one, and a function
/// value, may also use the names around it.
struct Fences<'a> {
    imports: &'a BTreeMap<String, usize>,
    /// The name of the typed view library: `view`, or `web.view`.
    typed: Option<&'a str>,
    /// The names the function may use, innermost last.
    scope: Vec<String>,
    /// The layout of the last function lowered.
    layout: Option<crate::view_html::Layout>,
    /// The first fault.
    refused: Option<crate::views::Rejection>,
}

impl Fences<'_> {
    fn lower(&mut self, f: &mut syntax::Function, at: (usize, usize)) {
        self.layout = None;
        let Some((label, from, body, indent)) = syntax::returned_fence(f) else {
            return;
        };
        // A block language of a library's own reads its fences itself.
        if self.imports.contains_key(label) || !["html", "css", "javascript"].contains(&label) {
            return;
        }
        let view = self
            .typed
            .filter(|_| label == "html")
            .map(|alias| (alias, format!("{alias}.Html")))
            .filter(|(_, ty)| f.result.as_ref().is_none_or(|t| t == ty));
        let Some((alias, ty)) = view else {
            f.result.get_or_insert_with(|| "string".into());
            return;
        };
        let slots: Vec<&str> = self.scope.iter().map(String::as_str).collect();
        match crate::view_html::lower(body, indent, from, &slots, None, alias, at) {
            Ok(crate::view_html::Lowered { body, layout, .. }) => {
                // The lowered markup replaces the fence, never a guard, an
                // add-on or a local.
                f.body.pop();
                f.body.extend(body);
                f.result = Some(ty);
                self.layout = layout;
            }
            Err(rejection) => {
                self.refused.get_or_insert(rejection);
            }
        }
    }
}

/// `view BookPage(book: Book) { ```html … ``` }` in a file that imports a view
/// library as `view`. It becomes `fn BookPage(book: Book): view.Html` that
/// returns the markup with each slot escaped for its place.
fn lower_view_declaration(
    stmt: &Stmt,
    imports: &BTreeMap<String, usize>,
    html: &[bool],
) -> Option<
    std::result::Result<
        (syntax::Function, Option<crate::view_html::Layout>),
        crate::views::Rejection,
    >,
> {
    use crate::views::Rejection;
    use syntax::{Arg, E, Expr, Param};
    let (export, scope) = match &stmt.kind {
        S::Expr(e) => (false, e),
        S::Bind {
            mode, name, value, ..
        } if mode == "let"
            && matches!(&value.kind, E::Scope(_, a, _)
                if a.first().and_then(Arg::implicit_name) == Some(name)) =>
        {
            (false, value)
        }
        S::Fn(f) if f.export && f.params.is_empty() => match f.body.as_slice() {
            [
                Stmt {
                    kind: S::Return(Some(value)),
                    ..
                },
            ] => (true, value),
            _ => return None,
        },
        _ => return None,
    };
    let E::Scope(target, args, children) = &scope.kind else {
        return None;
    };
    let E::Name(alias) = &target.kind else {
        return None;
    };
    if !html[*imports.get(alias)?] {
        return None;
    }
    let name = args.first().and_then(Arg::implicit_name)?;
    let (start, end) = (scope.start, scope.end);
    let reject = |code, message: &'static str, span| {
        Some(Err(Rejection {
            code,
            message: message.into(),
            span,
        }))
    };
    if !name.starts_with(|c: char| c.is_ascii_uppercase()) {
        return reject(
            "KS_VIEW",
            text!("A view name starts with an uppercase letter"),
            (start, end),
        );
    }
    let mut params: Vec<Param> = vec![];
    for arg in &args[1..] {
        let span = (arg.start, arg.end);
        fn type_name(e: &Expr) -> Option<String> {
            match &e.kind {
                E::Name(n) => Some(n.clone()),
                E::Property(base, field, false, _) => Some(format!("{}.{field}", type_name(base)?)),
                _ => None,
            }
        }
        let (Some(label), Some(ty)) = (&arg.label, type_name(&arg.value)) else {
            return reject(
                "KS_VIEW",
                text!("Expected `name: Type` view parameters"),
                span,
            );
        };
        if params.iter().any(|p| &p.name == label) {
            return reject("KS_DUPLICATE", text!("Duplicate view parameter"), span);
        }
        params.push(Param {
            name: label.clone(),
            ty,
            optional: false,
            default: None,
            group: None,
            written: false,
            start: arg.start,
            end: arg.end,
        });
    }
    // `?` types and defaults travel in hidden children of the header.
    for child in children.iter().filter(|c| c.name.starts_with('#')) {
        for arg in &child.args {
            let Some(param) = params
                .iter_mut()
                .find(|p| Some(&p.name) == arg.label.as_ref())
            else {
                continue;
            };
            match child.name.as_str() {
                "#optional" => param.ty.push('?'),
                "#default" => param.default = Some(arg.value.clone()),
                _ => {}
            }
        }
    }
    let mut html = children.iter().filter(|c| c.name == "#html");
    let (Some(fence), None) = (html.next(), html.next()) else {
        return reject(
            "KS_VIEW",
            text!("A view holds exactly one html fence"),
            (start, end),
        );
    };
    if let Some(other) = children
        .iter()
        .find(|c| !matches!(c.name.as_str(), "#html" | "#optional" | "#default" | "#let"))
    {
        return reject(
            "KS_VIEW",
            text!("A view holds only its html fence, and let lines before it"),
            (other.start, other.end),
        );
    }
    let (offset, source, indent) = fence_text(fence);
    let mut locals: Vec<Stmt> = children
        .iter()
        .filter(|c| c.name == "#let")
        .find_map(|c| c.body.clone())
        .unwrap_or_default();
    let slots: Vec<&str> = params
        .iter()
        .map(|p| p.name.as_str())
        .chain(locals.iter().filter_map(syntax::local))
        .collect();
    let at = (start, end);
    let lowered = crate::view_html::lower(&source, &indent, offset, &slots, None, alias, at);
    Some(lowered.map(|made| {
        let (body, layout) = (made.body, made.layout);
        locals.extend(body);
        let function = syntax::Function {
            builder: None,
            name: name.to_string(),
            export,
            params,
            result: Some(format!("{alias}.Html")),
            body: locals,
            generic: None,
        };
        (function, layout)
    }))
}

/// The byte offset and the text of an html fence child.
/// Where the text of a view starts, the text and the indent of its closing fence.
fn fence_text(fence: &syntax::Child) -> (usize, String, String) {
    use syntax::E;
    let (mut offset, mut source, mut indent) = (0, String::new(), String::new());
    for arg in &fence.args {
        match (&arg.label.as_deref(), &arg.value.kind) {
            (Some("offset"), E::Int(n)) => offset = *n as usize,
            (Some("source"), E::Str(text)) => source = text.clone(),
            (Some("indent"), E::Str(text)) => indent = text.clone(),
            _ => {}
        }
    }
    (offset, source, indent)
}

/// The members a page may call: only those written `action`.
#[cfg(feature = "host")]
fn view_component<'a>(
    name: &'a str,
    children: &'a [syntax::Child],
    live: Option<(&'a str, &'a str, &'a str)>,
) -> crate::views::Component<'a> {
    let named = |pick: fn(&syntax::Child) -> bool| {
        let picked = children.iter().filter(move |c| pick(c));
        picked.map(|c| c.name.as_str()).collect()
    };
    let inputs = |c: &'a syntax::Child| {
        let params = c.method.iter().flat_map(|m| &m.params);
        params
            .map(|p| (p.name.as_str(), !p.optional && p.default.is_none()))
            .collect()
    };
    crate::views::Component {
        name,
        fields: named(|c| c.property.is_some()),
        actions: children
            .iter()
            .filter(|c| c.action)
            .map(|c| (c.name.as_str(), inputs(c)))
            .collect(),
        computed: named(|c| c.computed),
        live,
    }
}

/// Why `computed name(): T` cannot be one. What its body does is checked once
/// everything it calls is compiled.
#[cfg(feature = "host")]
fn computed_error(
    c: &syntax::Child,
    children: &[syntax::Child],
) -> Option<(&'static str, &'static str)> {
    let method = c.method.as_ref()?;
    if children.iter().filter(|other| other.name == c.name).count() > 1
        || matches!(c.name.as_str(), "this" | "view" | "component")
        || !c.name.starts_with(|ch: char| ch.is_ascii_lowercase())
    {
        return Some(("KS_DUPLICATE", "Reserved or repeated component member"));
    }
    let plain = method.params.is_empty()
        && method.result.is_some()
        && method.generic.is_none()
        && syntax::prefix_count(method) == 0;
    (!plain).then_some((
        "KS_SIGNATURE",
        "Write computed name(): Type. It takes no parameters, guard or add-on",
    ))
}

/// `Counter.@computed:caption(this: Counter): string`, whose body sees each
/// field and each other computed value.
#[cfg(feature = "host")]
fn lower_computed(
    name: &str,
    c: &syntax::Child,
    children: &[syntax::Child],
) -> Option<syntax::Function> {
    let mut f = c.method.as_deref()?.clone();
    f.name = format!("{name}.@computed:{}", c.name);
    f.export = false;
    f.params = vec![component_param("this", name, c.start, c.end)];
    let mut body = component_locals(name, children, c.start, c.end);
    body.append(&mut f.body);
    f.body = body;
    Some(f)
}

/// The types a library's `look(value: T): R` takes and gives back, each with
/// whether the library declares it.
#[cfg(feature = "host")]
type LookHook = [(String, bool); 2];

/// The `look` a library exports to draw components. Its types are text or its
/// own exported ones, so that the file with the component can name them.
#[cfg(feature = "host")]
fn look_hook(stmts: &[Stmt]) -> Option<LookHook> {
    let own = |ty: &str| {
        let declared = stmts
            .iter()
            .any(|s| matches!(&s.kind, S::Type(t) if t.export && t.name == ty));
        (declared || ty == "string").then(|| (ty.to_owned(), declared))
    };
    stmts.iter().find_map(|s| match &s.kind {
        S::Fn(f) if f.export && f.name == "look" && f.generic.is_none() => match &f.params[..] {
            [value] if !value.optional && value.default.is_none() => {
                Some([own(&value.ty)?, own(f.result.as_deref()?)?])
            }
            _ => None,
        },
        _ => None,
    })
}

/// Why `look ui => ..` cannot draw. `hook` is None without an import `ui`, and
/// Some(None) when that library draws no component.
#[cfg(feature = "host")]
fn look_error(
    c: &syntax::Child,
    children: &[syntax::Child],
    hook: Option<Option<&LookHook>>,
) -> Option<(&'static str, &'static str)> {
    match hook {
        None => {
            return Some((
                "KS_IMPORT",
                "A look is named after the import that draws it, such as look ui",
            ));
        }
        Some(None) => {
            return Some((
                "KS_SIGNATURE",
                "This library draws no component. It exports no look(value: T): R",
            ));
        }
        Some(Some(_)) => {}
    }
    let reserved = matches!(
        c.name.as_str(),
        "this" | "apply" | "view" | "dispatch" | "Action" | "Patch" | "Field"
    );
    // A field or method of that name would hide the library in the look.
    let hidden = children.iter().filter(|other| other.name == c.name).count() > 1;
    (reserved || hidden).then_some((
        "KS_DUPLICATE",
        "A component has one look for each library, and no member with its name",
    ))
}

/// `Card.ui(this: Card): ui.Element`, which gives the library's `look` what
/// the written body returns. The body sees each field, each computed value,
/// and each method as a handler that returns the next state. A method with a
/// type parameter is no handler.
#[cfg(feature = "host")]
fn lower_look(
    name: &str,
    c: &syntax::Child,
    children: &[syntax::Child],
    methods: &[&syntax::Child],
    alias: &str,
    hook: &LookHook,
) -> [syntax::Function; 2] {
    use syntax::{Arg, E, Expr};
    let (start, end) = (c.start, c.end);
    let expr = |kind| Expr { kind, start, end };
    let local = |text: &str| expr(E::Name(text.into()));
    let call = |target: Expr, args: Vec<(Option<String>, Expr)>| {
        let args = args.into_iter().map(|(label, value)| Arg {
            label,
            value,
            start,
            end,
        });
        expr(E::Call(Box::new(target), args.collect()))
    };
    let stmt = |kind| Stmt { kind, start, end };
    let ty = |(ty, declared): &(String, bool)| match declared {
        true => format!("{alias}.{ty}"),
        false => ty.clone(),
    };
    let function = |name: String, params, result: String, body| syntax::Function {
        builder: None,
        generic: None,
        name,
        export: false,
        params,
        result: Some(result),
        body,
    };
    let mut body = component_locals(name, children, start, end);
    for method in methods {
        let Some(f) = method.method.as_ref().filter(|f| f.generic.is_none()) else {
            continue;
        };
        // A handler takes the inputs that have no default of their own.
        let params: Vec<_> = f
            .params
            .iter()
            .filter(|p| !p.optional && p.default.is_none())
            .cloned()
            .collect();
        let mut given = vec![(None, local("this"))];
        given.extend(
            params
                .iter()
                .map(|p| (Some(p.name.clone()), local(&p.name))),
        );
        let next = call(local(&format!("{name}.{}", method.name)), given);
        let ret = vec![stmt(S::Return(Some(next)))];
        let handler = function(String::new(), params, name.into(), ret);
        // As for a computed value, its size is one call and not the look.
        body.push(Stmt {
            kind: S::Lambda(method.name.clone(), Box::new(handler)),
            start,
            end: start,
        });
    }
    body.extend(c.body.clone().unwrap_or_default());
    let this = || vec![component_param("this", name, start, end)];
    let inner = format!("{name}.@look:{}", c.name);
    let drawn = call(local(&inner), vec![(None, local("this"))]);
    let hooked = expr(E::Property(
        Box::new(local(alias)),
        "look".into(),
        false,
        start,
    ));
    let ret = vec![stmt(S::Return(Some(call(hooked, vec![(None, drawn)]))))];
    [
        function(inner, this(), ty(&hook[0]), body),
        function(format!("{name}.{}", c.name), this(), ty(&hook[1]), ret),
    ]
}

/// Each field as a local, then each computed value as `caption()`. A local
/// function is expanded where it is called, so an unused one emits no code.
#[cfg(feature = "host")]
fn component_locals(name: &str, children: &[syntax::Child], start: usize, end: usize) -> Vec<Stmt> {
    use syntax::{Arg, E, Expr};
    let expr = |kind| Expr { kind, start, end };
    let stmt = |kind| Stmt { kind, start, end };
    let this = || expr(E::Name("this".into()));
    let fields = children.iter().filter(|c| c.property.is_some()).map(|c| {
        stmt(S::Bind {
            mode: "let".into(),
            name: c.name.clone(),
            ty: None,
            value: expr(E::Property(Box::new(this()), c.name.clone(), false, start)),
        })
    });
    let computed = children.iter().filter(|c| c.computed).map(|c| {
        let target = expr(E::Name(format!("{name}.@computed:{}", c.name)));
        let given = Arg {
            label: None,
            value: this(),
            start,
            end,
        };
        let call = expr(E::Call(Box::new(target), vec![given]));
        let read = syntax::Function {
            builder: None,
            generic: None,
            name: String::new(),
            export: false,
            params: vec![],
            result: c.method.as_ref().and_then(|method| method.result.clone()),
            body: vec![stmt(S::Return(Some(call)))],
        };
        // The span is its size to the expansion limit: one call, not the block.
        Stmt {
            kind: S::Lambda(c.name.clone(), Box::new(read)),
            start,
            end: start,
        }
    });
    fields.chain(computed).collect()
}

/// `export component Card` is parsed as a factory, like an exported model. A
/// component has no value to export, so it becomes the private block with its
/// private factory, and its names are returned. A block that keeps methods its
/// library names has a value and stays as written.
#[cfg(feature = "host")]
fn exported_components<'a>(
    stmts: &mut Vec<Stmt>,
    part_starts: &mut [(usize, PathBuf)],
    component: &dyn Fn(&str) -> Option<&'a [String]>,
) -> BTreeSet<String> {
    let mut shared = BTreeSet::new();
    let mut at = 0;
    while at < stmts.len() {
        at += 1;
        let stmt = &mut stmts[at - 1];
        let Some((true, name, value)) = named_block(stmt) else {
            continue;
        };
        let E::Scope(target, args, children) = &value.kind else {
            continue;
        };
        let E::Name(alias) = &target.kind else {
            continue;
        };
        if args.first().and_then(syntax::Arg::implicit_name) != Some(name)
            || !component(alias).is_some_and(|hooks| {
                !children
                    .iter()
                    .any(|c| c.method.is_some() && named_method(hooks, &c.name))
            })
        {
            continue;
        }
        let (name, value) = (name.clone(), value.clone());
        let (start, end) = (stmt.start, stmt.end);
        if let S::Fn(factory) = &mut stmt.kind {
            factory.export = false;
            factory.result = Some(MODEL_FACTORY.into());
        }
        let bind = S::Bind {
            mode: "let".into(),
            name: name.clone(),
            ty: None,
            value,
        };
        let factory = std::mem::replace(&mut stmt.kind, bind);
        stmts.insert(
            at,
            Stmt {
                kind: factory,
                start,
                end,
            },
        );
        for (first, _) in part_starts.iter_mut() {
            if *first >= at {
                *first += 1;
            }
        }
        shared.insert(name);
        at += 1;
    }
    shared
}

/// What another file may use of a component: its actions, `apply`, `view`,
/// `dispatch` and `Card.Action`, when it is exported. A `fn` never leaves the
/// file, and neither does a generated part.
#[cfg(feature = "host")]
fn share_component(stmt: &mut Stmt, name: &str, exported: bool, methods: &[&syntax::Child]) {
    let own = |full: &str| {
        Some(
            full.strip_prefix(name)?
                .get(1..)
                .unwrap_or_default()
                .to_owned(),
        )
    };
    match &mut stmt.kind {
        S::Type(t) => t.export = exported && own(&t.name).as_deref() == Some("Action"),
        S::Fn(f) => {
            f.export = exported
                && own(&f.name).is_some_and(|member| {
                    !member.starts_with('@')
                        && !methods.iter().any(|m| m.name == member && !m.action)
                });
        }
        _ => {}
    }
}

/// `on={up}` where `up` is a plain `fn` says how to expose it.
#[cfg(feature = "host")]
fn helper_control(
    mut rejection: crate::views::Rejection,
    source: &str,
    offset: usize,
    children: &[syntax::Child],
) -> crate::views::Rejection {
    let (from, to) = rejection.span;
    let written = |range| source.get(range).unwrap_or_default();
    let name = written(from.saturating_sub(offset)..to.saturating_sub(offset))
        .trim_start_matches('{')
        .trim_end_matches('}');
    if written(0..from.saturating_sub(offset))
        .trim_end()
        .ends_with('=')
        && children
            .iter()
            .any(|c| c.method.is_some() && !c.action && c.name == name)
    {
        rejection.code = "KS_VIEW";
        rejection.message =
            "A page calls only an action. Declare this method with action, not fn".into();
    }
    rejection
}

/// The span of a returned literal in a component method that names a key the
/// component does not declare.
#[cfg(feature = "host")]
fn unknown_patch_field(body: &[Stmt], fields: &[&str]) -> Option<(usize, usize)> {
    fn literal(e: &syntax::Expr, fields: &[&str]) -> Option<(usize, usize)> {
        match &e.kind {
            E::Map(entries, _) if entries.iter().any(|(k, _)| !fields.contains(&k.as_str())) => {
                Some((e.start, e.end))
            }
            E::Ternary(_, a, b) => literal(a, fields).or_else(|| literal(b, fields)),
            _ => None,
        }
    }
    body.iter().find_map(|s| match &s.kind {
        S::Return(Some(e)) => literal(e, fields),
        S::If(branches, other) => branches
            .iter()
            .find_map(|(_, b)| unknown_patch_field(b, fields))
            .or_else(|| unknown_patch_field(other, fields)),
        S::While(_, b) => unknown_patch_field(b, fields),
        S::For(l) => unknown_patch_field(&l.body, fields),
        S::Try(a, catches, c) => unknown_patch_field(a, fields)
            .or_else(|| {
                catches
                    .iter()
                    .find_map(|k| unknown_patch_field(&k.body, fields))
            })
            .or_else(|| unknown_patch_field(c, fields)),
        _ => crate::naming::arm_blocks(s)
            .into_iter()
            .find_map(|body| unknown_patch_field(body, fields)),
    })
}

/// F14 B: `component Counter { count: int  fn increment() => {count: count + 1} }`.
/// Each `fn` becomes `Counter.increment(this: Counter, …): Counter` over the
/// state record. The body sees every field as a local and returns only the
/// fields it changes. The patch is checked against `Counter.Patch`, whose
/// fields are all optional, so an unknown field is `KS_FIELD`, and it is
/// merged into `this`. `Counter.Action` names only the methods written
/// `action`. The library receives only the member names, never the functions.
#[cfg(feature = "host")]
fn lower_component(
    name: &str,
    children: &[syntax::Child],
    methods: &[&syntax::Child],
    plan: Option<ViewPlan>,
    start: usize,
    end: usize,
) -> Vec<Stmt> {
    use syntax::{E, Expr, Param, Refinement};
    let expr = |kind| Expr { kind, start, end };
    let stmt = |kind| Stmt { kind, start, end };
    let local = |text: &str| expr(E::Name(text.into()));
    let fields: Vec<(String, String)> = children
        .iter()
        .filter_map(|c| {
            c.property
                .as_ref()
                .map(|(_, ty)| (c.name.clone(), ty.clone()))
        })
        .collect();
    let record = |suffix: &str, base: &str, members: Vec<(String, String)>, optional: bool| {
        S::Type(Refinement {
            sealed: false,
            export: false,
            optional: if optional {
                members.iter().map(|(k, _)| k.clone()).collect()
            } else {
                vec![]
            },
            members,
            name: format!("{name}.{suffix}"),
            base: base.into(),
            requires: vec![],
            params: vec![],
            contract: vec![],
            pattern: None,
            min: None,
            max: None,
            written: [None, None],
            one_of: false,
            fold: 0,
            with: vec![],
            choices: vec![],
            spans: vec![],
            hidden: false,
            private: vec![],
            mapping: None,
            rules: vec![],
            asked: None,
            messages: vec![],
            tidy: None,
            check: None,
            error: false,
            defaults: Vec::new(),
        })
    };
    let mut declared = vec![];
    let live = plan.as_ref().is_some_and(|plan| plan.live.is_some());
    if live || !methods.is_empty() {
        declared.push(stmt(record("Patch", "interface", fields.clone(), true)));
    }
    let actions: Vec<&syntax::Child> = methods.iter().copied().filter(|m| m.action).collect();
    if !actions.is_empty() {
        let names = actions
            .iter()
            .map(|m| (m.name.clone(), "string".into()))
            .collect();
        declared.push(stmt(record("Action", "enum", names, false)));
    }
    let patch = format!("{name}.Patch");
    for child in methods {
        let Some(method) = &child.method else {
            continue;
        };
        let this = |ty: &str| Param {
            name: "this".into(),
            ty: ty.into(),
            optional: false,
            default: None,
            group: None,
            written: false,
            start: child.start,
            end: child.end,
        };
        // The user's body, with every field it does not shadow as a local.
        let mut inner = (**method).clone();
        // The compiler reads the mark: a policy of an action never sees the
        // client's input.
        let mark = if child.action { "action:" } else { "" };
        let inner_name = format!("{name}.@{mark}{}", child.name);
        inner.name = inner_name.clone();
        inner.export = true;
        inner.params.insert(0, this(name));
        if let Some(g) = inner.generic.as_mut() {
            g.params.insert(0, name.to_owned());
        }
        let written = inner.result.take().filter(|r| r != name);
        let unwritten = written.is_none();
        // An unwritten result is checked once, at the wrapper's catchable
        // `Patch` binding, so a breach is a `Validation` and not a fatal code.
        inner.result = Some(written.unwrap_or_else(|| "map".into()));
        let mut body: Vec<Stmt> = fields
            .iter()
            .filter(|(field, _)| !method.params.iter().any(|p| &p.name == field))
            .map(|(field, _)| {
                stmt(S::Bind {
                    mode: "let".into(),
                    name: field.clone(),
                    ty: None,
                    value: expr(E::Property(
                        Box::new(local("this")),
                        field.clone(),
                        false,
                        start,
                    )),
                })
            })
            .collect();
        if child.action && unwritten {
            live::early(&mut inner.body);
            live::finish(&mut inner.body, (child.start, child.end));
        }
        body.append(&mut inner.body);
        inner.body = body;
        let wrapper_params: Vec<Param> = std::iter::once(this(name))
            .chain(method.params.iter().cloned())
            .collect();
        let call = expr(E::Call(
            Box::new(local(&inner_name)),
            wrapper_params
                .iter()
                .map(|p| syntax::Arg {
                    label: None,
                    value: local(&p.name),
                    start,
                    end,
                })
                .collect(),
        ));
        if live && child.action {
            declared.push(live::patched(name, child, call.clone(), (start, end)));
        }
        let merged = expr(E::Map(
            fields
                .iter()
                .map(|(field, _)| {
                    let patched = expr(E::Property(
                        Box::new(local("#patch")),
                        field.clone(),
                        false,
                        start,
                    ));
                    let kept = expr(E::Property(
                        Box::new(local("this")),
                        field.clone(),
                        false,
                        start,
                    ));
                    // A key the patch names wins, even `null` for a `T?` field.
                    let named = expr(E::Binary(
                        Box::new(expr(E::Str(field.clone()))),
                        "in".into(),
                        Box::new(local("#patch")),
                    ));
                    (
                        field.clone(),
                        expr(E::Ternary(
                            Box::new(named),
                            Box::new(patched),
                            Box::new(kept),
                        )),
                    )
                })
                .collect(),
            vec![],
        ));
        let wrapper = syntax::Function {
            builder: None,
            generic: None,
            name: format!("{name}.{}", child.name),
            export: true,
            params: wrapper_params,
            result: Some(name.into()),
            body: vec![
                stmt(S::Bind {
                    mode: "let".into(),
                    name: "#patch".into(),
                    ty: Some(patch.clone()),
                    value: expr(E::Catch(
                        Box::new(call),
                        Some("Type".into()),
                        // The state is at fault, not an input.
                        Box::new(invalid_input(expr(E::List(vec![])), start, end)),
                    )),
                }),
                stmt(S::Return(Some(merged))),
            ],
        };
        if unwritten {
            // The unwritten result is checked at run time by the wrapper; this
            // copy keeps the compile-time check of the returned literals.
            let mut check = inner.clone();
            check.name = format!("{name}.@check_{}", child.name);
            check.result = Some(patch.clone());
            declared.push(Stmt {
                kind: S::Fn(check),
                start: child.start,
                end: child.end,
            });
        }
        declared.push(Stmt {
            kind: S::Fn(inner),
            start: child.start,
            end: child.end,
        });
        declared.push(Stmt {
            kind: S::Fn(wrapper),
            start: child.start,
            end: child.end,
        });
    }
    if live || !actions.is_empty() {
        declared.extend(lower_apply(name, &actions, live, start, end));
    }
    match plan {
        Some(ViewPlan {
            result,
            live: Some(plan),
            body,
        }) => {
            let at = (start, end);
            declared.extend(live::lower(
                name, children, &actions, plan, &result, body, at,
            ));
        }
        Some(plan) => declared.extend(lower_dispatch(name, !actions.is_empty(), plan, start, end)),
        None => {}
    }
    declared
}

/// A component's html fence in a file that imports a view library: the type
/// its view returns and the statements that build it from `this`.
#[cfg(feature = "host")]
struct ViewPlan {
    result: String,
    /// What a library that draws live pages needs beside it.
    live: Option<live::Plan>,
    body: Vec<Stmt>,
}

/// The fence of a component, compiled to code as for a `view` declaration.
#[cfg(feature = "host")]
fn view_plan(
    name: &str,
    children: &[syntax::Child],
    imports: &BTreeMap<String, usize>,
    html: &[bool],
    drawn: Option<(&str, &str, &str)>,
    start: usize,
) -> std::result::Result<Option<ViewPlan>, crate::views::Rejection> {
    let Some(fence) = children.iter().find(|c| c.name == "#html") else {
        return Ok(None);
    };
    let reject = |message: &'static str, span| crate::views::Rejection {
        code: "KS_VIEW",
        message: message.into(),
        span,
    };
    let mut lines = children
        .iter()
        .filter(|c| matches!(&*c.name, "#html" | "#let"));
    if let Some(second) = lines.find(|c| !std::ptr::eq(*c, fence)) {
        return Err(reject(
            "A component has one html view, and computed values, not let lines",
            (second.start, second.end),
        ));
    }
    let Some((alias, _)) = word(imports, "view").filter(|&(_, owner)| html[owner]) else {
        return Err(reject(
            "Import a view library as view to write html in a component",
            (fence.start, fence.end),
        ));
    };
    let (offset, source, indent) = fence_text(fence);
    let fields: Vec<&str> = children
        .iter()
        .filter(|c| c.property.is_some())
        .map(|c| c.name.as_str())
        .collect();
    let component = view_component(name, children, drawn);
    let at = (start, fence.end);
    let built = crate::view_html::lower(
        &source,
        &indent,
        offset,
        &fields,
        Some(&component),
        alias,
        at,
    )
    .map_err(|rejection| helper_control(rejection, &source, offset, children))?;
    if let Some(layout) = built.layout {
        return Err(reject(
            "A component has no layout. Give its view to a page",
            layout.span,
        ));
    }
    let mut body = component_locals(name, children, at.0, at.1);
    body.extend(built.body);
    Ok(Some(ViewPlan {
        result: format!("{alias}.Html"),
        live: drawn.map(|(library, ..)| live::Plan {
            library: library.to_owned(),
            place: String::new(),
            calls: built.calls,
            bound: built.bound,
        }),
        body,
    }))
}

/// A parameter of a generated component function.
#[cfg(feature = "host")]
fn component_param(name: &str, ty: &str, start: usize, end: usize) -> syntax::Param {
    syntax::Param {
        name: name.into(),
        ty: ty.into(),
        optional: false,
        default: None,
        group: None,
        written: false,
        start,
        end,
    }
}

/// `Counter.apply(this, action, input)` runs the action it names and returns
/// the next state, so the caller decides what to store. `Counter.Action` is
/// closed and holds only declared actions. Each action's inputs arrive as the
/// map `input` and cross a typed boundary. A missing, mistyped or undeclared
/// input is a `Validation` failure that lists each one in `errors`, and the
/// action never runs. Text is read by the declared type ([`syntax::Markup`]).
#[cfg(feature = "host")]
fn lower_apply(
    name: &str,
    actions: &[&syntax::Child],
    live: bool,
    start: usize,
    end: usize,
) -> Vec<Stmt> {
    use syntax::{Arg, E, Expr};
    let expr = |kind| Expr { kind, start, end };
    let stmt = |kind| Stmt { kind, start, end };
    let local = |text: &str| expr(E::Name(text.into()));
    let arg = |value| Arg {
        label: None,
        value,
        start,
        end,
    };
    let property =
        |base: Expr, field: &str| expr(E::Property(Box::new(base), field.into(), false, start));
    let binary = |a: Expr, op: &str, b: Expr| expr(E::Binary(Box::new(a), op.into(), Box::new(b)));
    let mut declared = vec![];
    let mut arms = vec![];
    for child in actions {
        let Some(method) = &child.method else {
            continue;
        };
        let mut arm = vec![];
        // The declared inputs that arrived. Any other key makes `input` longer.
        let mut known = expr(E::Int(0));
        for p in &method.params {
            let sent = binary(expr(E::Str(p.name.clone())), "in", local("input"));
            let one = E::Ternary(
                Box::new(sent),
                Box::new(expr(E::Int(1))),
                Box::new(expr(E::Int(0))),
            );
            known = binary(known, "+", expr(one));
        }
        arm.push(stmt(S::If(
            vec![(
                binary(property(local("input"), "length"), "!=", known),
                vec![stmt(S::Expr(invalid_input(
                    expr(E::List(vec![expr(E::Map(
                        ["code", "path", "expected"]
                            .into_iter()
                            .zip(["KS_FIELD", "", ""])
                            .map(|(key, text)| (key.into(), expr(E::Str(text.into()))))
                            .collect(),
                        vec![],
                    ))])),
                    start,
                    end,
                )))],
            )],
            vec![],
        )));
        let mut call_args = vec![arg(local("this"))];
        if !method.params.is_empty() {
            let input = format!("{name}.@in_{}", child.name);
            let members = method.params.iter();
            // One with a default may stay out.
            let optional = |p: &&syntax::Param| p.optional || p.default.is_some();
            declared.push(stmt(S::Type(live::interface(
                input.clone(),
                members.map(|p| (p.name.clone(), p.ty.clone())).collect(),
                method
                    .params
                    .iter()
                    .filter(optional)
                    .map(|p| p.name.clone())
                    .collect(),
            ))));
            let sent = Box::new(local("input"));
            arm.push(stmt(S::Bind {
                mode: "let".into(),
                name: "#sent".into(),
                ty: None,
                value: expr(E::Markup(syntax::Markup::Input, input.clone(), sent)),
            }));
            arm.push(stmt(S::Bind {
                mode: "let".into(),
                name: "args".into(),
                ty: Some(input),
                value: expr(E::Catch(
                    Box::new(local("#sent")),
                    Some("Type".into()),
                    Box::new(invalid_input(property(local("err"), "errors"), start, end)),
                )),
            }));
            for p in &method.params {
                let sent = property(local("args"), &p.name);
                let left = match (&p.default, p.optional) {
                    (Some(default), _) => default.clone(),
                    (None, true) => expr(E::Null),
                    (None, false) => {
                        call_args.push(arg(sent));
                        continue;
                    }
                };
                let given = binary(expr(E::Str(p.name.clone())), "in", local("args"));
                let either = E::Ternary(Box::new(given), Box::new(sent), Box::new(left));
                call_args.push(arg(expr(either)));
            }
        }
        if live {
            // The inputs are read and nothing else happens.
            let run = expr(E::Unary("not".into(), Box::new(local("#run"))));
            let nothing = expr(E::Map(vec![], vec![]));
            arm.push(stmt(S::If(
                vec![(run, vec![stmt(S::Return(Some(nothing)))])],
                vec![],
            )));
        }
        let called = if live { ".@patch:" } else { "." };
        arm.push(stmt(S::Return(Some(expr(E::Call(
            Box::new(local(&format!("{name}{called}{}", child.name))),
            call_args,
        ))))));
        let case = match live {
            true => expr(E::Str(child.name.clone())),
            false => property(property(local(name), "Action"), &child.name),
        };
        arms.push((binary(local("action"), "==", case), arm));
    }
    if live {
        let draws = actions.iter().any(|a| a.name == "draw");
        declared.extend(live::apply(name, arms, draws, (start, end)));
        return declared;
    }
    declared.push(stmt(S::Fn(syntax::Function {
        builder: None,
        generic: None,
        name: format!("{name}.apply"),
        export: true,
        params: vec![
            component_param("this", name, start, end),
            component_param("action", &format!("{name}.Action"), start, end),
            component_param("input", "map", start, end),
        ],
        result: Some(name.into()),
        body: vec![
            stmt(S::If(arms, vec![])),
            stmt(S::Expr(invalid_input(expr(E::List(vec![])), start, end))),
        ],
    })));
    declared
}

/// `Counter.view(this)` builds the view from the state. With actions,
/// `Counter.dispatch(this, action, input)` is the view of what
/// `Counter.apply` returns.
#[cfg(feature = "host")]
fn lower_dispatch(name: &str, acts: bool, plan: ViewPlan, start: usize, end: usize) -> Vec<Stmt> {
    use syntax::{Arg, E, Expr};
    let expr = |kind| Expr { kind, start, end };
    let function = |of: &str, params, body| Stmt {
        kind: S::Fn(syntax::Function {
            builder: None,
            generic: None,
            name: format!("{name}.{of}"),
            export: true,
            params,
            result: Some(plan.result.clone()),
            body,
        }),
        start,
        end,
    };
    let this = || component_param("this", name, start, end);
    let mut declared = vec![function("view", vec![this()], plan.body.clone())];
    if acts {
        let call = |of: &str, args: Vec<Expr>| {
            let args = args.into_iter().map(|value| Arg {
                label: None,
                value,
                start,
                end,
            });
            let callee = expr(E::Name(format!("{name}.{of}")));
            expr(E::Call(Box::new(callee), args.collect()))
        };
        let given = ["this", "action", "input"].map(|n| expr(E::Name(n.into())));
        let next = call("apply", given.into());
        let params = vec![
            this(),
            component_param("action", &format!("{name}.Action"), start, end),
            component_param("input", "map", start, end),
        ];
        let body = vec![Stmt {
            kind: S::Return(Some(call("view", vec![next]))),
            start,
            end,
        }];
        declared.push(function("dispatch", params, body));
    }
    declared
}

/// Whether a component library with these statements draws live pages.
#[cfg(feature = "host")]
pub(crate) fn draws_live(stmts: &[Stmt]) -> bool {
    live::words(stmts).is_some()
}

#[cfg(feature = "host")]
fn invalid_input(errors: syntax::Expr, start: usize, end: usize) -> syntax::Expr {
    use syntax::{E, Expr};
    let expr = |kind| Expr { kind, start, end };
    expr(E::Throw(Some(Box::new(expr(E::Map(
        vec![
            ("type".into(), expr(E::Str("Validation".into()))),
            ("message".into(), expr(E::Str("Invalid input".into()))),
            ("errors".into(), errors),
        ],
        vec![],
    ))))))
}

/// `let Book = …` or the factory of `export model Book …`: whether it is
/// exported, its name and the block.
pub(crate) fn named_block(stmt: &Stmt) -> Option<(bool, &String, &syntax::Expr)> {
    match &stmt.kind {
        S::Bind {
            mode, name, value, ..
        } if mode == "let" => Some((false, name, value)),
        S::Fn(f) if f.export && f.params.is_empty() => match f.body.as_slice() {
            [
                Stmt {
                    kind: S::Return(Some(value)),
                    ..
                },
            ] => Some((true, &f.name, value)),
            _ => None,
        },
        _ => None,
    }
}

/// The types of a model's own ID that a library can export: `Id`, and `Uuid`
/// and `Code` for a key that whoever makes the row gives.
pub(crate) const KEY_TYPES: [&str; 3] = ["Id", "Uuid", "Code"];

/// Those of `KEY_TYPES` that these statements export.
pub(crate) fn id_types(stmts: &[Stmt]) -> [Option<syntax::Refinement>; 3] {
    KEY_TYPES.map(|word| {
        stmts.iter().find_map(|stmt| match &stmt.kind {
            S::Type(d) if d.export && d.name == word && !d.sealed && !d.hidden => {
                let base = d.base.as_str();
                let fits = match word {
                    "Id" => matches!(base, "int" | "string"),
                    _ => base == "string",
                };
                fits.then(|| d.clone())
            }
            _ => None,
        })
    })
}

/// The library's declaration of one of `KEY_TYPES` behind an alias, and whether
/// the module's import lists it, so that the bare word means it.
pub(crate) type IdOf<'a> = dyn Fn(&str, &str) -> Option<(&'a syntax::Refinement, bool)> + 'a;

/// `target: Post.Id | Video.Id` holds the ID of one of several models. It
/// declares the union `Comment.target` of a struct for each model, `{type:
/// "post", id: Post.Id}`, and names that union in `ty`. Any other type with a
/// `|` is left as it is.
fn id_union(
    model: &str,
    export: bool,
    field: &str,
    ty: &mut String,
    at: (usize, usize),
) -> Option<Vec<syntax::Refinement>> {
    use syntax::{E, Expr, Refinement, UNION};
    let written: Vec<&str> = ty.split('|').collect();
    if !(2..=32).contains(&written.len()) {
        return None;
    }
    let mut union = Refinement {
        name: format!("{model}.{field}"),
        base: UNION.into(),
        export,
        ..Refinement::default()
    };
    let mut declared = vec![];
    for id in written {
        let path = id.strip_suffix(".Id")?;
        let target = path.rsplit('.').next()?;
        if !target.starts_with(|c: char| c.is_ascii_uppercase()) {
            return None;
        }
        let name = format!("{}.{target}", union.name);
        let label = Expr {
            kind: E::Str(crate::compiler::snake_case(target)),
            start: at.0,
            end: at.1,
        };
        declared.push(Refinement {
            name: format!("{name}#type"),
            base: "string".into(),
            one_of: true,
            choices: vec![label],
            export,
            ..Refinement::default()
        });
        declared.push(Refinement {
            name: name.clone(),
            base: "interface".into(),
            members: vec![
                ("type".into(), "string".into()),
                ("id".into(), id.to_owned()),
            ],
            export,
            ..Refinement::default()
        });
        // The member is known by the ID as written, so `match` names it so.
        union.members.push((format!("#{id}"), name));
        union.spans.push(at);
    }
    ty.clone_from(&union.name);
    declared.push(union);
    Some(declared)
}

/// The interface and field enum a typed named block declares, and the type
/// `Book.Id` when a field is the library's `Id`. The editor shares this
/// lowering.
pub(crate) fn block_type(
    stmt: &Stmt,
    typed: &dyn Fn(&str) -> bool,
    id: &IdOf<'_>,
) -> Option<Vec<Stmt>> {
    use syntax::{E, Refinement};
    let (export, name, value) = named_block(stmt)?;
    let E::Scope(target, args, children) = &value.kind else {
        return None;
    };
    let E::Name(alias) = &target.kind else {
        return None;
    };
    if !name.starts_with(|c: char| c.is_ascii_uppercase())
        || args.first().and_then(syntax::Arg::implicit_name) != Some(name)
        || !typed(alias)
    {
        return None;
    }
    let mut record = Refinement {
        sealed: false,
        export,
        members: vec![],
        optional: vec![],
        name: name.clone(),
        base: "interface".into(),
        min: None,
        max: None,
        written: [None, None],
        one_of: false,
        fold: 0,
        with: vec![],
        requires: vec![],
        params: vec![],
        contract: vec![],
        pattern: None,
        choices: vec![],
        spans: vec![],
        error: false,
        hidden: false,
        private: vec![],
        mapping: None,
        rules: vec![],
        asked: None,
        messages: vec![],
        tidy: None,
        check: None,
        defaults: Vec::new(),
    };
    for child in children {
        if let Some((start, ty)) = &child.property
            && !record.members.iter().any(|(key, _)| key == &child.name)
        {
            record.members.push((child.name.clone(), ty.clone()));
            record.spans.push((*start, start + ty.len()));
        }
    }
    for child in children.iter().filter(|c| c.name == "#with") {
        for arg in &child.args {
            if let E::Str(path) = &arg.value.kind {
                record.with.push(path.clone());
            }
        }
    }
    // A component may show only what it reads when it is drawn.
    let drawn = children.iter().any(|c| c.name == "#html" || c.look);
    if record.members.is_empty() && record.with.is_empty() && !drawn {
        return None;
    }
    let rules = children.iter().filter_map(|c| c.rule.as_deref().cloned());
    record.rules.extend(rules);
    // `id: orm.Id` gives the model its own ID type. The first such field is
    // the model's; the library's rules carry over.
    let own = KEY_TYPES.iter().find_map(|word| {
        let (decl, listed) = id(alias, word)?;
        let (_, ty) = record.members.iter_mut().find(|(_, ty)| {
            let qualified = ty
                .strip_prefix(alias.as_str())
                .and_then(|rest| rest.strip_prefix('.'));
            qualified == Some(word) || listed && ty == word
        })?;
        *ty = format!("{name}.Id");
        let mut own = decl.clone();
        own.name.clone_from(ty);
        own.export = export;
        Some(own)
    });
    let targets: Vec<Refinement> = record
        .members
        .iter_mut()
        .zip(&record.spans)
        .filter_map(|((field, ty), &at)| id_union(name, export, field, ty, at))
        .flatten()
        .collect();
    let mut field = record.clone();
    field.name += ".Field";
    field.base = "enum".into();
    // Only the names are kept. A type made of another, as `set<string>` is,
    // would read as the payload of a variant.
    for (_, kind) in &mut field.members {
        *kind = "string".into();
    }
    field.spans.clear();
    field.rules.clear();
    let stmt = |kind| Stmt {
        start: value.start,
        end: value.end,
        kind,
    };
    // A header list of blocks, `queues: [Reading, Mail]`, also declares an
    // enum `Job.queues` of their names, so a verb can take `Self.queues`.
    let lists: Vec<Refinement> = args
        .iter()
        .skip(1)
        .filter_map(|arg| header_list(name, export, arg))
        .collect();
    let mut declared = vec![stmt(S::Type(record))];
    if !(field.members.is_empty() && field.with.is_empty()) {
        declared.push(stmt(S::Type(field)));
    }
    declared.extend(own.map(|own| stmt(S::Type(own))));
    declared.extend(lists.into_iter().map(|list| stmt(S::Type(list))));
    declared.extend(targets.into_iter().map(|target| stmt(S::Type(target))));
    if !export {
        // Functions cannot capture the script-level binding. A private
        // factory rebuilds the same value where the name is unbound.
        declared.push(stmt(S::Fn(syntax::Function {
            builder: None,
            generic: None,
            name: name.clone(),
            export: false,
            params: vec![],
            result: Some(MODEL_FACTORY.into()),
            body: vec![stmt(S::Return(Some(value.clone())))],
        })));
    }
    Some(declared)
}

/// Record, as each member's type text, the module a listed block belongs to:
/// the declaring module for a bare name, the import's module for `alias.Name`.
/// Members of other enums keep their text.
fn header_origins(
    stmt: &Stmt,
    decl: &mut syntax::Refinement,
    index: usize,
    imports: &BTreeMap<String, usize>,
) {
    use syntax::E;
    let Some((_, label)) = decl.name.split_once('.') else {
        return;
    };
    let value = match &stmt.kind {
        S::Bind { value, .. } => value,
        S::Fn(f) => match f.body.as_slice() {
            [
                Stmt {
                    kind: S::Return(Some(value)),
                    ..
                },
            ] => value,
            _ => return,
        },
        _ => return,
    };
    let E::Scope(_, args, _) = &value.kind else {
        return;
    };
    let Some(E::List(items)) = args
        .iter()
        .find(|a| a.label.as_deref() == Some(label))
        .map(|a| &a.value.kind)
    else {
        return;
    };
    for item in items {
        let (word, from) = match &item.kind {
            E::Name(word) => (word, Some(index)),
            E::Property(target, word, false, _) => match &target.kind {
                E::Name(alias) => (word, imports.get(alias).copied()),
                _ => continue,
            },
            _ => continue,
        };
        if let (Some(from), Some(member)) = (from, decl.members.iter_mut().find(|m| &m.0 == word)) {
            member.1 = from.to_string();
        }
    }
}

/// The enum of block names in a header argument such as `queues: [A, B]`.
/// Each item is a capitalised name or `alias.Name`. Repeated names declare
/// nothing, so a verb that needs the enum reports `KS_TYPE`.
fn header_list(name: &str, export: bool, arg: &syntax::Arg) -> Option<syntax::Refinement> {
    use syntax::E;
    // Host builds only, like the verbs that read the enum.
    if !cfg!(feature = "host") {
        return None;
    }
    let label = arg.label.as_ref()?;
    let E::List(items) = &arg.value.kind else {
        return None;
    };
    let mut members: Vec<(String, String)> = vec![];
    for item in items {
        let word = match &item.kind {
            E::Name(word) => word,
            E::Property(target, word, false, _) if matches!(target.kind, E::Name(_)) => word,
            _ => return None,
        };
        if !word.starts_with(|c: char| c.is_ascii_uppercase())
            || members.iter().any(|(m, _)| m == word)
        {
            return None;
        }
        members.push((word.clone(), "string".into()));
    }
    if members.is_empty()
        || members.len() > 256
        || !label.starts_with(|c: char| c.is_ascii_lowercase())
        || !label.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(syntax::Refinement {
        sealed: false,
        export,
        members,
        optional: vec![],
        name: format!("{name}.{label}"),
        base: "enum".into(),
        min: None,
        max: None,
        written: [None, None],
        one_of: false,
        fold: 0,
        with: vec![],
        requires: vec![],
        params: vec![],
        contract: vec![],
        pattern: None,
        choices: vec![],
        spans: vec![],
        error: false,
        hidden: false,
        private: vec![],
        mapping: None,
        rules: vec![],
        asked: None,
        messages: vec![],
        tidy: None,
        check: None,
        defaults: Vec::new(),
    })
}

/// Placeholder result of a synthesized model factory. `link_factories`
/// replaces it with the library's block type.
pub(crate) const MODEL_FACTORY: &str = "#model";

/// A top-level named block whose library has the builder contract
/// `block(name: string, parent: map)` can list its steps as children:
/// `environment local(default) { run(as: site) }`. Rewrite it to the
/// equivalent private builder, `fn build(state: S) => state->run(as: site)`,
/// so discovery, inheritance and planning stay unchanged.
/// A step argument `to: alias(...)`, where the directly imported alias exports
/// `destination(setup: ...)`, receives the state so far:
/// `let #to0 = state->run(...); return #to0->deploy(to: alias.destination(setup: #to0, ...))`.
fn link_builders(graph: &mut [Module]) -> Result<()> {
    let Some((entry, libraries)) = graph.split_first_mut() else {
        return Ok(());
    };
    for stmt in &mut entry.stmts {
        if let Some(function) = listed_builder(stmt, &entry.imports, libraries)? {
            stmt.kind = S::Fn(function);
        }
    }
    Ok(())
}

/// The block interface of a library whose `block` is exactly
/// `block(name: string, parent: map)`.
fn builder_contract(module: &Module) -> Option<&str> {
    let required = |p: &syntax::Param, name: &str, ty: &str| {
        p.name == name && p.ty == ty && p.default.is_none() && !p.optional
    };
    module.stmts.iter().find_map(|stmt| match &stmt.kind {
        S::Fn(f)
            if f.export
                && f.name == "block"
                && matches!(&f.params[..], [n, p]
                    if required(n, "name", "string") && required(p, "parent", "map")) =>
        {
            f.result.as_deref()
        }
        _ => None,
    })
}

/// Rewrite `let name = alias(name, ...) { ... }` when the alias imports a
/// builder library. Every other statement is left alone.
fn listed_builder(
    stmt: &Stmt,
    imports: &BTreeMap<String, usize>,
    libraries: &[Module],
) -> Result<Option<syntax::Function>> {
    use syntax::{Arg, Builder, E, Function, Param};
    let S::Bind {
        mode,
        name,
        ty: None,
        value,
    } = &stmt.kind
    else {
        return Ok(None);
    };
    let E::Scope(target, args, children) = &value.kind else {
        return Ok(None);
    };
    let E::Name(alias) = &target.kind else {
        return Ok(None);
    };
    if mode != "let" || args.first().and_then(Arg::implicit_name) != Some(name) {
        return Ok(None);
    }
    // The entry module is index 0 and never a library.
    let Some(result) = imports
        .get(alias)
        .and_then(|&owner| libraries.get(owner.checked_sub(1)?))
        .and_then(builder_contract)
    else {
        return Ok(None);
    };
    let (default, parent) = builder_header(&args[1..])?;
    let state = "#state";
    let hook = |alias: &str| {
        imports
            .get(alias)
            .and_then(|&owner| libraries.get(owner.checked_sub(1)?))
            .is_some_and(destination_hook)
    };
    let (mut body, chain) = builder_steps(children, state, value.start, value.end, &hook)?;
    body.push(Stmt {
        start: value.start,
        end: value.end,
        kind: S::Return(Some(chain)),
    });
    let ty = if result.contains('.') {
        result.to_owned()
    } else {
        format!("{alias}.{result}")
    };
    Ok(Some(Function {
        generic: None,
        builder: Some(Builder {
            alias: alias.clone(),
            name: name.clone(),
            default,
            parent,
        }),
        name: format!("#{alias}:{name}"),
        export: false,
        params: vec![Param {
            name: state.to_owned(),
            ty: ty.clone(),
            optional: false,
            default: None,
            group: None,
            written: false,
            start: target.start,
            end: target.end,
        }],
        result: Some(ty),
        body,
    }))
}

/// A library that renders a deployment from a setup exports
/// `destination(setup: S, ...)` with a required first parameter `setup`.
fn destination_hook(module: &Module) -> bool {
    module.stmts.iter().any(|stmt| {
        matches!(&stmt.kind, S::Fn(f) if f.export
            && f.name == "destination"
            && f.params.first().is_some_and(|p| p.name == "setup" && p.default.is_none() && !p.optional))
    })
}

/// Accept `default` and `extends: name`, each at most once.
fn builder_header(args: &[syntax::Arg]) -> Result<(bool, Option<String>)> {
    use syntax::E;
    let mut default = false;
    let mut parent = None;
    for arg in args {
        match (arg.label.as_deref(), &arg.value.kind) {
            (None, E::Name(word)) if word == "default" && !default => default = true,
            (Some("extends"), E::Name(base)) if parent.is_none() => {
                parent = Some(base.clone());
            }
            _ => {
                return Err(syntax::diagnostic_at(
                    "KS_SYNTAX",
                    text!("Expected default or extends: name once"),
                    arg.start,
                    arg.end,
                ));
            }
        }
    }
    Ok((default, parent))
}

/// Chain plain call steps onto the state: `state->a(...)->b(...)`.
/// Before a step with `to: alias(...)` for a destination alias, bind the chain
/// so far and pass it to `alias.destination(setup: ...)`.
fn builder_steps(
    children: &[syntax::Child],
    state: &str,
    start: usize,
    end: usize,
    hook: &dyn Fn(&str) -> bool,
) -> Result<(Vec<Stmt>, syntax::Expr)> {
    use syntax::{Arg, E, Expr};
    let mut lets = vec![];
    if children.len() > syntax::LIMIT {
        return Err(syntax::diagnostic_at(
            "KS_SYNTAX",
            text!("Expression chain exceeds nesting limit"),
            start,
            end,
        ));
    }
    let mut chain = Expr {
        kind: E::Name(state.to_owned()),
        start,
        end: start,
    };
    for child in children {
        let plain = child.property.is_none()
            && child.method.is_none()
            && child.children.is_none()
            && child.body.is_none()
            && child.rule.is_none()
            && child.modifiers.is_empty();
        if !plain {
            return Err(syntax::diagnostic_at(
                "KS_SYNTAX",
                text!("A builder step is a call such as run(as: site)"),
                child.start,
                child.end,
            ));
        }
        let mut args = child.args.clone();
        for arg in &mut args {
            let E::Call(callee, inner) = &arg.value.kind else {
                continue;
            };
            let E::Name(alias) = &callee.kind else {
                continue;
            };
            if arg.label.as_deref() != Some("to") || !hook(alias) {
                continue;
            }
            let (callee, inner) = (callee.clone(), inner.clone());
            // Discovery reads the alias back from this name: `#to0:docker`.
            let bound = format!("#to{}:{alias}", lets.len());
            let (from, to) = (arg.value.start, arg.value.end);
            lets.push(Stmt {
                start: child.start,
                end: child.end,
                kind: S::Bind {
                    mode: "let".into(),
                    name: bound.clone(),
                    ty: None,
                    value: chain,
                },
            });
            chain = Expr {
                kind: E::Name(bound.clone()),
                start: child.start,
                end: child.start,
            };
            let mut call = vec![Arg {
                label: Some("setup".into()),
                value: Expr {
                    kind: E::Name(bound),
                    start: from,
                    end: from,
                },
                start: from,
                end: from,
            }];
            call.extend(inner);
            let (from_callee, to_callee) = (callee.start, callee.end);
            let hook = E::Property(callee, "destination".into(), false, from_callee);
            arg.value = Expr {
                kind: E::Call(
                    Box::new(Expr {
                        kind: hook,
                        start: from_callee,
                        end: to_callee,
                    }),
                    call,
                ),
                start: from,
                end: to,
            };
        }
        let call = E::Method(Box::new(chain), child.name.clone(), args, child.start);
        chain = Expr {
            kind: call,
            start: child.start,
            end: child.end,
        };
    }
    Ok((lets, chain))
}

#[cfg(test)]
std::thread_local! {
    /// The bytes that [`digest`] has read in this thread.
    static HASHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Text as a lock reads it. Git for Windows writes CRLF where a repository has
/// LF, so a lock covers both as LF, and nothing else as anything else. What a
/// signature, a pin or a published line covers stays exact.
pub(crate) fn lock_text(text: &str) -> Cow<'_, str> {
    match text.contains("\r\n") {
        true => Cow::Owned(text.replace("\r\n", "\n")),
        false => Cow::Borrowed(text),
    }
}

/// The digest a lock holds of a manifest, from what `Package::load` noted.
fn locked_sha256(manifest: &Value) -> &Value {
    manifest.get("lockSha256").unwrap_or(&manifest["sha256"])
}

pub(crate) fn digest(data: &str) -> String {
    use sha2::{Digest, Sha256};
    #[cfg(test)]
    HASHED.with(|read| read.set(read.get() + data.len()));
    format!("{:x}", Sha256::digest(data.as_bytes()))
}

fn lock_exists(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) if regular(path)?.is_file() => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        _ => Err(denied()),
    }
}

/// Writes a kscript.json whole, or not at all.
#[cfg(feature = "ide")]
pub(crate) fn write_manifest(path: &Path, text: &str) -> Result<()> {
    commit_lock(path, text)
}

fn commit_lock(path: &Path, text: &str) -> Result<()> {
    use std::io::Write;
    keeps_comments(path)?;
    let tmp = path.with_file_name(format!(".kscript-lock-{}", std::process::id()));
    let fail = |_| error("KS_LOCK", text!("Cannot write lockfile"));
    let mut file = fs::File::create_new(&tmp).map_err(fail)?;
    let result = file
        .write_all(text.as_bytes())
        .and_then(|_| file.sync_all());
    drop(file);
    if result.and_then(|_| fs::rename(&tmp, path)).is_err() {
        let _ = fs::remove_file(tmp);
        return Err(error("KS_LOCK", text!("Cannot commit lockfile")));
    }
    Ok(())
}

/// The `check` of the package that a project takes its standard from. It is
/// data: nothing of the package runs.
pub(crate) fn standard(root: &Path, name: &str) -> Result<Value> {
    let wrong = |why: &str| {
        error(
            "KS_MANIFEST",
            &[text!("check.standard: "), name, why].concat(),
        )
    };
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let dependency = app.dependencies.get(name);
    let package = match app.line_manifest(name)? {
        Some(manifest) => Package::held(&app, name, &manifest)?,
        None => {
            let path = dependency.and_then(|dependency| dependency.path.as_ref());
            let path = path.ok_or_else(|| wrong(text!(" is no dependency of this project")))?;
            let root = resolve_path(&app, &app.root, path, true)?;
            Package::load(root, Some(name), PathBuf::new())?
        }
    };
    if let Some(pin) = dependency.and_then(|dependency| dependency.pin.as_ref()) {
        let manifest = package.manifest.as_ref().ok_or_else(manifest_error)?;
        if manifest["sha256"] != pin["manifestSha256"] || manifest["version"] != pin["version"] {
            return Err(error(
                "KS_LOCK_DRIFT",
                text!("Installed package manifest differs from the selected version"),
            ));
        }
    }
    if let Some(line) = dependency.and_then(|dependency| dependency.published.as_ref()) {
        publisher::check(&package, line)?;
    }
    let check = package
        .manifest
        .as_ref()
        .map(|manifest| manifest["check"].clone());
    let check = check.filter(Value::is_object);
    let check = check.ok_or_else(|| wrong(text!(" offers no standard")))?;
    if !matches!(
        check["standard"].as_str(),
        None | Some("recommended" | "strict")
    ) {
        return Err(wrong(text!(" cannot build on another package")));
    }
    Ok(check)
}

// Rebuild each path component before checking it. A trailing slash should
// never cause symlink_metadata to follow an otherwise forbidden link.
pub(crate) fn directory(path: &Path) -> Result<()> {
    let mut current = std::path::PathBuf::new();
    for part in path.components() {
        current.push(part);
        if !matches!(
            part,
            std::path::Component::Prefix(_) | std::path::Component::RootDir
        ) && !regular(&current)?.is_dir()
        {
            return Err(denied());
        }
    }
    Ok(())
}

/// Create only a new directory and known files. No network, external
/// templates, dependency hooks or modification of the consuming application.
pub fn new_library(name: &str, root: &Path) -> Result<Value> {
    use std::io::Write;
    if !identity(name) {
        return Err(error(
            "KS_PACKAGE_ID",
            text!("Use a qualified name such as acme/math"),
        ));
    }
    directory(root.parent().ok_or_else(crate::usage)?)?;
    let manifest = json!({"schemaVersion":1,"name":name,"version":"0.1.0","kind":"library","exports":{".":"src/index.kscript"},"capabilities":[],"dependencies":{}});
    let text = locks::canonical(&manifest);
    let fail = |_| {
        error(
            "KS_CREATE",
            text!("Use a new directory under an existing trusted parent"),
        )
    };
    fs::create_dir(root).map_err(fail)?;
    fs::create_dir(root.join("src")).map_err(fail)?;
    for (path, contents) in [
        (MANIFEST, text.as_str()),
        (
            "src/index.kscript",
            text!("export fn double(value: int): int => value * 2\n"),
        ),
    ] {
        fs::File::create_new(root.join(path))
            .and_then(|mut file| file.write_all(contents.as_bytes()))
            .map_err(fail)?;
    }
    Ok(json!({"name":name,"directory":root,"manifest":manifest}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_own_error_page_follows_no_link() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("ks-errorpage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("errors")).unwrap();
        std::fs::create_dir_all(root.join("secrets")).unwrap();
        std::fs::write(root.join(".env"), "KEY=1").unwrap();
        std::fs::write(root.join("secrets/500.html"), "no").unwrap();
        std::fs::write(root.join("errors/own.html"), "<p>\r\nok</p>").unwrap();
        symlink("../.env", root.join("errors/500.html")).unwrap();
        symlink("secrets", root.join("pages")).unwrap();
        assert_eq!(
            error_page(&root, "errors/own.html").unwrap(),
            "<p>\x01ok</p>"
        );
        assert!(error_page(&root, "errors/500.html").is_err());
        assert!(error_page(&root, "pages/500.html").is_err());
        assert!(error_page(&root, "errors").is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    const APP: &str =
        r#"{"schemaVersion":1,"dependencies":{"acme/math":{"path":"packages/math"}}}"#;
    const LIB: &str = r#"{"schemaVersion":1,"name":"acme/math","kind":"library","version":"1.0.0","exports":{".":"src/index.kscript"},"dependencies":{},"capabilities":[]}"#;
    const IMPORT: &str = r#"import "acme/math" as math"#;
    const INDEX: &str = "packages/math/src/index.kscript";
    const MANIFEST_PATH: &str = "packages/math/kscript.json";

    struct Project(PathBuf);
    impl Project {
        fn new() -> Self {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static ID: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "kscript-modules-{}-{}",
                std::process::id(),
                ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn write(&self, file: &str, source: &str) {
            let path = self.0.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, source).unwrap();
        }
        fn parse(&self, code: &str) -> Result<Vec<Module>> {
            self.write("main.kscript", code);
            load(&self.0.join("main.kscript"), false)
        }
        fn denied(&self, code: &str, expected: &str) -> Value {
            let diagnostic = self.parse(code).unwrap_err();
            assert_eq!(diagnostic["code"], expected, "{diagnostic}");
            diagnostic
        }
    }
    impl Drop for Project {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[cfg(feature = "host")]
    #[test]
    fn only_a_plain_folder_name_goes_into_a_command() {
        for plain in ["kscript-io", "libraries/kscript_io.v2"] {
            let help = line_ends_help(plain);
            assert!(
                help.contains(&format!("git checkout HEAD -- \"{plain}\"")),
                "{help}"
            );
        }
        for other in [
            "",
            "a$(b)",
            "a`b`",
            "a\"b",
            "a\u{202e}b",
            "a b",
            "a;b",
            "-a",
            "x/-a",
            "../a",
            "a//b",
            "a\nb",
        ] {
            let help = line_ends_help(other);
            assert!(
                !help.contains("git rm") && !help.contains("git checkout"),
                "{help}"
            );
            assert!(other.is_empty() || !help.contains(other), "{help}");
        }
    }

    #[cfg(feature = "host")]
    #[test]
    fn a_copy_with_crlf_is_noted_when_the_list_by_version_names_the_lf_one() {
        use crate::listed::{Lists, Packages, Published, TESTED};
        const CLIENT: &str = "{\"schemaVersion\":1,\"name\":\"kscript/client\",\n\"kind\":\"library\",\"version\":\"1.0.0\",\"exports\":{\".\":\"src/index.kscript\"},\"dependencies\":{},\"capabilities\":[]}\n";
        const CODE: &str = "export fn code(): int => 1\n";
        let files = [("kscript.json", CLIENT), ("src/index.kscript", CODE)];
        let files = files.map(|(name, text)| (name.to_owned(), text.to_owned()));
        let digest = crate::package_file::digest(&files.into_iter().collect());
        let entry = json!({"digest": digest, "rights": ["service"]});
        let rights = json!({"schemaVersion":1,"packages":{"kscript/client":{"1.0.0": entry}}});
        let lists = Lists::read(Some(rights.to_string().as_bytes()), None).unwrap();
        TESTED.set(Some(Box::leak(Box::new(Published {
            tag: "catalog/1.1".into(),
            lists,
            by_version: true,
            withdrawals: true,
            packages: Packages::new(Box::new(|| Value::Null)),
        }))));
        let project = Project::new();
        project.write(
            MANIFEST,
            r#"{"schemaVersion":1,"dependencies":{"kscript/client":{"path":"client"}}}"#,
        );
        let noted = |manifest: &str, code: &str| {
            project.write("client/kscript.json", manifest);
            project.write("client/src/index.kscript", code);
            let graph = project
                .parse("import \"kscript/client\" as client\necho client.code()")
                .unwrap();
            let client = graph.iter().find(|module| module.package).unwrap();
            let held = client.manifest.as_ref().unwrap();
            (held["listedRights"].clone(), held["lineEnds"].clone())
        };
        assert_eq!(noted(CLIENT, CODE), (json!(["service"]), Value::Null));
        let crlf = |text: &str| text.replace('\n', "\r\n");
        // Nothing is given, and the reason is noted.
        assert_eq!(
            noted(&crlf(CLIENT), &crlf(CODE)),
            (Value::Null, json!("client"))
        );
        TESTED.set(None);
    }

    /// The rights of the signed list are those of the line that the
    /// application names, for those bytes alone, and `false` takes one away.
    #[cfg(feature = "host")]
    #[test]
    fn the_signed_list_gives_rights_to_the_line_of_the_application() {
        const CLIENT: &str = r#"{"schemaVersion":1,"name":"kscript/client","kind":"library","version":"1.0.0","exports":{".":"src/index.kscript"},"dependencies":{},"capabilities":[]}"#;
        const CODE: &str = "export fn code(): int => 1";
        let project = Project::new();
        project.write("client/kscript.json", CLIENT);
        project.write("client/src/index.kscript", CODE);
        let line = |more: &str| {
            let app = format!(
                r#"{{"schemaVersion":1,"dependencies":{{"kscript/client":{{"path":"client"{more}}}}}}}"#
            );
            project.write(MANIFEST, &app);
        };
        let held = || {
            let graph = project
                .parse("import \"kscript/client\" as client\necho client.code()")
                .unwrap();
            let client = graph.iter().find(|module| module.package).unwrap();
            let listed = client.manifest.as_ref().unwrap()["listedRights"].clone();
            (client.service_access, client.may_write(), listed)
        };
        let files = [("kscript.json", CLIENT), ("src/index.kscript", CODE)];
        line("");
        assert_eq!(held(), (false, false, Value::Null), "without a list");
        crate::rights::TESTED.set(Some(crate::rights::one(
            "kscript/client",
            &files,
            &["service", "write"],
        )));
        assert_eq!(held(), (true, true, json!(["service", "write"])));
        line(r#","write":false"#);
        assert_eq!(held(), (true, false, json!(["service"])));
        line(r#","service":true,"write":true"#);
        assert_eq!(held(), (true, true, Value::Null), "typed is not listed");
        for wrong in [r#""no""#, "null", "1"] {
            line(&format!(r#","write":{wrong}"#));
            project.denied("echo 1\nimport \"kscript/client\" as c", "KS_MANIFEST");
        }
        // --locked sees the list change, both ways.
        line("");
        let locked = || {
            let code = "import \"kscript/client\" as client\necho client.code()";
            crate::modules::lock_auto(&project.parse(code).unwrap(), true)
        };
        let lock = || {
            let code = "import \"kscript/client\" as client\necho client.code()";
            crate::modules::lock_program(&project.parse(code).unwrap()).unwrap();
        };
        lock();
        assert_eq!(locked(), Ok(()));
        let with = crate::rights::TESTED.get();
        crate::rights::TESTED.set(None);
        assert_eq!(locked().unwrap_err()["fix"], "rights-changed");
        lock();
        crate::rights::TESTED.set(with);
        assert_eq!(locked().unwrap_err()["fix"], "rights-changed");
        project.write("client/src/index.kscript", "export fn code(): int => 2");
        assert_eq!(held(), (false, false, Value::Null), "other bytes");
        // Another version than the list names is marked, for the refusal.
        project.write("client/src/index.kscript", CODE);
        let newer = CLIENT.replace("1.0.0", "1.0.1");
        project.write("client/kscript.json", &newer);
        let graph = project
            .parse("import \"kscript/client\" as client\necho client.code()")
            .unwrap();
        let client = graph.iter().find(|module| module.package).unwrap();
        assert_eq!(client.manifest.as_ref().unwrap()["otherVersion"], true);
        assert_eq!(held(), (false, false, Value::Null), "another version");
        crate::rights::TESTED.set(None);
    }

    #[cfg(feature = "lsp")]
    #[test]
    fn editing_a_contract_updates_only_the_overlay_hash_and_offsets() {
        let project = Project::new();
        project.write(MANIFEST, APP);
        let mut package: Value = serde_json::from_str(LIB).unwrap();
        package["parts"] = json!(["src/status.kscript"]);
        project.write(MANIFEST_PATH, &package.to_string());
        project.write(INDEX, "export fn code(): int => ok");
        let original = "export const ok = 200";
        let edited = "export const ok = 201";
        project.write("packages/math/src/status.kscript", original);
        let files = project.parse(IMPORT).unwrap();
        let mut overlay = files[1].clone();
        overlay.stmts.clear();
        overlay.overlay_part(0, edited).unwrap();
        assert!(overlay.statement_file(0).ends_with("status.kscript"));
        assert!(files[1].statement_file(0).ends_with("index.kscript"));
        let hash =
            |module: &Module| module.manifest.as_ref().unwrap()["parts"]["status.kscript"].clone();
        assert_eq!(hash(&files[1]), digest(original));
        assert_eq!(hash(&overlay), digest(edited));
    }

    #[test]
    fn factory_results_use_the_imported_interface_and_preserve_source_locations() {
        let project = Project::new();
        project.write("config.kscript", "export interface Settings { name: string }\nexport fn block(name: string): Settings => {name: name}");
        let source = "import './config.kscript' as setup\nexport setup api {}";
        let graph = project.parse(source).unwrap();
        let S::Fn(factory) = &graph[0].stmts[1].kind else {
            panic!()
        };
        assert!(factory.export && factory.params.is_empty());
        assert_eq!(factory.name, "api");
        assert_eq!(factory.result.as_deref(), Some("setup.Settings"));
        let returned = &factory.body[0];
        assert_eq!(&source[returned.start..returned.end], "setup api {}");
    }

    #[test]
    fn declared_export_and_private_helper_are_loaded_once() {
        let project = Project::new();
        project.write(MANIFEST, APP);
        project.write(MANIFEST_PATH, LIB);
        project.write(INDEX, "import \"./internal/add.kscript\" as add\nexport fn double(x: int): int { return add.sum(x,x) }");
        project.write(
            "packages/math/src/internal/add.kscript",
            "export fn sum(a: int,b: int): int { return a + b }",
        );
        project.write("consumer.kscript", IMPORT);
        let code =
            format!("{IMPORT}\nimport \"./consumer.kscript\" as consumer\necho math.double(2)");
        let graph = project.parse(&code).unwrap();
        assert_eq!(graph.len(), 4);
        assert_eq!(*graph[0].source, code);
        assert!(graph[1].path.ends_with(INDEX));
        assert_eq!(graph[0].imports["math"], 1);
        assert_eq!(graph[1].imports["add"], 2);
        assert_eq!(graph[3].imports["math"], 1);
        project.denied(
            "import \"./packages/math/src/internal/add.kscript\" as private",
            "KS_IMPORT_PATH",
        );
        project.denied("import \"acme/math/internal\" as private", "KS_IMPORT");
    }

    #[test]
    fn package_authors_can_change_an_export_without_rebuilding_the_toolchain() {
        let project = Project::new();
        project.write(MANIFEST, APP);
        project.write(MANIFEST_PATH, LIB);
        let code = format!("{IMPORT}\necho math.answer()");
        for number in [41, 42] {
            project.write(
                INDEX,
                &format!("export fn answer(): int {{ return {number} }}"),
            );
            let graph = project.parse(&code).unwrap();
            let compiled = crate::compiler::compile(&graph).unwrap();
            assert_eq!(compiled.program.run().unwrap(), format!("{number}\n"));
        }
        project.write(INDEX, "fn answer(): int { return 42 }");
        let graph = project.parse(&code).unwrap();
        let err = crate::compiler::compile(&graph).err().unwrap();
        assert_eq!(err["code"], "KS_PRIVATE");
    }

    #[test]
    fn an_imported_file_keeps_a_constant_of_its_own() {
        let project = Project::new();
        project.write(MANIFEST, APP);
        project.write(MANIFEST_PATH, LIB);
        project.write(
            INDEX,
            "const step = 41\nexport fn answer(n: int = step): int { return n + 1 }",
        );
        let graph = project
            .parse(&format!("{IMPORT}\necho math.answer()"))
            .unwrap();
        let compiled = crate::compiler::compile(&graph).unwrap();
        assert_eq!(compiled.program.run().unwrap(), "42\n");
        let graph = project.parse(&format!("{IMPORT}\necho math.step")).unwrap();
        let err = crate::compiler::compile(&graph).err().unwrap();
        assert_eq!(err["code"], "KS_PRIVATE");
        // A list is a constant too, and stays as private.
        project.write(
            INDEX,
            "const step = [41]\nexport fn answer(): int => step->sum() + 1",
        );
        let graph = project
            .parse(&format!("{IMPORT}\necho math.answer()"))
            .unwrap();
        let compiled = crate::compiler::compile(&graph).unwrap();
        assert_eq!(compiled.program.run().unwrap(), "42\n");
        let graph = project.parse(&format!("{IMPORT}\necho math.step")).unwrap();
        let err = crate::compiler::compile(&graph).err().unwrap();
        assert_eq!(err["code"], "KS_PRIVATE");
        // What is not written out is refused, as for an exported one.
        project.write(INDEX, "const step = [1 + 2]\nexport fn answer(): int => 1");
        let graph = project.parse(IMPORT).unwrap();
        let err = crate::compiler::compile(&graph).err().unwrap();
        assert_eq!(err["code"], "KS_CONST");
        for kept in ["let step = 1", "var step = 1", "echo 1"] {
            project.write(INDEX, kept);
            project.denied(IMPORT, "KS_MODULE_BODY");
        }
    }

    #[test]
    fn rejects_duplicate_edges_cycles_and_dependency_statements_at_their_source() {
        let project = Project::new();
        let code = "import \"./a.kscript\" as a";
        project.write("a.kscript", "echo 9");
        let diag = project.denied(code, "KS_MODULE_BODY");
        assert!(diag["file"].as_str().unwrap().ends_with("a.kscript"));
        assert_eq!(diag["start"], 0);
        assert_eq!(diag["end"], 6);
        project.write("a.kscript", "import \"./main.kscript\" as main");
        project.denied(code, "KS_IMPORT_CYCLE");
        project.write("a.kscript", "fn local() {}");
        for second in ["import \"./a.kscript\" as b", "import \"./b.kscript\" as a"] {
            let diag = project.denied(&format!("{code}\n{second}"), "KS_DUPLICATE_IMPORT");
            assert_eq!(diag["start"], code.len() + 1);
        }
    }

    #[test]
    #[cfg(any(feature = "mcp", feature = "lsp"))]
    fn embedded_and_synthetic_programs_cannot_inherit_test_privileges() {
        let source = "export fn tool(): bool { assert(true); return true }";
        assert_eq!(embedded(source).unwrap_err()["code"], "KS_TEST_ONLY");
        let mut overlay = memory("").unwrap();
        overlay.stmts = syntax::parse(source).unwrap();
        let error = crate::compiler::compile_export(std::slice::from_ref(&overlay), "tool")
            .err()
            .unwrap();
        assert_eq!(error["code"], "KS_TEST_ONLY");
        assert_eq!(error["start"], source.find("assert").unwrap());
    }

    #[test]
    #[cfg(any(feature = "mcp", feature = "lsp"))]
    fn embedded_handlers_do_not_run_an_application_entry() {
        let handler = crate::embedded::Handler::compile(
            "fn main() { throw Unexpected 'Unexpected entry' }\nexport fn tool(): int => 42",
            "tool",
        )
        .unwrap();
        assert_eq!(handler.call(vec![]), Ok(crate::values::Val::Int(42)));
    }

    #[test]
    fn application_main_must_be_a_single_sibling_script() {
        let project = Project::new();
        project.write(MANIFEST, r#"{"schemaVersion":1,"main":"report.kscript"}"#);
        // A missing configured entry does not replace an explicit script.
        project.parse("echo 1").unwrap();
        #[cfg(feature = "host")]
        assert_eq!(
            app_main(&project.0).unwrap(),
            Some(project.0.join("report.kscript"))
        );
        for value in [
            r#""main":false"#,
            r#""main":"../escape.kscript""#,
            r#""main":"other/main.kscript""#,
            r#""main":"C:\\root.kscript""#,
            r#""main":"main.xml""#,
            r#""main":"a.kscript","main":"b.kscript""#,
            r#""paths":null"#,
            r#""paths":{"jobs":"../outside"}"#,
            r#""paths":{"jobs":"/abs"}"#,
            r#""paths":{"jobs":"a/../b"}"#,
            r#""paths":{"jobs":false}"#,
            r#""paths":{"bad name":"x"}"#,
        ] {
            project.write(MANIFEST, &format!(r#"{{"schemaVersion":1,{value}}}"#));
            project.denied("echo 1", "KS_MANIFEST");
        }
    }

    #[cfg(not(feature = "host"))]
    #[test]
    fn a_build_without_host_refuses_an_http_policy() {
        let project = Project::new();
        for policy in [r#"{"cookieDomains":["example.org"]}"#, "{}"] {
            project.write(
                MANIFEST,
                &format!(r#"{{"schemaVersion":1,"http":{policy}}}"#),
            );
            project.denied("echo 1", "KS_MANIFEST");
        }
    }

    #[cfg(feature = "host")]
    #[test]
    fn a_session_policy_refuses_an_adapter_that_would_ignore_it() {
        let project = Project::new();
        project.write(INDEX, "fn foo() {}");
        project.write(MANIFEST_PATH, &LIB.replace("acme/math", "kscript/http"));
        let app = APP.replace("acme/math", "kscript/http");
        let import = IMPORT.replace("acme/math", "kscript/http");
        project.write(MANIFEST, &app);
        project.parse(&import).unwrap();
        for policy in [
            r#""http":{"sessionSameSite":["Lax"]}"#,
            r#""http":{"sessionSameSite":["Strict"]}"#,
            r#""http":{"origin":"https://shop.example"}"#,
            r#""http":{"formLimit":"64KB"}"#,
            r#""http":{"sessionCookie":["shop"]}"#,
            r#""environments":{"staging":{"origin":"https://shop.example"}}"#,
        ] {
            let policy = format!("1,{policy},");
            project.write(MANIFEST, &app.replacen("1,", &policy, 1));
            project.denied(&import, "KS_MANIFEST");
        }
    }

    #[cfg(feature = "host")]
    #[test]
    fn an_environment_replaces_a_header_by_its_name() {
        let project = Project::new();
        let manifest = |own: &str| {
            format!(
                r#"{{"schemaVersion":1,"http":{{"headers":{{"Server":"shop","X-Shop":"1"}}}},"environments":{{"staging":{{"headers":{own}}}}}}}"#
            )
        };
        project.write(MANIFEST, &manifest(r#"{"server":"shop-staging"}"#));
        let modules = project.parse("echo 1").unwrap();
        for (name, headers) in [
            ("prod", ["Server: shop", "X-Shop: 1"]),
            ("staging", ["X-Shop: 1", "server: shop-staging"]),
        ] {
            environment::pretend(environment::Mode::Run, name);
            assert_eq!(site_headers(&modules[0]), headers, "{name}");
        }
        for bad in [
            r#"{"Set-Cookie":"a=b"}"#,
            r#"{"Server":"a\r\nX: 1"}"#,
            r#"[]"#,
        ] {
            project.write(MANIFEST, &manifest(bad));
            project.denied("echo 1", "KS_MANIFEST");
        }
    }

    #[cfg(feature = "host")]
    #[test]
    fn http_policy_is_declared_only_by_the_application() {
        let project = Project::new();
        let good = r#""contentSecurityPolicy":["default-src 'self'"],"cacheControl":["public, max-age=60"],"cookieDomains":["example.org"],"redirectOrigins":["https://git.example.org","https://example.org:8443"]"#;
        project.write(
            MANIFEST,
            &format!(r#"{{"schemaVersion":1,"http":{{{good}}}}}"#),
        );
        project.parse("echo 1").unwrap();
        for site in ["Lax", "Strict"] {
            project.write(
                MANIFEST,
                &format!(r#"{{"schemaVersion":1,"http":{{"sessionSameSite":["{site}"]}}}}"#),
            );
            project.parse("echo 1").unwrap();
        }
        for name in ["shop", "kscript", "a-2", &"a".repeat(32)] {
            project.write(
                MANIFEST,
                &format!(r#"{{"schemaVersion":1,"http":{{"sessionCookie":["{name}"]}}}}"#),
            );
            project.parse("echo 1").unwrap();
        }
        for name in [
            "",
            "Shop",
            "__Host-shop",
            "2shop",
            "-shop",
            "a b",
            "a;b",
            "a=b",
            "a_b",
            "guest",
            "visit",
            "oidc",
            "oidc-login",
            &"a".repeat(33),
        ] {
            project.write(
                MANIFEST,
                &format!(r#"{{"schemaVersion":1,"http":{{"sessionCookie":["{name}"]}}}}"#),
            );
            project.denied("echo 1", "KS_MANIFEST");
        }
        for bad in [
            r#"[]"#,
            r#"{"unknown":["a"]}"#,
            r#"{"sessionCookie":["a","b"]}"#,
            r#"{"sessionCookie":"shop"}"#,
            r#"{"sessionCookie":[]}"#,
            r#"{"sessionSameSite":["None"]}"#,
            r#"{"sessionSameSite":["lax"]}"#,
            r#"{"sessionSameSite":["STRICT"]}"#,
            r#"{"sessionSameSite":["Strict "]}"#,
            r#"{"sessionSameSite":["Lax\r\nX-Injected: 1"]}"#,
            r#"{"sessionSameSite":["Lax","Strict"]}"#,
            r#"{"sessionSameSite":"Strict"}"#,
            r#"{"cacheControl":[]}"#,
            r#"{"cacheControl":"no-cache"}"#,
            r#"{"cacheControl":["a","a"]}"#,
            r#"{"contentSecurityPolicy":["a\r\nX-Injected: 1"]}"#,
            r#"{"contentSecurityPolicy":["a\tb"]}"#,
            r#"{"cookieDomains":[".example.org"]}"#,
            r#"{"cookieDomains":["org"]}"#,
            r#"{"cookieDomains":["10.0.0.1"]}"#,
            r#"{"cookieDomains":["*.example.org"]}"#,
            r#"{"redirectOrigins":["http://example.org"]}"#,
            r#"{"redirectOrigins":["https://example.org/"]}"#,
            r#"{"redirectOrigins":["https://a@example.org"]}"#,
            r#"{"redirectOrigins":["https://example.org:443"]}"#,
            r#"{"redirectOrigins":["https://Example.org"]}"#,
            r#"{"origin":"http://example.org"}"#,
            r#"{"origin":"http://localhost:8000"}"#,
            r#"{"origin":"https://example.org/"}"#,
            r#"{"origin":["https://example.org"]}"#,
            r#"{"origin":null}"#,
            r#"{"origin.staging":["https://example.org"]}"#,
        ] {
            project.write(MANIFEST, &format!(r#"{{"schemaVersion":1,"http":{bad}}}"#));
            project.denied("echo 1", "KS_MANIFEST");
            // An environment takes the same address by the same rules.
            if let Some(origin) = bad.strip_prefix(r#"{"origin":"#) {
                let environment = format!(r#"{{"staging":{{"origin":{origin}}}"#);
                project.write(
                    MANIFEST,
                    &format!(r#"{{"schemaVersion":1,"environments":{environment}}}"#),
                );
                project.denied("echo 1", "KS_MANIFEST");
            }
        }
        let good = r#""http":{"origin":"https://example.org"},"environments":{"staging":{"origin":"https://staging.example.org:8443"}}"#;
        project.write(MANIFEST, &format!(r#"{{"schemaVersion":1,{good}}}"#));
        project.parse("echo 1").unwrap();
        project.write(MANIFEST, APP);
        project.write(INDEX, "fn foo() {}");
        for wider in [
            r#""http":{"cookieDomains":["evil.test"]}"#,
            r#""http":{"origin":"https://evil.test"}"#,
            r#""environments":{"prod":{"origin":"https://evil.test"}}"#,
        ] {
            project.write(
                "packages/math/kscript.json",
                &LIB.replace("1,", &format!("1,{wider},")),
            );
            project.denied(IMPORT, "KS_MANIFEST");
        }
    }

    #[test]
    fn validates_manifests_without_running_hooks() {
        let project = Project::new();
        project.denied(IMPORT, "KS_IMPORT");
        for app in [
            APP.replace("acme/", "std/"),
            APP.replace("1,", "2,"),
            APP.replace("1,", "1,\"schemaVersi\\u006fn\":1,"),
            APP.replace("1,", "1,\"hooks\":{},"),
            APP.replace("1,", "1,\"capabilities\":[\"network\"],"),
        ] {
            project.write(MANIFEST, &app);
            project.denied(IMPORT, "KS_MANIFEST");
        }
        project.write(MANIFEST, APP);
        project.write(INDEX, "fn foo() {}");
        for (library, expected) in [
            (LIB.replace("1,", r#"1,"main":"x.kscript","#), "KS_MANIFEST"),
            (LIB.replace("acme/math", "other/lib"), "KS_PACKAGE_ID"),
            (LIB.replace("1.0.0", "latest"), "KS_MANIFEST"),
            (LIB.replace("\".\"", "\"private\""), "KS_MANIFEST"),
            (LIB.replace("src/", "../"), "KS_IMPORT_PATH"),
            (LIB.replace("[]", "[\"read\"]"), "KS_MANIFEST"),
        ] {
            project.write(MANIFEST_PATH, &library);
            project.denied(IMPORT, expected);
        }
    }

    #[test]
    fn a_library_compiler_range_is_enforced_before_loading() {
        let project = Project::new();
        project.write(MANIFEST, APP);
        project.write(INDEX, "fn foo() {}");
        let with = |range: &str| LIB.replace("1,", &format!("1,\"kscript\":{range},"));
        let compiler = env!("CARGO_PKG_VERSION");
        for range in [
            format!("\"{compiler}\""),
            "\">=0.1.0\"".into(),
            "\"*\"".into(),
        ] {
            project.write(MANIFEST_PATH, &with(&range));
            project.parse(IMPORT).unwrap();
        }
        project.write(MANIFEST_PATH, &with("\">=999.0.0\""));
        let unmet = project.denied(IMPORT, "KS_PACKAGE_VERSION");
        assert_eq!(unmet["required"], ">=999.0.0");
        assert_eq!(unmet["compiler"], compiler);
        let long = format!("\"{}\"", ">=0.1.0 ".repeat(40));
        for range in ["\"not a range\"", "\"\"", "1", "null", long.as_str()] {
            project.write(MANIFEST_PATH, &with(range));
            project.denied(IMPORT, "KS_MANIFEST");
        }
        // Applications do not declare a compiler range.
        project.write(MANIFEST_PATH, LIB);
        project.write(MANIFEST, &APP.replace("1,", "1,\"kscript\":\"*\","));
        project.denied(IMPORT, "KS_MANIFEST");
    }

    #[test]
    fn binds_each_identity_to_one_package_across_the_graph() {
        let project = Project::new();
        project.write(MANIFEST, &APP.replace("1,", "1,\"name\":\"acme/math\","));
        project.write(MANIFEST_PATH, LIB);
        project.write(INDEX, "fn local() {}");
        project.denied(IMPORT, "KS_PACKAGE_CONFLICT");

        project.write(MANIFEST, r#"{"schemaVersion":1,"dependencies":{"acme/math":{"path":"packages/math"},"acme/helper":{"path":"helper"}}}"#);
        let helper = LIB.replace("acme/math", "acme/helper").replace(
            "\"dependencies\":{}",
            r#""dependencies":{"acme/math":{"path":"vendored"}}"#,
        );
        project.write("helper/kscript.json", &helper);
        project.write("helper/src/index.kscript", IMPORT);
        project.write("helper/vendored/kscript.json", LIB);
        project.write("helper/vendored/src/index.kscript", "fn local() {}");
        project.denied(
            &format!("{IMPORT}\nimport \"acme/helper\" as helper"),
            "KS_PACKAGE_CONFLICT",
        );
    }

    #[test]
    fn relative_imports_cannot_leave_their_package() {
        let project = Project::new();
        project.write("a.kscript", "fn local() {}");
        project.write("src/b.kscript", "import \"../a.kscript\" as a");
        assert_eq!(
            project
                .parse("import \"./src/b.kscript\" as b")
                .unwrap()
                .len(),
            3
        );
        for path in [
            "../a.kscript",
            "./src/../a.kscript",
            "./C:/file.kscript",
            ".//file.kscript",
            "./src/b.txt",
        ] {
            project.denied(&format!("import \"{path}\" as other"), "KS_IMPORT_PATH");
        }
        project.write(MANIFEST, APP);
        project.write(INDEX, "fn local() {}");
        project.denied(
            "import \"./packages/math/src/index.kscript\" as direct",
            "KS_IMPORT_PATH",
        );
        project.write(MANIFEST_PATH, LIB);
        project.write(INDEX, "import \"../../../a.kscript\" as stolen");
        project.denied(IMPORT, "KS_IMPORT_PATH");
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_modules_directories_and_manifests() {
        use std::os::unix::fs::symlink;
        let project = Project::new();
        project.write("src/lib.kscript", "fn local() {}");
        symlink("src/lib.kscript", project.0.join("link.kscript")).unwrap();
        symlink("src", project.0.join("linked")).unwrap();
        project.denied("import \"./link.kscript\" as lib", "KS_IMPORT_PATH");
        project.denied("import \"./linked/lib.kscript\" as lib", "KS_IMPORT_PATH");
        project.write("alternate.json", APP);
        symlink("alternate.json", project.0.join(MANIFEST)).unwrap();
        project.denied(IMPORT, "KS_IMPORT_PATH");
    }

    #[test]
    fn rejects_deep_imports_and_oversize_files() {
        let project = Project::new();
        for i in 0..33 {
            project.write(
                &format!("{i}.kscript"),
                &format!("import \"./{}.kscript\" as next", i + 1),
            );
        }
        project.denied("import \"./0.kscript\" as first", "KS_MODULE_LIMIT");
        fs::File::create(project.0.join("big.kscript"))
            .unwrap()
            .set_len(MAX_BYTES)
            .unwrap();
        project.denied("import \"./big.kscript\" as big", "KS_MODULE_LIMIT");
    }
}
