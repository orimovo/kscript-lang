//! `kscript serve` takes over a saved change between two requests. A thread
//! looks at the files, compiles beside the program that answers and gives the
//! result to every worker. What does not compile, or lacks a setting, never
//! replaces the program that answers. No built program has this.
use crate::{
    Result, codes, compiler, diagnostic, failures,
    json::json,
    maps::BTreeMap,
    modules::{self, Module, environment},
    settings, slots, sockets, system, vm,
};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub mod page;

/// How often it looks.
const LOOK: Duration = Duration::from_millis(300);
/// An editor may write several files. They count once all are still this long.
const STILL: Duration = Duration::from_millis(150);
/// A file that was missing may be one that nobody looks at.
const RETRY: u32 = 7;
/// Most files of the public folder it looks at.
const PUBLIC: usize = 10_000;
/// The program that ends every worker.
const LAST: u64 = u64::MAX;
/// Where a page asks which version answers.
pub const ADDRESS: &str = "GET /_kscript/reload";

/// A program that can go to another thread.
struct Plain {
    bodies: Vec<vm::Body>,
    strings: Vec<String>,
    slots: Vec<Vec<usize>>,
    rules: Vec<crate::refinement::Rule>,
    places: std::borrow::Cow<'static, str>,
    ahead: vm::Ahead,
}

/// What answers. The first program is not here: each worker has it already.
#[derive(Clone, Default)]
struct Side {
    program: Option<Arc<Plain>>,
    settings: settings::Held,
    rules: Vec<crate::refinement::Rule>,
    places: std::borrow::Cow<'static, str>,
}

#[derive(Default)]
struct State {
    now: Side,
    before: Option<Side>,
    /// A program that ended before it took a request, and why.
    broken: Option<(u64, String)>,
    /// What a page shows until the next good change.
    problem: Option<String>,
}

impl State {
    // Two workers can fail on the same change. Keep the first reason for
    // the newest turn, even if a worker of the old one reports later.
    fn report(&mut self, turn: u64, reason: String) {
        if self.broken.as_ref().is_none_or(|(at, _)| *at < turn) {
            self.broken = Some((turn, reason));
        }
    }

