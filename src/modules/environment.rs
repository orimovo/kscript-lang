//! Which environment runs, and what it gives the application's settings. The
//! CLI chooses it once. The compiler asks for the committed layers and hands
//! the `.env` files to the running program: a built program has none.
use super::{Module, Result, error, has_manifest, lock_exists, read};
use crate::json::json;
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};

pub(crate) type Lines = BTreeMap<String, String>;

/// Profiles of the CLI itself. They stay valid names without a declaration.
const PROFILES: [&str; 4] = ["prod", "dev", "local", "ci"];
/// Never chosen without being named.
const GUARDED: [&str; 2] = ["prod", "production"];
/// Largest `.env` file.
const MAX_FILE: u64 = 64 * 1024;

#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) enum Mode {
    /// Nothing runs: every environment is checked and no `.env` file is read.
    #[default]
    Check,
    Run,
    Build,
    Test,
}

/// The environment one program runs in.
#[derive(Clone, Default)]
pub(crate) struct Chosen {
    pub(crate) name: Option<String>,
    /// A code: see `why`.
    pub(crate) reason: &'static str,
    /// The variables `env(set:)` gives.
    pub(crate) set: Lines,
    /// What `config({..})` gives.
    pub(crate) config: Option<Value>,
    /// The setup starts services, which `config({..})` configures too.
    pub(crate) services: bool,
    /// The file `env(file:)` names instead of `.env.NAME`.
    pub(crate) file: Option<String>,
}

