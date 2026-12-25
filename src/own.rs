//! A library's own program: `kscript/desktop` shows its windows with one. It
//! has a channel beside `--service`, so an application with a window can use a
//! database too. Only the owner's code can call it (`OWNERS`), and the compiler
//! writes the program's name. `own/none.rs` stands in for it in a program that
//! has no such call.
use crate::{
    gc::Shared,
    problems::Listed,
    process,
    refinement::Rule,
    runtime::Place,
    service::Service,
    system::Checked,
    values::{Val, ordered},
    words,
};
use std::{
    cell::{Cell, RefCell},
    ffi::OsString,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Whether this program was built with it.
pub const HERE: bool = true;
/// Each package that has a program, and the program's name.
pub const OWNERS: [(&str, &str); 1] = [("kscript/desktop", "desktop")];
/// A window program loads fonts and a graphics driver before it answers.
const FIRST: Duration = Duration::from_secs(30);
const NEXT: Duration = Duration::from_secs(5);
/// A window stays open for as long as a person likes.
const PATIENT: Duration = Duration::from_secs(100 * 365 * 24 * 60 * 60);
/// Guarded calls inside guarded calls. Each takes some of the native stack.
const NESTED: usize = 32;

/// What a program with windows needs to find the screen, its fonts and the
/// person's language. An ordinary provider gets none of these.
const LINUX: [&str; 9] = [
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "XDG_RUNTIME_DIR",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_TYPE",
    "DBUS_SESSION_BUS_ADDRESS",
    "HOME",
    "LANG",
];
const LINUX_PREFIXES: [&str; 2] = ["XCURSOR_", "LC_"];
const WINDOWS: [&str; 8] = [
    "SystemRoot",
    "windir",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "TEMP",
    "TMP",
];

fn passed(name: &str) -> bool {
    if cfg!(windows) {
        WINDOWS.iter().any(|known| known.eq_ignore_ascii_case(name))
    } else if cfg!(target_os = "macos") {
        false
    } else {
        LINUX.contains(&name) || LINUX_PREFIXES.iter().any(|p| name.starts_with(p))
    }
}

fn environment() -> Vec<(OsString, OsString)> {
    std::env::vars_os()
        .filter(|(name, _)| name.to_str().is_some_and(passed))
        .collect()
}

/// The program that started this one shows its windows: a packaged app. What
/// this one says goes to the standard error, as the frames have the output.
#[cfg(feature = "own")]
static PARENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "own")]
pub fn parent() -> bool {
    PARENT.load(std::sync::atomic::Ordering::Relaxed)
}

/// `desktop=-` is that program. Without its frames nobody would answer.
#[cfg(feature = "own")]
fn started(path: &str) -> Checked<bool> {
    let framed =
        std::env::var_os(crate::system::FRAMES.0).is_some_and(|v| v == crate::system::FRAMES.1);
    if path == "-" && !framed {
        return Err("KS_GRANT");
    }
    PARENT.store(path == "-", std::sync::atomic::Ordering::Relaxed);
    Ok(path == "-")
}

/// Only the runtime of a built program can be packaged.
#[cfg(not(feature = "own"))]
fn started(_: &str) -> Checked<bool> {
    Ok(false)
}

#[derive(Default)]
pub struct Own {
    /// Without a path it is the one that started this program.
    program: Option<(&'static str, Option<PathBuf>)>,
    service: Service,
    /// It answered once. Another one would know nothing of the open windows,
    /// so none is started in its place.
    begun: bool,
}

impl Own {
    /// Takes `NAME=PATH` for one of `OWNERS`. False when it names none.
    pub fn grant(&mut self, value: &str) -> Checked<bool> {
        let Some((name, path)) = value.split_once('=') else {
            return Ok(false);
        };
        let Some((_, name)) = OWNERS.iter().find(|(_, known)| *known == name) else {
            return Ok(false);
        };
        if self.program.is_some() {
            return Err("KS_GRANT");
        }
        let path = match started(path)? {
            true => None,
            false => Some(process::grant(path)?),
        };
        self.program = Some((name, path));
        Ok(true)
    }