    fn rollback(&mut self, turn: u64) -> Option<(String, Option<Side>)> {
        let (at, reason) = self.broken.take()?;
        // A second report can arrive between taking the first and swapping
        // back. It must not roll back the restored program or stop the site.
        if at != turn {
            return None;
        }
        Some((reason, self.before.take()))
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// The program that answers, counted from 0.
static TURN: AtomicU64 = AtomicU64::new(0);
/// What a page compares. It also changes with a public file and a new start.
static PAGE: AtomicU64 = AtomicU64::new(0);
/// The newest program that a worker waited with.
static READY: AtomicU64 = AtomicU64::new(0);
static ON: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The program this worker runs, and whether it waited for a request yet.
    static MINE: Cell<(u64, bool)> = const { Cell::new((0, false)) };
    static PROGRAM: RefCell<Option<(u64, Rc<vm::Program>)>> = const { RefCell::new(None) };
}

fn state() -> MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether changes are taken over.
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Whether another program answers from now on. A worker asks before it takes
/// a request, never with one in hand.
pub fn turned() -> bool {
    let (mine, waited) = MINE.get();
    let turned = mine != TURN.load(Ordering::Relaxed);
    if !turned && !waited {
        MINE.set((mine, true));
        READY.store(mine, Ordering::Relaxed);
    }
    turned
}

/// Runs the program that answers now. Nothing while it is still the first.
pub fn run() -> Option<std::result::Result<String, vm::Fault>> {
    let (turn, plain) = {
        let state = state();
        let turn = TURN.load(Ordering::Relaxed);
        (turn, state.as_ref()?.now.program.clone())
    };
    MINE.set((turn, false));
    let Some(plain) = plain else {
        PROGRAM.set(None);
        return None;
    };
    let mut held = PROGRAM.take().filter(|(at, _)| *at == turn);
    let (_, program) = held.get_or_insert_with(|| {
        let program = vm::Program {
            bodies: plain.bodies.clone(),
            strings: plain.strings.iter().map(|s| s.as_str().into()).collect(),
            slots: plain.slots.clone(),
            rules: plain.rules.clone(),
            places: plain.places.clone(),
            ahead: plain.ahead.clone(),
        };
        (turn, Rc::new(program))
    });
    let program = Rc::clone(program);
    PROGRAM.set(held);
    Some(program.run())
}

/// What a worker does when a run ends and no request ended with it.
pub enum After {
    /// Run again: another program answers now.
    Again,
    /// The site stops.
    Stop,
    /// It is the end of the site.
    End,
}

pub fn after(code: Option<&str>) -> After {
    if !on() && TURN.load(Ordering::Relaxed) == 0 {
        return After::End;
    }
    let (mine, waited) = MINE.get();
    let turn = || TURN.load(Ordering::Relaxed);
    if turn() == mine {
        // A changed program that ends before it waits for anybody is a
        // mistake, and the one before it goes on.
        if waited || mine == 0 || PROGRAM.with_borrow(Option::is_none) {
            return After::End;
        }
        let failed = crate::runtime::failed();
        let places = failed.as_ref().map(failures::places).unwrap_or_default();
        let at = places
            .first()
            .map(|at| format!("{at} "))
            .unwrap_or_default();
        let kind = failed.as_ref().map(|failed| failed.kind.as_str());
        let code = kind.or(code).unwrap_or("KS_SERVE");
        if let Some(state) = state().as_mut() {
            state.report(mine, format!("{at}{code}"));
        }
        while turn() == mine {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    if turn() == LAST {
        After::Stop
    } else {
        After::Again
    }
}

/// The answer to `ADDRESS`.
pub fn answer() -> String {
    let problem = state().as_ref().and_then(|state| state.problem.clone());
    json!({"version": PAGE.load(Ordering::Relaxed), "problem": problem}).to_string()
}

pub struct Site<'a> {
    pub path: &'a Path,
    pub dev: bool,
    pub locked: bool,
    /// Without it only `stopped` counts.
    pub reload: bool,
    pub modules: &'a [Module],
    pub rules: &'a [crate::refinement::Rule],
    pub places: &'a str,
    /// Whether a person asked the site to stop.
    pub stopped: Option<fn() -> bool>,
}

type Stamps = BTreeMap<PathBuf, Option<crate::files::Stamp>>;

struct Watch {
    path: PathBuf,
    dev: bool,
    locked: bool,
    files: BTreeSet<PathBuf>,
    lock: PathBuf,
    public: Option<PathBuf>,
    /// The text of the program that answers.
    source: String,
    fixed: (String, BTreeMap<PathBuf, (String, bool)>),
    sockets: sockets::Sockets,
    /// What was said last, so a retry does not repeat it.
    told: String,
    retry: bool,
}

/// Looks at the files of a site from here on, on a thread of its own.
pub fn watch(site: Site) -> Result<()> {
    *state() = Some(State {
        now: Side {
            program: None,
            settings: settings::hold(),
            rules: site.rules.to_vec(),
            places: site.places.to_owned().into(),
        },
        ..State::default()
    });
    TURN.store(0, Ordering::Relaxed);
    let started = SystemTime::now().duration_since(UNIX_EPOCH);
    let started = started.map_or(1, |time| time.as_millis() as u64);
    PAGE.store(started, Ordering::Relaxed);
    let (public, sockets, env) = system::shared();
    let mut watch = Watch {
        path: site.path.to_owned(),
        dev: site.dev,
        locked: site.locked,
        files: BTreeSet::new(),
        lock: site.modules[0].root().join(modules::lock_name(site.dev)),
        public,
        source: source(site.modules, environment::stamp_as_read(&site.modules[0])),
        fixed: Module::fixed(site.modules),
        sockets,
        told: String::new(),
        retry: false,
    };
    watch.look_at(site.modules);
    let (reload, stopped, known) = (site.reload, site.stopped, environment::share());
    // Before anybody can see the site, so every later save differs from these.
    let seen = watch.look(reload);
    let look = move || {
        environment::adopt(known);
        settings::aside();
        system::only_env(env);
        watch.run(seen, reload, stopped);
    };
    let thread = std::thread::Builder::new().name("kscript-reload".into());
    thread
        .stack_size(crate::runtime::STACK)
        .spawn(look)
        .map_err(|_| diagnostic("KS_RESOURCE_LIMIT", "Cannot start the reload thread"))?;
    ON.store(reload, Ordering::Relaxed);
    Ok(())
}

/// Every source in the graph and every file of the settings.
fn source(graph: &[Module], settings: String) -> String {
    let sources = graph.iter().map(|m| modules::digest(&m.source));
    let manifest = modules::digest(&graph[0].fingerprint());
    sources.chain([settings, manifest]).collect()
}

fn stamp(path: &Path) -> Option<crate::files::Stamp> {
    path.metadata().ok().map(|meta| crate::files::stamp(&meta))
}

impl Watch {
    /// The files themselves, and the folders in which one may appear.
    fn look_at(&mut self, graph: &[Module]) {
        let mut files: BTreeSet<_> = environment::files(&graph[0]).into_iter().collect();
        let own = graph.iter().flat_map(Module::files);
        files.extend(own.map(Path::to_owned));
        let folders: Vec<_> = files.iter().filter_map(|file| file.parent()).collect();
        let folders: Vec<_> = folders.into_iter().map(Path::to_owned).collect();
        files.extend(folders);
        files.insert(self.lock.clone());
        self.files = files;
    }

    fn sources(&self) -> Stamps {
        let all = self.files.iter();
        all.map(|file| (file.clone(), stamp(file))).collect()
    }

    fn public(&self) -> Stamps {
        let mut found = Stamps::new();
        let mut folders: Vec<_> = self.public.iter().cloned().collect();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let Ok(meta) = entry.metadata() else { continue };
                if found.len() == PUBLIC {
                    return found;
                }
                if meta.is_dir() {
                    folders.push(entry.path());
                }
                found.insert(entry.path(), Some(crate::files::stamp(&meta)));
            }
        }
        found
    }