#[cfg(feature = "ide")]
impl Chosen {
    pub(crate) fn none() -> Self {
        Self {
            reason: "none",
            ..Self::default()
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct State {
    mode: Mode,
    asked: Option<(String, &'static str)>,
    chosen: Option<(PathBuf, Chosen)>,
    // The launch setups of the project, as `kscript run --list` has them.
    setups: Value,
    // Lines that cannot be read, by name, with their file and line number.
    broken: BTreeMap<String, (String, usize)>,
    // The digest of each `.env` file as this process first read it.
    #[cfg(feature = "ide")]
    first: BTreeMap<PathBuf, String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Values of the application that are part of its source.
pub(crate) struct Layer {
    /// Shown to whoever asks where a value came from.
    pub(crate) from: String,
    /// Where the values sit in kscript.json, or nothing for `config({..})`.
    pub(crate) pointer: Option<String>,
    pub(crate) values: Value,
    /// It may also hold values for the services the launch setup starts.
    pub(crate) shared: bool,
}

#[derive(Default)]
pub(crate) struct Sources {
    pub(crate) chosen: Chosen,
    pub(crate) layers: Vec<Layer>,
    /// Layers of environments that do not run now. They are checked too.
    pub(crate) others: Vec<Layer>,
}

/// What this thread knows of the project, for `adopt` on another one.
#[cfg(feature = "ide")]
pub(crate) fn share() -> State {
    STATE.with_borrow(State::clone)
}

#[cfg(feature = "ide")]
pub(crate) fn adopt(state: State) {
    STATE.set(state);
}

pub(crate) fn mode(mode: Mode) {
    STATE.with_borrow_mut(|s| s.mode = mode);
    if mode == Mode::Test {
        crate::settings::testing();
    }
}

/// A built program never reads a `.env` file.
pub(crate) fn building() -> bool {
    STATE.with_borrow(|s| s.mode == Mode::Build)
}

/// The program runs from its source.
pub(crate) fn running() -> bool {
    STATE.with_borrow(|s| s.mode == Mode::Run)
}

/// The name of the environment a program is compiled for, also when only the
/// command line gave one of the CLI's own.
pub(crate) fn current() -> Option<String> {
    STATE.with_borrow(|s| {
        if s.mode == Mode::Test {
            return Some("test".into());
        }
        let asked = || s.asked.as_ref().map(|(name, _)| name);
        let chosen = s.chosen.as_ref().map(|(_, chosen)| &chosen.name);
        chosen.map_or_else(asked, Option::as_ref).cloned()
    })
}

#[cfg(test)]
pub(crate) fn pretend(mode: Mode, name: &str) {
    STATE.with_borrow_mut(|s| {
        s.mode = mode;
        s.chosen = None;
        s.asked = Some((name.to_owned(), "flag"));
    });
}

/// One folder has two spellings on Windows, and through a link anywhere.
fn real(root: &Path) -> PathBuf {
    root.canonicalize().unwrap_or_else(|_| root.to_owned())
}

/// The `config({..})` of the environment chosen for the project at `root`, or
/// nothing while none is chosen.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn decided_config(root: &Path) -> Option<Option<Value>> {
    STATE.with_borrow(|s| {
        let (at, chosen) = s.chosen.as_ref()?;
        (*at == real(root)).then(|| chosen.config.clone())
    })
}

/// `launch` evaluated a declared run environment.
pub(crate) fn decided(root: &Path, chosen: Chosen) {
    STATE.with_borrow_mut(|s| s.chosen = Some((real(root), chosen)));
}

/// What a person reads about a reason code.
fn why(reason: &str) -> &'static str {
    match reason {
        "flag" => "chosen with --env",
        "variable" => "set in KSCRIPT_ENV",
        "dotenv" => "set in .env",
        "file" => "its .env file is here",
        "default" => "marked default",
        "test" => "kscript test",
        _ => "the only one",
    }
}

/// The chosen environment and the code of its reason.
pub(crate) fn chosen() -> Option<(String, &'static str)> {
    STATE.with_borrow(|s| {
        let (_, chosen) = s.chosen.as_ref()?;
        Some((chosen.name.clone()?, chosen.reason))
    })
}

/// One line for a person, on standard error.
pub(crate) fn announce() {
    if let Some((name, reason)) = chosen() {
        crate::runtime::report(format_args!("ENV {name} - {}", why(reason)));
    }
}

#[cfg(feature = "ide")]
pub(crate) fn profile(name: &str) -> bool {
    PROFILES.contains(&name)
}

fn valid(name: &str) -> bool {
    name.len() <= 128 && name != "none" && super::identifier_part(name)
}

/// The `environments` of a kscript.json, checked.
pub(super) fn declared(value: &Value) -> bool {
    let Some(all) = value.as_object().filter(|m| m.len() <= 64) else {
        return false;
    };
    let fields = |name: &String, value: &Value| {
        value.as_object().is_some_and(|fields| {
            fields.iter().all(|(key, value)| match key.as_str() {
                "settings" => value.is_object(),
                "port" => port(value),
                "origin" => super::site::origin(value),
                // Checked with `http.headers`, which these replace by name.
                "headers" => value.is_object(),
                "log" => super::manifest::log_settings(value),
                // Nobody lands in production by leaving out a name.
                "default" => value == true && !guarded(name),
                _ => false,
            })
        })
    };
    all.iter()
        .all(|(name, value)| valid(name) && fields(name, value))
        && all.values().filter(|v| v["default"] == true).count() <= 1
}

pub(super) fn port(value: &Value) -> bool {
    value.as_u64().is_some_and(|p| (1..=65535).contains(&p))
}

/// A choice nobody can make for the reader, with the names to choose from.
pub(super) fn undecided(names: &[String]) -> Value {
    let text = match names {
        [name] => format!("{name} runs only when you name it"),
        _ => format!(
            "More than one environment is possible: {}",
            names.join(", ")
        ),
    };
    let mut found = error("KS_ENV_CHOICE", &text);
    found["names"] = json!(names);
    found
}

fn unknown(name: &str, names: &[String]) -> Value {
    let known = match names {
        [] => "This project declares none".to_owned(),
        _ => format!("Declared: {}", names.join(", ")),
    };
    let mut found = error(
        "KS_ENVIRONMENT",
        &format!("No environment is named {name}. {known}"),
    );
    found["names"] = json!(names);
    found["help"] = json!(format!(
        "Add it under environments in kscript.json, or write a .env.{name} file."
    ));
    found
}

fn names(manifest: Option<&Value>) -> Vec<String> {
    let all = manifest.and_then(|m| m["environments"].as_object());
    all.map(|m| m.keys().cloned().collect()).unwrap_or_default()
}

pub(super) fn has_file(root: &Path, name: &str) -> Result<bool> {
    let file = format!(".env.{name}");
    lock_exists(&root.join(&file)).map_err(|_| unusable(&file))
}

/// Named, because a program that starts without the file starts without its
/// values.
fn unusable(file: &str) -> Value {
    let text =
        format!("{file} must be a plain UTF-8 file of at most 64 KiB, not a link or a folder");
    let mut found = error("KS_SETTING", &text);
    found["reason"] = json!("invalid");
    found["from"] = json!(file);
    found
}

/// Whether a person is there to read what must not reach a log: the errors of
/// the command are a terminal, and nothing says production or continuous
/// integration. What cannot be read counts as saying so.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn watched(root: &Path, words: &[String]) -> bool {
    std::io::IsTerminal::is_terminal(&std::io::stderr())
        && env::var_os("CI").is_none_or(|value| value.is_empty())
        && !shipped(root, words).unwrap_or(true)
}

/// Whether a name of this run is production or `ci`, or a launch setup that
/// takes everything from one of them. Without a name it is the one that a run
/// would take by itself.
#[cfg(all(feature = "host", feature = "ide"))]
fn shipped(root: &Path, words: &[String]) -> Result<bool> {
    let flag = words.iter().skip_while(|word| *word != "--env").nth(1);
    let (mut base, broken) = lines(root, ".env", &Lines::new())?;
    let mut names: Vec<String> = flag.cloned().into_iter().collect();
    names.extend(env::var("KSCRIPT_ENV"));
    names.extend(noted(&mut base, &broken)?);
    STATE.with_borrow(|s| {
        names.extend(s.chosen.as_ref().and_then(|(_, c)| c.name.clone()));
        names.extend(s.asked.as_ref().map(|(name, _)| name.clone()));
    });
    let (list, first) = super::commands::launch_setups(root)?;
    setups(list);
    if names.is_empty() {
        names.extend(first);
    }
    if names.is_empty() {
        names.extend(pick(root, Mode::Run, None, manifest(root)?.as_ref())?.0);
    }
    let bad = |name: &str| guarded(name) || name.eq_ignore_ascii_case("ci");
    Ok(names.iter().any(|name| takes_from(name, bad)))
}

/// Whether KSCRIPT_ENV names production.
#[cfg(feature = "ide")]
pub(crate) fn asks_production() -> bool {
    env::var("KSCRIPT_ENV").is_ok_and(|name| guarded(&name))
}

/// Whether the environment that runs is production, also when a `.env` file
/// or a launch setup chose it.
#[cfg(feature = "ide")]
pub(crate) fn production() -> bool {
    let name = STATE.with_borrow(|s| {
        let chosen = s.chosen.as_ref().and_then(|(_, c)| c.name.clone());
        chosen.or_else(|| s.asked.as_ref().map(|(name, _)| name.clone()))
    });
    name.is_some_and(|name| extends_production(&name))
}

/// Production, or a launch setup that takes everything from it.
#[cfg(feature = "ide")]
fn extends_production(name: &str) -> bool {
    takes_from(name, guarded)
}

/// Whether `name`, or a launch setup it extends, is one of the `wanted`.
#[cfg(feature = "ide")]
fn takes_from(name: &str, wanted: impl Fn(&str) -> bool) -> bool {
    STATE.with_borrow(|s| {
        let setups = s.setups.as_array().map_or(&[][..], Vec::as_slice);
        let mut name = name;
        // One step for each setup is enough, also for a circle.
        for _ in 0..=setups.len() {
            if wanted(name) {
                return true;
            }
            let setup = setups.iter().find(|setup| setup["name"] == name);
            match setup.and_then(|setup| setup["extends"].as_str()) {
                Some(parent) => name = parent,
                None => return false,
            }
        }
        false
    })
}

/// Whether this run fetches no program. A launch setup that takes everything
/// from production is production here too, whatever chose it, and one that
/// cannot be read counts as one.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn fetches_nothing() -> bool {
    let root = STATE.with_borrow(|s| {
        let root = s.chosen.as_ref().map(|(root, _)| root.clone());
        root.filter(|_| s.setups.is_null())
    });
    if let Some(root) = root {
        let Ok((list, _)) = super::commands::launch_setups(&root) else {
            return true;
        };
        setups(list);
    }
    production() || env::var("KSCRIPT_ENV").is_ok_and(|name| extends_production(&name))
}

/// This build reads no launch setups, so any other name can be production.
#[cfg(all(feature = "host", not(feature = "ide")))]
pub(crate) fn fetches_nothing() -> bool {
    let ambient = env::var("KSCRIPT_ENV").ok();
    let names = chosen().map(|(name, _)| name).into_iter().chain(ambient);
    names
        .into_iter()
        .any(|name| !["dev", "local", "ci"].contains(&&*name))
}

/// Whether an environment runs only when a person names it. A name in capitals
/// is none, and whoever writes it means this one.
pub(crate) fn guarded(name: &str) -> bool {
    GUARDED.iter().any(|known| name.eq_ignore_ascii_case(known))
}

/// Whether the program of these words runs in production, asked before it is
/// compiled: another process may do that, and what is for development should
/// not even be prepared. Without a name it is the environment that a run takes.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn heads_for_production(args: &[String]) -> Result<bool> {
    if production() {
        return Ok(true);
    }
    // Behind `--` stand the words of a script, which choose nothing.
    let mut options = args.iter().take_while(|s| *s != "--");
    let flag = options.find(|s| *s == "--env").and(options.next()).cloned();
    // One does not take back the other: a production host stays one.
    let mut names: Vec<String> = flag.into_iter().chain(env::var("KSCRIPT_ENV")).collect();
    let file = args.iter().take(2).find(|s| s.ends_with(".kscript"));
    let root = project(file.map(String::as_str))?;
    let settled = STATE.with_borrow(|s| s.chosen.is_some() || s.asked.is_some());
    let mut unnamed = names.is_empty() && !settled && args.first().is_none_or(|s| s != "test");
    if unnamed {
        let (mut base, broken) = lines(&root, ".env", &Lines::new())?;
        names.extend(noted(&mut base, &broken)?);
        unnamed = names.is_empty();
    }
    if names.iter().any(|name| guarded(name)) {
        return Ok(true);
    }
    if !unnamed && names.iter().all(|name| name == "none") {
        return Ok(false);
    }
    // Only `launch` has read the launch setups, and not for each command.
    if STATE.with_borrow(|s| s.setups.is_null()) {
        let (list, first) = super::commands::launch_setups(&root)?;
        setups(list);
        names.extend(first.filter(|_| unnamed));
    }
    // What cannot be decided is an error of the run itself.
    if names.is_empty()
        && let Ok((name, _)) = pick(&root, Mode::Run, None, manifest(&root)?.as_ref())
    {
        names.extend(name);
    }
    Ok(names.iter().any(|name| extends_production(name)))
}

