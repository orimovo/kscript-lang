//! `--timings` and `--trace FILE`: where the time went. `run` says how long it
//! took to load and compile the program and each function its own, and can write
//! both as a trace that Perfetto and speedscope open. `check` says the first
//! two. It watches the VM as the debugger does, so it is in developer builds
//! only and a timed run is slower than a plain one.
use crate::json::json;
use crate::runtime::Output;
use crate::vm::{Fault, Live, Moment, Program};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The most lines of the report.
const SHOWN: usize = 20;
/// The most calls a trace holds. A longer run keeps its first ones.
const TRACED: usize = 100_000;

/// What the command line asked for, and what was measured before the run.
struct Asked {
    report: bool,
    trace: Option<PathBuf>,
    started: Instant,
    /// Where the phase that runs now began.
    since: Instant,
    phases: Vec<(&'static str, Duration, Duration)>,
}

static ASKED: Mutex<Option<Asked>> = Mutex::new(None);

fn held() -> MutexGuard<'static, Option<Asked>> {
    ASKED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Takes `--timings` and `--trace FILE` of `run` and `check` out of `args`,
/// wherever they stand before `--`.
pub fn switches(args: &mut Vec<String>) -> crate::Result<()> {
    let first = args.first().map(String::as_str).unwrap_or_default();
    let run = first == "run" || first.ends_with(".kscript") && !first.starts_with('-');
    if !run && first != "check" {
        return Ok(());
    }
    let end = |args: &[String]| args.iter().position(|a| a == "--").unwrap_or(args.len());
    let mut report = false;
    while let Some(at) = args[..end(args)].iter().position(|a| a == "--timings") {
        args.remove(at);
        report = true;
    }
    let mut trace = None;
    if run && let Some(at) = args[..end(args)].iter().position(|a| a == "--trace") {
        let file = args.get(at + 1).filter(|file| file.ends_with(".json"));
        // Never over a source or a manifest of the project.
        let file = file.filter(|file| {
            Path::new(file)
                .file_name()
                .is_some_and(|name| name != "kscript.json")
        });
        let Some(file) = file else {
            return Err(json!({"code":"KS_USAGE",
                "message":"--trace needs a .json file to write, such as run.json"}));
        };
        if !replaceable(Path::new(file)) {
            return Err(json!({"code":"KS_USAGE",
                "message":"--trace writes over a trace only, not over a link or another file"}));
        }
        trace = Some(PathBuf::from(file));
        args.drain(at..at + 2);
    }
    if report || trace.is_some() {
        let now = Instant::now();
        *held() = Some(Asked {
            report,
            trace,
            started: now,
            since: now,
            phases: Vec::new(),
        });
    }
    Ok(())
}

/// How a trace begins.
const HEAD: &str = "{\"traceEvents\":";

/// Whether nothing is there, or an earlier trace. A link is neither.
fn replaceable(path: &Path) -> bool {
    match path.symlink_metadata() {
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        Ok(found) if found.is_file() => {
            let mut head = [0; HEAD.len()];
            let read = std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut head));
            read.is_ok() && head == HEAD.as_bytes()
        }
        Ok(_) => false,
    }
}