    /// The stamps of the sources and of the public folder.
    fn look(&self, reload: bool) -> (Stamps, Stamps) {
        match reload {
            true => (self.sources(), self.public()),
            false => Default::default(),
        }
    }

    fn run(&mut self, seen: (Stamps, Stamps), reload: bool, stopped: Option<fn() -> bool>) {
        self.follow(seen, reload, stopped);
        self.swap(LAST, None);
    }

    /// Takes over each save until the site stops.
    fn follow(&mut self, mut seen: (Stamps, Stamps), reload: bool, stopped: Option<fn() -> bool>) {
        // Whether it is time to look. The site stops otherwise.
        let wait = |time: Duration| {
            let until = Instant::now() + time;
            loop {
                let left = until.saturating_duration_since(Instant::now());
                if stopped.is_some_and(|stopped| stopped()) {
                    return false;
                }
                if left.is_zero() {
                    return true;
                }
                std::thread::sleep(left.min(Duration::from_millis(50)));
            }
        };
        // The program was read before the first stamps, so a save may be in
        // them already. The first look reads the text whatever they say.
        let mut unread = reload;
        let mut looks = 0;
        while wait(LOOK) {
            self.go_back();
            looks += 1;
            let again = std::mem::take(&mut unread) || self.retry && looks % RETRY == 0;
            let mut now = self.look(reload);
            if now == seen && !again {
                continue;
            }
            while wait(STILL) {
                let next = self.look(reload);
                if std::mem::replace(&mut now, next) == now {
                    break;
                }
            }
            // A picture or a style changes the page and no program.
            if now.1 != seen.1 {
                PAGE.fetch_add(1, Ordering::Relaxed);
            }
            if now.0 != seen.0 || again {
                let changed = now.0.iter().filter(|(file, at)| {
                    at.is_some() && seen.0.get(*file) != Some(*at) && !file.is_dir()
                });
                let changed = changed.map(|(file, _)| self.shown(file)).next();
                self.attempt(changed.as_deref(), &now.0);
                // The lock may be its own work, and the program has other files.
                let own = [Some(self.lock.as_path()), self.lock.parent()];
                let known = |file: &PathBuf| {
                    let known = now.0.get(file).filter(|_| !own.contains(&Some(file)));
                    known.copied().unwrap_or_else(|| stamp(file))
                };
                now.0 = self.files.iter().map(|f| (f.clone(), known(f))).collect();
            }
            seen = now;
        }
    }