/// Whether nothing names production: no environment, flag, shell or `.env` of
/// this project. A file that cannot be read may name it.
pub(crate) fn developing(root: &Path) -> bool {
    let shell = env::var("KSCRIPT_ENV").ok();
    let (asked, chosen) = STATE.with_borrow(|s| {
        let chosen = s.chosen.as_ref().and_then(|(_, c)| c.name.clone());
        (s.asked.as_ref().map(|(name, _)| name.clone()), chosen)
    });
    let named: Vec<_> = [shell, asked, chosen].into_iter().flatten().collect();
    if !named.is_empty() {
        return named.iter().all(|name| !guarded(name));
    }
    let file = || {
        let (mut base, broken) = lines(root, ".env", &Lines::new())?;
        noted(&mut base, &broken)
    };
    file().is_ok_and(|name| name.is_none_or(|name| !guarded(&name)))
}

/// Take `--env NAME`, or a `KSCRIPT_ENV` that is not one of the CLI's own
/// profiles, when the project knows that name. A profile's name also names the
/// environment, and `main` goes on to apply the profile.
pub(crate) fn ask(args: &mut Vec<String>, named: &mut bool) -> Result<()> {
    if *named || STATE.with_borrow(|s| s.chosen.is_some() || s.asked.is_some()) {
        return Ok(());
    }
    let ambient = env::var("KSCRIPT_ENV").ok();
    let flag = args.iter().position(|s| s == "--env");
    let (name, reason) = match flag.and_then(|at| args.get(at + 1)) {
        Some(name) => (name.clone(), "flag"),
        None if flag.is_some() => return Err(crate::usage()),
        None => match &ambient {
            Some(name) => (name.clone(), "variable"),
            None => return Ok(()),
        },
    };
    if !PROFILES.contains(&name.as_str()) {
        let root = project(args.get(1).map(String::as_str))?;
        let manifest = manifest(&root)?;
        let names = names(manifest.as_ref());
        let known = valid(&name) && (names.contains(&name) || has_file(&root, &name)?);
        if name != "none" && !known {
            return Err(unknown(&name, &names));
        }
        // The shell of a production host cannot be talked into another one.
        if ambient.as_deref() == Some("prod") {
            return Ok(());
        }
        if let Some(at) = flag {
            args.drain(at..at + 2);
        }
        *named = true;
    } else if let Some(at) = flag {
        // `main` looks for a profile at the end, where every option may stand.
        let pair: Vec<String> = args.drain(at..at + 2).collect();
        let end = args.len() - usize::from(args.last().is_some_and(|s| s == "--locked"));
        args.splice(end..end, pair);
    }
    STATE.with_borrow_mut(|s| s.asked = Some((name, reason)));
    Ok(())
}

