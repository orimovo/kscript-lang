//! What a program's declared settings read while it runs, one declared name at
//! a time. Only `kscript/settings`, or a package the application delegates
//! `settings` to, reaches this. Std alone, because standalone programs compile
//! this file.
use crate::values::Val;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::OsString,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

const DENIED: &str = "KS_GRANT";
/// Most bytes one variable may hold.
pub const MAX_VALUE: usize = 16 * 1024;

type Lines = BTreeMap<String, String>;
/// A value as text, and where it came from.
type Given = Option<(String, String)>;

/// What the running program has, and what a changed one tries beside it.
const SIDES: usize = if cfg!(feature = "ide") { 2 } else { 1 };
type Sides<T> = [Mutex<T>; SIDES];
type Files = Vec<(String, Lines)>;

/// The `.env` files the CLI read, nearest first. A built program has none.
static FILES: Sides<Files> = [const { Mutex::new(Vec::new()) }; SIDES];
/// What each name gave when it was first read. A thread that helps has no
/// rights of its own, and one program sees one value.
static FOUND: Sides<BTreeMap<String, Given>> = [const { Mutex::new(BTreeMap::new()) }; SIDES];
/// Counts the programs this process ran, so no thread keeps an older value.
static TURN: AtomicUsize = AtomicUsize::new(0);
static TESTING: AtomicBool = AtomicBool::new(false);
/// What is wrong with the settings of a program that starts: each message, and
/// the names of each problem.
static FAILED: Sides<Vec<(String, Vec<Lines>)>> = [const { Mutex::new(Vec::new()) }; SIDES];
/// The CLI reports a failure itself. A built program has only its error output.
static TOLD: AtomicBool = AtomicBool::new(true);