    pub fn within(&self, folder: &Path) -> bool {
        let program = self.program.as_ref();
        let path = program.and_then(|(_, path)| path.as_ref());
        path.is_some_and(|path| path.starts_with(folder))
    }

    /// Whether the program was there and is not any more.
    pub fn gone(&mut self) -> bool {
        self.begun && self.service.ended()
    }

    /// Sends one request. With `wait` the answer has all the time there is.
    pub fn call(
        &mut self,
        name: &str,
        fields: &Val,
        wait: bool,
        until: Option<Instant>,
    ) -> Checked<Val> {
        let path = match &self.program {
            Some((known, path)) if *known == name => path.as_deref(),
            _ => return Err("KS_GRANT"),
        };
        if self.begun && self.service.ended() {
            return Err("KS_SERVICE");
        }
        let limit = match (wait, self.begun) {
            (true, _) => PATIENT,
            (_, false) => FIRST,
            _ => NEXT,
        };
        let limit = Instant::now() + limit;
        let deadline = until.map_or(limit, |until| until.min(limit));
        let reply = self.service.own(path, environment, fields, deadline)?;
        self.begun = true;
        Ok(reply.value())
    }
}

type Told = (String, String);
type Explain = dyn Fn(&str, Option<String>, &[Place], &Listed) -> Told;

thread_local! {
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    /// How the command words a failure. A built program has only its code.
    static EXPLAIN: RefCell<Option<Box<Explain>>> = const { RefCell::new(None) };
}

/// Gives a failure its message for the window and its text for the terminal.
#[allow(dead_code)]
pub fn explain(with: impl Fn(&str, Option<String>, &[Place], &Listed) -> Told + 'static) {
    EXPLAIN.set(Some(Box::new(with)));
}

pub struct Level(());

impl Drop for Level {
    fn drop(&mut self) {
        DEPTH.set(DEPTH.get() - 1);
    }
}

/// One more guarded call.
pub fn enter() -> Checked<Level> {
    crate::system::alone()?;
    if DEPTH.get() >= NESTED {
        return Err("KS_VALUE_LIMIT");
    }
    DEPTH.set(DEPTH.get() + 1);
    Ok(Level(()))
}

fn answer(ok: bool, rest: impl IntoIterator<Item = (String, Val)>) -> Val {
    let fields = [("ok".to_owned(), Val::Bool(ok))];
    Val::Map(Shared::new(ordered(fields.into_iter().chain(rest))))
}

/// What `hostGuard` returns for a call that ended well.
pub fn worked(value: Val) -> Val {
    answer(true, [("value".to_owned(), value)])
}

/// Whether nothing can go on after this one.
pub fn fatal(code: &str) -> bool {
    matches!(
        code,
        "KS_MEMORY" | "KS_CANCELLED" | "KS_STACK" | "KS_INSTRUCTION"
    ) || crate::system::check_run().is_err()
        || code == "KS_SERVICE" && crate::system::own_gone()
}

/// What `hostGuard` returns for a call that failed, which the terminal is told
/// in full. The places start where it failed.
pub fn failed(
    code: &str,
    message: Option<String>,
    places: &[Place],
    problems: Listed,
    rules: &[Rule],
) -> Val {
    let told = EXPLAIN.with_borrow(|explain| {
        explain
            .as_ref()
            .map(|explain| explain(code, message.clone(), places, &problems))
    });
    let (short, text) = told.unwrap_or_else(|| {
        let place = places.first().copied().unwrap_or_default();
        let text = match &message {
            Some(message) => words::uncaught(rules, message, places, &problems),
            None => words::stopped(code, place, &problems),
        };
        (message.unwrap_or_else(|| code.to_owned()), text)
    });
    crate::runtime::report(format_args!("{text}"));
    let text = |text: &str| Val::Str(text.into());
    answer(
        false,
        [
            ("code".to_owned(), text(code)),
            ("message".to_owned(), text(&short)),
        ],
    )
}