#[cfg(feature = "ide")]
/// Keep the launch setups for whoever asks which environments there are.
pub(crate) fn setups(list: Value) {
    STATE.with_borrow_mut(|s| s.setups = list["targets"].clone());
}

#[cfg(feature = "ide")]
/// Take a name only kscript.json declares, for a project that also has launch
/// setups. Says whether it did.
pub(crate) fn plain(manifest: Option<&Value>, name: &str, reason: &'static str) -> bool {
    let known = names(manifest).iter().any(|n| n == name);
    if known {
        STATE.with_borrow_mut(|s| s.asked = Some((name.to_owned(), reason)));
    }
    known
}

fn project(script: Option<&str>) -> Result<PathBuf> {
    let file = script.filter(|s| s.ends_with(".kscript")).map(Path::new);
    let dir = file
        .and_then(Path::parent)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let dir = dir.canonicalize().map_err(|_| super::denied())?;
    Ok(super::project_root(&dir)?.unwrap_or(&dir).to_owned())
}

/// The checked manifest of a project folder, without loading its packages.
fn manifest(root: &Path) -> Result<Option<Value>> {
    if !has_manifest(root)? {
        return Ok(None);
    }
    let app = super::Package::load(root.to_owned(), None, PathBuf::new())?;
    Ok(app.manifest.as_deref().cloned())
}