thread_local! {
    static KEPT: RefCell<(usize, crate::values::Entries)> = const { RefCell::new((0, crate::values::Entries::new())) };
    #[cfg(feature = "ide")]
    static SIDE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn own<T>(sides: &'static Sides<T>) -> MutexGuard<'static, T> {
    #[cfg(feature = "ide")]
    let side = SIDE.get();
    #[cfg(not(feature = "ide"))]
    let side = 0;
    sides[side].lock().unwrap_or_else(PoisonError::into_inner)
}

/// Forget every value, before another program or test case runs here.
pub fn clear() {
    own(&FOUND).clear();
    own(&FAILED).clear();
    TURN.fetch_add(1, Ordering::Relaxed);
}

/// The files the next program reads.
pub fn files(files: Vec<(String, Lines)>) {
    let same = std::mem::replace(&mut *own(&FILES), files.clone()) == files;
    TOLD.store(false, Ordering::Relaxed);
    // A test asks the program of its project in the middle of a case.
    if !same || !TESTING.load(Ordering::Relaxed) {
        clear();
    }
}

/// What a program read, to go on with it when a changed one does not start.
#[cfg(feature = "ide")]
#[derive(Clone, Default)]
pub struct Held(Files, BTreeMap<String, Given>);

/// From here on this thread tries other values, which the program that runs
/// never sees.
#[cfg(feature = "ide")]
pub fn aside() {
    SIDE.set(1);
}

/// What this thread read.
#[cfg(feature = "ide")]
pub fn hold() -> Held {
    Held(own(&FILES).clone(), own(&FOUND).clone())
}

/// Gives the program that runs these values, and returns those it had.
#[cfg(feature = "ide")]
pub fn restore(held: Held) -> Held {
    let side = SIDE.replace(0);
    let old = hold();
    *own(&FILES) = held.0;
    clear();
    *own(&FOUND) = held.1;
    SIDE.set(side);
    old
}

/// The failures that ended a start.
pub fn failures() -> Vec<(String, Vec<Lines>)> {
    std::mem::take(&mut *own(&FAILED))
}

/// Remember what one block throws, so that a start says everything at once.
fn failed(error: &Val) {
    let text = |fields: &Val, key: &str| match fields {
        Val::Map(fields) => match fields.get(key) {
            Some(Val::Str(text)) => Some(text.to_string()),
            _ => None,
        },
        _ => None,
    };
    let mut problems = vec![];
    if let Val::Map(fields) = error
        && let Some(Val::List(items)) = fields.get("problems")
    {
        for item in items.iter() {
            let names = ["field", "variable", "reason", "from"];
            let named = names
                .iter()
                .filter_map(|k| Some(((*k).into(), text(item, k)?)));
            problems.push(named.collect());
        }
    }
    let found = (text(error, "message").unwrap_or_default(), problems);
    let mut all = own(&FAILED);
    // Every worker finds the same.
    if !all.contains(&found) {
        all.push(found);
    }
}

/// A test case may set values of its own.
pub fn testing() {
    TESTING.store(true, Ordering::Relaxed);
}

/// The value a `.env` file gives a name, and the file. An empty one is none.
pub fn line(name: &str) -> Given {
    own(&FILES).iter().find_map(|(file, lines)| {
        let value = lines.get(name).filter(|v| !v.is_empty())?;
        Some((value.clone(), file.clone()))
    })
}

/// A variable of the shell that no setting can hold.
fn refused(name: &str) -> String {
    let text = format!("{name} of the shell is not UTF-8 text of at most 16 KiB");
    if TOLD.load(Ordering::Relaxed) {
        crate::runtime::report(format_args!("{text}"));
    }
    let names = [
        ("variable", name),
        ("reason", "invalid"),
        ("from", "process"),
    ];
    let names = names.map(|(k, v)| (k.to_owned(), v.to_owned()));
    own(&FAILED).push((text, vec![Lines::from(names)]));
    "KS_SETTING".into()
}

fn find(name: &str, shell: impl Fn(&str) -> Option<OsString>) -> Result<Given, String> {
    if let Some(found) = own(&FOUND).get(name) {
        return Ok(found.clone());
    }
    let ambient = match shell(name).filter(|v| !v.is_empty()) {
        Some(value) => match value.into_string() {
            Ok(value) if value.len() <= MAX_VALUE => Some((value, "process".into())),
            _ => return Err(refused(name)),
        },
        None => None,
    };
    let found = ambient.or_else(|| line(name));
    own(&FOUND).insert(name.into(), found.clone());
    Ok(found)
}

fn kept<T>(use_it: impl FnOnce(&mut crate::values::Entries) -> T) -> T {
    KEPT.with_borrow_mut(|(turn, values)| {
        let now = TURN.load(Ordering::Relaxed);
        if *turn != now {
            values.clear();
            *turn = now;
        }
        use_it(values)
    })
}

/// `shell` gives a variable of the shell that the person who runs the program allowed.
pub fn call(
    name: &str,
    args: &[Val],
    shell: impl Fn(&str) -> Option<OsString>,
) -> Result<Val, String> {
    match (name, args) {
        // The compiler gives the declared names, a `!` before each secret one.
        ("hostSetting", [Val::Str(name), Val::Str(declared)]) => {
            let secret = declared
                .lines()
                .find_map(|d| match d.strip_prefix('!') {
                    Some(d) => (*d == **name).then_some(true),
                    None => (*d == **name).then_some(false),
                })
                .ok_or(DENIED)?;
            Ok(find(name, shell)?.map_or(Val::Null, |(value, from)| {
                let value = Val::Str(value.into());
                let value = if secret { value.hide() } else { value };
                Val::Map(crate::gc::Shared::new(crate::values::Entries::from([
                    ("value".into(), value),
                    ("from".into(), Val::Str(from.into())),
                ])))
            }))
        }
        ("hostSettingKept", [Val::Str(id)]) => {
            Ok(kept(|values| values.get(&**id).cloned()).unwrap_or(Val::Null))
        }
        ("hostSettingKeep", [Val::Str(id), value]) => {
            kept(|values| values.insert(id.to_string(), value.clone()));
            Ok(value.clone())
        }
        ("hostSettingFailed", [error]) => {
            failed(error);
            Ok(Val::Null)
        }
        ("hostSettingReady", []) => {
            let all = own(&FAILED);
            if all.is_empty() {
                return Ok(Val::Null);
            }
            if TOLD.load(Ordering::Relaxed) {
                for (message, _) in all.iter() {
                    crate::runtime::report(format_args!("{message}"));
                }
            }
            Err("KS_SETTING".into())
        }
        ("hostSettingOverride", [Val::Str(id), given @ Val::Map(_)]) => {
            if !TESTING.load(Ordering::Relaxed) {
                return Err("KS_TEST_ONLY".into());
            }
            kept(|values| {
                values.remove(&**id);
                values.insert(format!("test {}", &**id), given.clone());
            });
            Ok(Val::Bool(true))
        }
        _ => Err("KS_TYPE".into()),
    }
}