/// Puts the trace in place. The program ran in between and may have made a link
/// there, so it is checked again, and a new file takes the name: nothing is
/// written through what is there.
fn keep(path: &Path, text: &str) -> std::io::Result<()> {
    if !replaceable(path) {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    let mut new = path.as_os_str().to_owned();
    new.push(format!(".{}.tmp", std::process::id()));
    let mut file = std::fs::File::create_new(&new)?;
    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| std::fs::rename(&new, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    written
}

/// Whether a run is measured.
pub fn asked() -> bool {
    held().is_some()
}

/// Ends the phase that runs now and gives it this name.
pub fn phase(name: &'static str) {
    if let Some(asked) = held().as_mut() {
        let now = Instant::now();
        let began = asked.since.duration_since(asked.started);
        asked.phases.push((name, began, now - asked.since));
        asked.since = now;
    }
}

fn ms(time: Duration) -> String {
    format!("{:.1}", time.as_secs_f64() * 1000.0)
}

fn phases(phases: &[(&'static str, Duration, Duration)]) -> String {
    let said = phases.iter();
    let said = said.map(|(name, _, took)| format!("{name} {} ms", ms(*took)));
    said.collect::<Vec<_>>().join(", ")
}

/// The report of `check --timings`.
pub fn checked(path: &Path) {
    let mut held = held();
    if let Some(asked) = held.as_mut().filter(|asked| asked.report) {
        let shown = crate::terminal::clean(&path.to_string_lossy());
        crate::runtime::report(format_args!("{shown}: {}", phases(&asked.phases)));
        // Each file of a check of several has its own.
        asked.phases.clear();
        asked.since = Instant::now();
    }
}

#[derive(Default)]
struct Spent {
    calls: u64,
    own: Duration,
    total: Duration,
}

/// A call of the trace: the body, and when it began or ended.
type Event = (usize, bool, Duration);

#[derive(Default)]
struct Trace {
    events: Vec<Event>,
    /// Whether each open call is in `events`, so that every end has a start.
    open: Vec<bool>,
    calls: usize,
}

impl Trace {
    /// What was open down to `keep` goes on, and then `begun` started.
    fn step(&mut self, stack: &[usize], keep: usize, begun: &[usize], now: Duration) {
        while self.open.len() > keep {
            let at = self.open.len() - 1;
            if self.open.pop() == Some(true) {
                self.events.push((stack[at], false, now));
            }
        }
        for &body in begun {
            let kept = self.calls < TRACED;
            if kept {
                self.calls += 1;
                self.events.push((body, true, now));
            }
            self.open.push(kept);
        }
    }
}

struct Watch {
    trace: Option<Trace>,
    started: Instant,
    /// The bodies that are running, the script first.
    stack: Vec<usize>,
    since: Instant,
    spent: HashMap<usize, Spent>,
}

impl Watch {
    /// Gives the time since the last change to what was running.
    fn settle(&mut self) {
        let now = Instant::now();
        let time = now - std::mem::replace(&mut self.since, now);
        if let Some(&top) = self.stack.last() {
            self.spent.entry(top).or_default().own += time;
        }
        for (at, body) in self.stack.iter().enumerate() {
            // A function that calls itself is running once.
            if !self.stack[..at].contains(body) {
                self.spent.entry(*body).or_default().total += time;
            }
        }
    }

    fn observe(&mut self, live: &Live<'_>) {
        if !matches!(live.moment, Moment::Step(_)) {
            return;
        }
        let depth = live.callers.len() + 1;
        if depth == self.stack.len() && self.stack.last() == Some(&live.frame.body) {
            return;
        }
        self.settle();
        if depth > self.stack.len() {
            self.spent.entry(live.frame.body).or_default().calls += 1;
        }
        // Back in a caller, which goes on: it was not called again.
        let back = self.stack.get(depth - 1) == Some(&live.frame.body);
        let mut begun = Vec::new();
        let keep = if back {
            depth
        } else {
            let keep = (depth - 1).min(self.stack.len());
            let below = live.callers.get(keep..).unwrap_or_default();
            begun = below.iter().map(|frame| frame.body).collect();
            begun.push(live.frame.body);
            keep
        };
        if let Some(trace) = &mut self.trace {
            let now = self.since.duration_since(self.started);
            trace.step(&self.stack, keep, &begun, now);
        }
        self.stack.truncate(keep);
        self.stack.extend(begun);
    }
}

/// Runs `program` and writes the report to standard error, also when it fails.
pub fn run(program: &Program, symbols: &Value) -> Result<(String, usize), Fault> {
    let started = held().as_ref().map_or_else(Instant::now, |a| a.started);
    let tracing = held().as_ref().is_some_and(|a| a.trace.is_some());
    let mut watch = Watch {
        trace: tracing.then(Trace::default),
        started,
        stack: Vec::new(),
        since: Instant::now(),
        spent: HashMap::new(),
    };
    let mut output = Output::new();
    let mut observer = |live: Live<'_>| {
        watch.observe(&live);
        true
    };
    let mut result = program.run_to(&mut output, Some(&mut observer));
    if let Err(code) = output.send()
        && result.is_ok()
    {
        result = Err(Fault {
            code,
            body: 0,
            pc: 0,
            callers: Vec::new(),
            message: None,
            problems: Default::default(),
        });
    }
    watch.settle();
    phase("run");
    if let Some(mut trace) = watch.trace.take() {
        let now = watch.since.duration_since(watch.started);
        trace.step(&watch.stack, 0, &[], now);
        let asked = held();
        if let Some(path) = asked.as_ref().and_then(|a| a.trace.as_ref()) {
            let phases = asked.as_ref().map_or(&[][..], |a| &a.phases);
            let text = traced(&trace.events, phases, symbols);
            if keep(path, &text).is_err() {
                crate::runtime::report(format_args!("NOTE Cannot write the trace file"));
            }
        }
    }
    if let Some(asked) = held().as_ref().filter(|asked| asked.report) {
        let spent = report(watch.spent, symbols);
        crate::runtime::report(format_args!("{}\n{spent}", phases(&asked.phases)));
    }
    result.map(|()| output.end())
}

fn name(body: usize, symbols: &Value) -> &str {
    match body.checked_sub(1) {
        None => "(script)",
        Some(at) => symbols[at]["name"].as_str().unwrap_or("(unnamed)"),
    }
}

/// The trace event format, in microseconds from the start of the command.
fn traced(
    events: &[Event],
    phases: &[(&'static str, Duration, Duration)],
    symbols: &Value,
) -> String {
    let us = |time: Duration| time.as_secs_f64() * 1_000_000.0;
    let phases = phases.iter().filter(|phase| phase.0 != "run");
    let phases = phases.map(|(name, began, took)| {
        json!({"name":name,"cat":"phase","ph":"X","ts":us(*began),"dur":us(*took),"pid":1,"tid":1})
    });
    let calls = events.iter().map(|(body, begins, at)| {
        let ph = if *begins { "B" } else { "E" };
        let name = name(*body, symbols);
        json!({"name":name,"cat":"function","ph":ph,"ts":us(*at),"pid":1,"tid":1})
    });
    json!({"traceEvents": phases.chain(calls).collect::<Vec<_>>()}).to_string()
}

fn report(spent: HashMap<usize, Spent>, symbols: &Value) -> String {
    let mut lines: Vec<(usize, Spent)> = spent.into_iter().collect();
    lines.sort_by(|a, b| b.1.own.cmp(&a.1.own).then(a.0.cmp(&b.0)));
    let mut out = format!(
        "{:>10}  {:>10}  {:>8}  function",
        "own ms", "total ms", "calls"
    );
    for (body, spent) in lines.iter().take(SHOWN) {
        let name = name(*body, symbols);
        out += &format!(
            "\n{:>10}  {:>10}  {:>8}  {}",
            ms(spent.own),
            ms(spent.total),
            spent.calls,
            crate::terminal::clean(name)
        );
    }
    out
}