/// Choose for a program of the project at `root` that starts now, unless
/// `launch` already did.
pub(crate) fn start(root: &Path, manifest: Option<&Value>) -> Result<Chosen> {
    let (mode, asked, known) = STATE.with_borrow(|s| {
        let known = s.chosen.as_ref().filter(|(at, _)| *at == real(root));
        (s.mode, s.asked.clone(), known.map(|(_, c)| c.clone()))
    });
    if let Some(known) = known {
        return Ok(known);
    }
    let (name, reason) = pick(root, mode, asked, manifest)?;
    let chosen = Chosen {
        name,
        reason,
        ..Chosen::default()
    };
    if mode != Mode::Check {
        decided(root, chosen.clone());
    }
    Ok(chosen)
}

/// `none` is a choice too: no environment, and no file of one.
fn named(name: String, reason: &'static str) -> (Option<String>, &'static str) {
    match name.as_str() {
        "none" => (None, "none"),
        _ => (Some(name), reason),
    }
}

fn pick(
    root: &Path,
    mode: Mode,
    asked: Option<(String, &'static str)>,
    manifest: Option<&Value>,
) -> Result<(Option<String>, &'static str)> {
    if mode == Mode::Test {
        return Ok((Some("test".into()), "test"));
    }
    if let Some((name, reason)) = asked {
        return Ok(named(name, reason));
    }
    // A build is for another machine, so files on this one decide nothing.
    if mode != Mode::Run {
        return Ok((None, "none"));
    }
    let names = names(manifest);
    let (mut base, broken) = lines(root, ".env", &Lines::new())?;
    if let Some(name) = noted(&mut base, &broken)? {
        let known = PROFILES.contains(&name.as_str()) || names.contains(&name);
        if name != "none" && (!valid(&name) || !known && !has_file(root, &name)?) {
            return Err(unknown(&name, &names));
        }
        return Ok(named(name, "dotenv"));
    }
    let open: Vec<&String> = names.iter().filter(|n| !guarded(n)).collect();
    let marked = |n: &&String| manifest.is_some_and(|m| m["environments"][*n]["default"] == true);
    let mut here = vec![];
    for name in &open {
        if has_file(root, name)? {
            here.push((*name).clone());
        }
    }
    // The file of one of the CLI's own names is enough where the list has
    // nothing else to choose.
    if open.is_empty() {
        for name in &PROFILES[1..] {
            if has_file(root, name)? {
                here.push((*name).to_owned());
            }
        }
    }
    Ok(match (here.as_slice(), open.iter().copied().find(marked)) {
        ([name], _) => (Some(name.clone()), "file"),
        (_, Some(name)) => (Some(name.clone()), "default"),
        ([], None) => match open.as_slice() {
            [name] if names.len() == 1 => (Some((*name).clone()), "sole"),
            _ => (None, "none"),
        },
        (here, None) => return Err(undecided(here)),
    })
}

/// Everything the settings of `entry` can come from besides the process and
/// the default in the source. Hands the `.env` files to the running program.
pub(crate) fn sources(entry: &Module) -> Result<Sources> {
    let manifest = entry.manifest.as_deref();
    let mode = STATE.with_borrow(|s| s.mode);
    let root = &entry.project.root;
    let chosen = start(root, manifest)?;
    open(root, mode, &chosen)?;
    let mut layers = vec![];
    let mut others = vec![];
    if let Some(values) = &chosen.config {
        layers.push(Layer {
            from: "config".into(),
            pointer: None,
            values: values.clone(),
            shared: chosen.services,
        });
    }
    let all = manifest.and_then(|m| m["environments"].as_object());
    for (name, environment) in all.into_iter().flatten() {
        let Some(values) = environment.get("settings") else {
            continue;
        };
        let layer = Layer {
            from: format!("kscript.json {name}"),
            pointer: Some(format!("/environments/{name}/settings")),
            values: values.clone(),
            shared: false,
        };
        if chosen.name.as_ref() == Some(name) {
            layers.push(layer);
        } else {
            others.push(layer);
        }
    }
    if let Some(values) = manifest.and_then(|m| m.get("settings")) {
        layers.push(Layer {
            from: "kscript.json".into(),
            pointer: Some("/settings".into()),
            values: values.clone(),
            shared: false,
        });
    }
    Ok(Sources {
        chosen,
        layers,
        others,
    })
}

fn open(root: &Path, mode: Mode, chosen: &Chosen) -> Result<()> {
    let mut files: Vec<String> = vec![];
    if matches!(mode, Mode::Run | Mode::Test) {
        if let Some(name) = &chosen.name {
            files.push(chosen.file.clone().unwrap_or(format!(".env.{name}")));
        }
        // A test never depends on what one developer keeps for themselves.
        if mode == Mode::Run {
            files.push(".env".into());
        }
    }
    let (mut read, mut broken, mut below) = (vec![], BTreeMap::new(), Lines::new());
    for file in files.into_iter().rev() {
        let (lines, bad) = lines(root, &file, &below)?;
        // What the nearer file says of a name replaces what this one could not.
        broken.retain(|name, _| !lines.contains_key(name));
        broken.extend(bad.into_iter().map(|(name, at)| (name, (file.clone(), at))));
        below.extend(lines.iter().map(|(k, v)| (k.clone(), v.clone())));
        read.insert(0, (file, lines));
    }
    STATE.with_borrow_mut(|s| s.broken = broken);
    crate::settings::files(read);
    Ok(())
}

/// Every environment of the project, and what is there of each.
pub(crate) fn all(entry: &Module) -> Result<Value> {
    let root = &entry.project.root;
    let mut found: BTreeMap<String, Value> = BTreeMap::new();
    let setups = STATE.with_borrow(|s| s.setups.clone());
    for setup in setups.as_array().into_iter().flatten() {
        let name = setup["name"].as_str().unwrap_or_default();
        found.insert(
            name.into(),
            json!({"from": setup["file"], "default": setup["default"] == true, "extends": setup["extends"]}),
        );
    }
    let manifest = entry.manifest.as_deref();
    for name in names(manifest) {
        let marked = manifest.is_some_and(|m| m["environments"][&name]["default"] == true);
        found
            .entry(name)
            .or_insert_with(|| json!({"from": super::MANIFEST, "default": marked}));
    }
    // A file alone is enough for `--env`. A shared sample is no environment.
    for file in fs::read_dir(root).into_iter().flatten().flatten() {
        let file = file.file_name().to_string_lossy().into_owned();
        let name = file.strip_prefix(".env.").filter(|n| *n != "example");
        if let Some(name) = name.filter(|name| valid(name)) {
            found
                .entry(name.to_owned())
                .or_insert_with(|| json!({"from": file, "default": false}));
        }
    }
    let mut all = vec![];
    for (name, mut environment) in found {
        environment["file"] = json!(has_file(root, &name)?);
        environment["name"] = json!(name);
        all.push(environment);
    }
    Ok(json!(all))
}

/// The environment `.env` names. One that cannot be read must not become
/// another one.
pub(super) fn noted(lines: &mut Lines, broken: &Broken) -> Result<Option<String>> {
    let Some((_, at)) = broken.iter().find(|(name, _)| name == "KSCRIPT_ENV") else {
        return Ok(lines.remove("KSCRIPT_ENV"));
    };
    let text = format!("Line {at} of .env gives KSCRIPT_ENV a value that cannot be read");
    let mut found = error("KS_SETTING", &text);
    found["reason"] = json!("invalid");
    found["from"] = json!(".env");
    found["line"] = json!(at);
    Err(found)
}

/// The file and line of a declared variable that could not be read.
pub(crate) fn unreadable(name: &str) -> Option<(String, usize)> {
    STATE.with_borrow(|s| s.broken.get(name).cloned())
}

#[cfg(feature = "ide")]
/// Every local file the settings can come from.
pub(crate) fn files(entry: &Module) -> Vec<PathBuf> {
    let named = STATE.with_borrow(|s| {
        let (_, chosen) = s.chosen.as_ref()?;
        let file = |name: &String| format!(".env.{name}");
        chosen.file.clone().or(chosen.name.as_ref().map(file))
    });
    let shown = [".env".to_owned(), super::MANIFEST.to_owned()];
    let all = named.into_iter().chain(shown);
    all.map(|file| entry.project.root.join(file)).collect()
}

#[cfg(feature = "ide")]
/// A digest of those files, so that a site notices a change. Never written
/// anywhere.
pub(crate) fn stamp(entry: &Module) -> String {
    let digests = files(entry)
        .iter()
        .map(|file| on_disk(file))
        .collect::<String>();
    super::digest(&digests)
}

/// `stamp` of the files as the program was made from them: a `.env` file that
/// was saved since it was first read counts as it was then.
#[cfg(feature = "ide")]
pub(crate) fn stamp_as_read(entry: &Module) -> String {
    let digest = |file: &PathBuf| {
        let first = STATE.with_borrow(|s| s.first.get(file).cloned());
        first.unwrap_or_else(|| on_disk(file))
    };
    let digests = files(entry).iter().map(digest).collect::<String>();
    super::digest(&digests)
}

/// The digest of one file. One that is not there or cannot be read is empty.
#[cfg(feature = "ide")]
fn on_disk(file: &Path) -> String {
    let found = matches!(lock_exists(file), Ok(true)).then(|| read(file, &mut { MAX_FILE }));
    super::digest(&found.and_then(Result::ok).unwrap_or_default())
}

/// Keeps what was in a file when it was first read.
#[cfg(feature = "ide")]
fn keep(file: PathBuf, text: &str) {
    STATE.with_borrow_mut(|s| {
        s.first.entry(file).or_insert_with(|| super::digest(text));
    });
}

pub(crate) type Broken = Vec<(String, usize)>;

/// Read one `.env` file of the project. `below` holds the names a `${NAME}`
/// may take from the file this one overlays. The shell is never asked.
pub(crate) fn lines(root: &Path, file: &str, below: &Lines) -> Result<(Lines, Broken)> {
    let path = root.join(file);
    if !lock_exists(&path).map_err(|_| unusable(file))? {
        #[cfg(feature = "ide")]
        keep(path, "");
        return Ok(Default::default());
    }
    let text = read(&path, &mut { MAX_FILE }).map_err(|_| unusable(file))?;
    #[cfg(feature = "ide")]
    keep(path, &text);
    Ok(parse(&text, below))
}

pub(crate) fn parse(text: &str, below: &Lines) -> (Lines, Broken) {
    let mut found = Lines::new();
    let mut broken = Broken::new();
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        let line = line.strip_prefix("export ").unwrap_or(line);
        if line.starts_with('#') {
            continue;
        }
        let Some((key, raw)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let known = |name: &str| found.get(name).or_else(|| below.get(name)).cloned();
        match value(raw.trim(), &known).filter(|v| v.len() <= crate::settings::MAX_VALUE) {
            Some(value) => {
                broken.retain(|(name, _)| name != key);
                found.insert(key.into(), value);
            }
            None => {
                found.remove(key);
                broken.push((key.into(), index + 1));
            }
        }
    }
    (found, broken)
}

/// One value: plain, 'as written' or "with \n and ${NAME}".
fn value(raw: &str, known: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let after = |rest: &str| {
        let rest = rest.trim_start();
        rest.is_empty() || rest.starts_with('#')
    };
    if let Some(rest) = raw.strip_prefix('\'') {
        let (value, rest) = rest.split_once('\'')?;
        return after(rest).then(|| value.to_owned());
    }
    let quoted = raw.strip_prefix('"');
    let mut out = String::new();
    let mut rest = quoted.unwrap_or(raw);
    let mut gap = true;
    loop {
        let Some(c) = rest.chars().next() else {
            return quoted.is_none().then(|| out.trim_end().to_owned());
        };
        // A chain of names must not grow past what a value may hold.
        if out.len() > crate::settings::MAX_VALUE {
            return None;
        }
        if let Some(name) = rest.strip_prefix("${") {
            let (name, tail) = name.split_once('}')?;
            out += &known(name)?;
            rest = tail;
            gap = false;
            continue;
        }
        rest = &rest[c.len_utf8()..];
        match c {
            '"' if quoted.is_some() => return after(rest).then_some(out),
            '\\' if quoted.is_some() => {
                let next = rest.chars().next()?;
                rest = &rest[next.len_utf8()..];
                match next {
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    '"' | '\\' | '$' => out.push(next),
                    _ => out.extend(['\\', next]),
                }
            }
            // A comment needs a space before it: `a#b` is a value.
            '#' if quoted.is_none() && gap => return Some(out.trim_end().to_owned()),
            _ => out.push(c),
        }
        gap = c.is_whitespace();
    }
}

#[test]
fn a_dotenv_file_is_data_and_never_reaches_the_shell() {
    let below = Lines::from([("HOST".to_owned(), "db.test".to_owned())]);
    let text = "\u{feff}# note\nexport A=one\nB = 'two # ${A}'\nC=\"x\\ny\" # note\nD=${A}-${HOST}\n\
        E=a#b\nF=plain # note\nG=${PATH}\nH=\"open\nI=\nno line\nJ='a' b\nJ=later\nK=#none\n";
    let (found, broken) = parse(text, &below);
    let expected = [
        ("A", "one"),
        ("B", "two # ${A}"),
        ("C", "x\ny"),
        ("D", "one-db.test"),
        ("E", "a#b"),
        ("F", "plain"),
        ("I", ""),
        ("J", "later"),
        ("K", ""),
    ];
    let found: Vec<_> = found
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(found, expected);
    assert_eq!(broken, [("G".to_owned(), 8), ("H".to_owned(), 9)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_folder_keeps_its_environment_in_every_spelling() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let staging = Chosen {
            name: Some("staging".into()),
            reason: "flag",
            ..Chosen::default()
        };
        mode(Mode::Run);
        // Windows has C:\ and \\?\C:\ for the same folder.
        decided(&root.join("src").join(".."), staging);
        let found = start(&root.canonicalize().unwrap(), None).unwrap();
        assert_eq!(found.name.as_deref(), Some("staging"));
    }
}