    fn shown(&self, file: &Path) -> String {
        let root = self.lock.parent().unwrap_or(Path::new(""));
        let real = root.canonicalize();
        let short = file.strip_prefix(root).ok();
        let short = short.or_else(|| file.strip_prefix(real.as_ref().ok()?).ok());
        crate::runtime::shown(&short.unwrap_or(file).to_string_lossy(), 200)
    }

    /// What a reload is named after: the file whose stamp showed it, else the
    /// first whose stamp is no longer the one in `read`, so a save that came
    /// between the stamps and the loading of the program has its name too.
    fn named(&self, changed: Option<&str>, read: &Stamps) -> String {
        let newer = || {
            let mut files = self.files.iter().filter(|file| {
                let before = read.get(*file);
                // Loading may write the lock.
                **file != self.lock && !file.is_dir() && before.is_some_and(|at| *at != stamp(file))
            });
            files.next().map(|file| self.shown(file))
        };
        let changed = changed.map(str::to_owned).or_else(newer);
        changed.unwrap_or_else(|| "the project".into())
    }

    /// `read` holds the stamps of the sources from just before this loads them.
    fn attempt(&mut self, changed: Option<&str>, read: &Stamps) {
        let began = Instant::now();
        match self.compiled() {
            Ok(Some(next)) => {
                // Now, before a later save can pass for the one that was read.
                let named = self.named(changed, read);
                let turn = TURN.load(Ordering::Relaxed) + 1;
                self.swap(turn, Some(next));
                // It says so once a worker is there, or what went wrong.
                let until = began + Duration::from_secs(10);
                while READY.load(Ordering::Relaxed) != turn && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(5));
                    if self.go_back() {
                        return;
                    }
                }
                self.settled(format_args!(
                    "Reloaded {named} in {} ms",
                    began.elapsed().as_millis()
                ));
            }
            // What was wrong is as it was before.
            Ok(None) if self.told.is_empty() => {}
            Ok(None) => self.settled(format_args!("The version that answers is the saved one")),
            Err(error) => self.refused(error),
        }
    }

    fn settled(&mut self, line: std::fmt::Arguments) {
        self.told.clear();
        self.retry = false;
        if let Some(state) = state().as_mut()
            && state.problem.take().is_some()
        {
            PAGE.fetch_add(1, Ordering::Relaxed);
        }
        crate::runtime::report(line);
    }

    fn compiled(&mut self) -> Result<Option<Side>> {
        // A reload never downloads.
        #[cfg(feature = "ide")]
        modules::allow_download(false);
        let graph = modules::load(&self.path, self.dev)?;
        self.look_at(&graph);
        let source = source(&graph, environment::stamp(&graph[0]));
        if source == self.source {
            return Ok(None);
        }
        let mut next = compiler::compile(&graph)?;
        if !crate::receives(&next.program) {
            return Err(diagnostic("KS_SERVE", "The entry does not listen"));
        }
        // An emptied or half-written file must not take packages out of the
        // lock: they would need a review once the file is whole again.
        modules::lock_auto(&graph, self.locked)?;
        let (outside, packages) = Module::fixed(&graph);
        let held = &self.fixed.1;
        let same = |(path, now): (&PathBuf, &(String, bool))| match held.get(path) {
            Some(before) => before == now,
            None => !now.1,
        };
        if outside != self.fixed.0 || !packages.iter().all(same) {
            return Err(diagnostic(
                "KS_RESTART",
                "The port, the packages or their rights changed",
            ));
        }
        next.program.arm_reads();
        next.program.lend();
        next.trace(&graph[0].path, false);
        next.check_settings()?;
        self.source = source;
        self.fixed.1.extend(packages);
        let program = next.program;
        Ok(Some(Side {
            settings: settings::hold(),
            rules: program.rules.clone(),
            places: program.places.clone(),
            program: Some(Arc::new(Plain {
                bodies: program.bodies,
                strings: program.strings.iter().map(|s| s.to_string()).collect(),
                slots: program.slots,
                rules: program.rules,
                places: program.places,
                ahead: program.ahead,
            })),
        }))
    }

    /// Between two requests of all workers.
    fn swap(&self, turn: u64, side: Option<Side>) {
        self.sockets.between(|| {
            if let (Some(mut side), Some(state)) = (side, state().as_mut()) {
                failures::watch(side.places.clone(), &side.rules);
                // It may hold values of types that changed.
                slots::clear();
                let settings = settings::restore(std::mem::take(&mut side.settings));
                let old = std::mem::replace(&mut state.now, side);
                state.before = Some(Side { settings, ..old });
                PAGE.fetch_add(1, Ordering::Relaxed);
            }
            TURN.store(turn, Ordering::Relaxed);
        });
    }

    /// The changed program compiled and then ended before it took a request.
    fn go_back(&mut self) -> bool {
        let current = TURN.load(Ordering::Relaxed);
        let Some((broken, before)) = state().as_mut().and_then(|s| s.rollback(current)) else {
            return false;
        };
        let turn = before.as_ref().map(|_| current + 1);
        self.swap(turn.unwrap_or(LAST), before);
        if let Some(state) = state().as_mut() {
            state.before = None;
        }
        // The same text gets another try when somebody saves it again.
        self.source.clear();
        self.told = broken.clone();
        self.say(&broken, broken.clone());
        true
    }

    fn refused(&mut self, mut error: Value) {
        let code = error["code"].as_str().unwrap_or_default().to_owned();
        let file = error["file"].as_str().map(PathBuf::from);
        codes::enrich(&mut error);
        let span = &error["span"];
        let mut short = String::new();
        if let Some(file) = file {
            short = self.shown(&file);
            if let (Some(line), Some(column)) = (span["line"].as_u64(), span["column"].as_u64()) {
                short += &format!(":{line}:{column}");
            }
            short.push(' ');
            // A file that the program never had until now.
            self.files.insert(file);
        }
        self.retry = code != "KS_RESTART";
        let text = codes::render(&error);
        if self.told != text {
            self.told.clone_from(&text);
            self.say(text.trim_end(), short + &code);
        }
    }

    fn say(&self, text: &str, problem: String) {
        if let Some(state) = state().as_mut() {
            state.problem = Some(problem);
        }
        crate::runtime::report(format_args!(
            "{text}\nThe version before this change still answers"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Loads a program from `files`, then saves `save` and starts to follow:
    /// a save after the program was read and before the first stamps. What it
    /// says then is the answer. `echo` does not listen and `echo (` does not
    /// compile, so no other program ever starts.
    fn save_at_the_start(name: &str, files: &[(&str, &str)], save: (&str, &str)) -> String {
        static ONE: Mutex<()> = Mutex::new(());
        static END: Mutex<Option<Instant>> = Mutex::new(None);
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let root = std::env::temp_dir().join(format!("kscript-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        for (file, text) in files {
            std::fs::write(root.join(file), text).unwrap();
        }
        environment::mode(environment::Mode::Run);
        let path = root.join("main.kscript");
        let graph = modules::load(&path, true).unwrap();
        compiler::compile(&graph).unwrap();
        // What the compiler reads for a program that has settings.
        environment::sources(&graph[0]).unwrap();
        std::fs::write(root.join(save.0), save.1).unwrap();
        let mut watch = Watch {
            path,
            dev: true,
            locked: false,
            files: BTreeSet::new(),
            lock: graph[0].root().join(modules::lock_name(true)),
            public: None,
            source: source(&graph, environment::stamp_as_read(&graph[0])),
            fixed: Module::fixed(&graph),
            sockets: Default::default(),
            told: String::new(),
            retry: false,
        };
        watch.look_at(&graph);
        *state() = Some(State::default());
        let seen = watch.look(true);
        *END.lock().unwrap() = Some(Instant::now() + Duration::from_secs(20));
        let stopped = || {
            let said = state().as_ref().is_some_and(|s| s.problem.is_some());
            said || END.lock().unwrap().is_some_and(|end| Instant::now() > end)
        };
        watch.follow(seen, true, Some(stopped));
        std::fs::remove_dir_all(&root).unwrap();
        watch.told
    }

    #[test]
    fn a_save_before_the_first_stamps_is_not_lost() {
        let files = [("main.kscript", "echo 1\n")];
        let told = save_at_the_start("catch-up", &files, ("main.kscript", "echo (\n"));
        assert!(told.contains("KS_SYNTAX"), "{told}");
    }

    #[test]
    fn a_save_of_env_before_the_watcher_starts_is_not_lost() {
        let files = [("main.kscript", "echo 1\n"), (".env", "GREETING=old\n")];
        let told = save_at_the_start("env", &files, (".env", "GREETING=new\n"));
        assert!(told.contains("KS_SERVE"), "{told}");
    }

    #[test]
    fn a_save_after_the_stamps_is_named_all_the_same() {
        let root = std::env::temp_dir().join(format!("kscript-named-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let books = root.join("books.kscript");
        let lock = root.join("kscript.dev.lock");
        std::fs::write(&books, "old").unwrap();
        let watch = Watch {
            path: root.join("main.kscript"),
            dev: true,
            locked: false,
            files: [root.clone(), books.clone(), lock.clone()].into(),
            lock: lock.clone(),
            public: None,
            source: String::new(),
            fixed: Default::default(),
            sockets: Default::default(),
            told: String::new(),
            retry: false,
        };
        let read = watch.sources();
        assert_eq!(watch.named(None, &read), "the project");
        // What the loading itself writes is no save of anybody.
        std::fs::write(&lock, "{}").unwrap();
        assert_eq!(watch.named(None, &read), "the project");
        std::fs::write(&books, "newer").unwrap();
        assert_eq!(watch.named(None, &read), "books.kscript");
        assert_eq!(watch.named(Some("main.kscript"), &read), "main.kscript");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn two_workers_can_reject_the_same_change_only_once() {
        let mut state = State {
            before: Some(Side::default()),
            ..State::default()
        };
        state.report(1, "first".into());
        state.report(1, "second".into());
        let (reason, previous) = state.rollback(1).unwrap();
        assert_eq!(reason, "first");
        assert!(previous.is_some());

        // The second worker failed before the swap but reported after the
        // watcher took the first failure. No rollback remains on turn two.
        state.report(1, "late".into());
        assert!(state.rollback(2).is_none());

        state.before = Some(Side::default());
        state.report(1, "late".into());
        assert!(state.rollback(3).is_none());
        state.report(1, "late".into());
        state.report(3, "current".into());
        state.report(1, "late".into());
        let (reason, previous) = state.rollback(3).unwrap();
        assert_eq!(reason, "current");
        assert!(previous.is_some());

        state.report(4, "no fallback".into());
        assert!(state.rollback(4).unwrap().1.is_none());
    }
}
