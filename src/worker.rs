//! `kscript worker`: the application compiled once, and run again for each
//! job, so that every job has a step budget of its own. Ctrl-C is looked at
//! between two jobs.
use crate::{
    Result, compiler, diagnostic, failure, misfit, modules, runtime, service, system, terminal,
    words,
};
use serde_json::Value;
use std::{
    env,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, ExitCode, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant, SystemTime},
};

/// After a turn that failed outside a job, such as one without its store.
const PAUSE: Duration = Duration::from_secs(10);
const LOOK: Duration = Duration::from_millis(50);
const INTERRUPTED: u8 = 130;
const MOST: usize = 16;
/// Set for the processes of `--workers` that the first one starts. They stop
/// when it does, because then their input ends.
pub(crate) const HELPER: &str = "KSCRIPT_WORKER_HELPER";
static STOP: AtomicBool = AtomicBool::new(false);

fn stopped() -> bool {
    STOP.load(Ordering::Relaxed)
}

fn failed(_: impl std::fmt::Display) -> Value {
    diagnostic("KS_IO", "Cannot start or follow the worker")
}

/// The main program of the project.
fn entry() -> Result<PathBuf> {
    let root = env::current_dir().and_then(|dir| dir.canonicalize());
    let root = root.map_err(|_| diagnostic("KS_INPUT", "Cannot read the project folder"))?;
    Ok(modules::app_main(&root)?.unwrap_or_else(|| root.join("main.kscript")))
}

fn load(dev: bool, locked: bool) -> Result<modules::Worker> {
    let entry = entry()?;
    // The worker has the packages of the program, checked by the same lock.
    let graph = modules::mistakes::of(modules::load(&entry, dev), &entry, dev)?;
    modules::lock_auto(&graph, locked)?;
    modules::load_worker(&entry, dev)
}

/// The graph for `kscript build worker`.
pub(crate) fn graph(dev: bool, locked: bool) -> Result<Vec<modules::Module>> {
    Ok(load(dev, locked)?.graph)
}

/// Whether a program is one that `graph` made.
#[cfg(feature = "fast-build")]
pub(crate) fn made(graph: &[modules::Module]) -> bool {
    graph
        .last()
        .is_some_and(|m| m.path == std::path::Path::new(modules::WORK))
}

/// The program that each turn runs.
fn ready(graph: &[modules::Module]) -> Result<compiler::Compiled> {
    let mut compiled = compiler::compile(graph)?;
    crate::repeat(&mut compiled.program.rules);
    compiled.program.arm_reads();
    compiled.program.lend();
    Ok(compiled)
}

/// The files that the running program was read from, as they were then.
struct Sources {
    files: Vec<(PathBuf, Option<SystemTime>, u64)>,
    looked: Instant,
}

impl Sources {
    fn stamp(path: &Path) -> (PathBuf, Option<SystemTime>, u64) {
        let found = std::fs::metadata(path).ok();
        let time = found.as_ref().and_then(|found| found.modified().ok());
        (path.to_owned(), time, found.map_or(0, |found| found.len()))
    }

    /// The project's own files: its modules and its manifest.
    fn of(graph: &[modules::Module]) -> Self {
        let own = graph.iter().filter(|m| m.own() && m.path.is_absolute());
        let mut files: Vec<_> = own.map(|m| Self::stamp(&m.path)).collect();
        if let Ok(root) = env::current_dir() {
            files.push(Self::stamp(&root.join("kscript.json")));
        }
        Self {
            files,
            looked: Instant::now(),
        }
    }

    /// Looks at most once a second.
    fn changed(&mut self) -> bool {
        if self.looked.elapsed() < Duration::from_secs(1) {
            return false;
        }
        self.looked = Instant::now();
        let mut changed = false;
        for file in &mut self.files {
            let now = Self::stamp(&file.0);
            changed |= now != *file;
            // Files that do not load are tried once, until they change again.
            *file = now;
        }
        changed
    }
}

/// Reads and checks the project again, as a start of the worker does.
fn reload(dev: bool, read: &mut Sources) -> Result<(compiler::Compiled, Vec<String>)> {
    let modules::Worker { graph, jobs } = load(dev, false)?;
    let compiled = ready(&graph)?;
    *read = Sources::of(&graph);
    Ok((compiled, jobs))
}

/// Takes `--workers N` out of the options.
fn processes(options: &mut Vec<String>) -> Result<usize> {
    let Some(at) = options.iter().position(|flag| flag == "--workers") else {
        return Ok(1);
    };
    let count = options.get(at + 1).and_then(|n| n.parse().ok());
    let count = count.filter(|n| (1..=MOST).contains(n));
    let count =
        count.ok_or_else(|| diagnostic("KS_USAGE", &format!("Use --workers with 1 to {MOST}")))?;
    options.drain(at..at + 2);
    Ok(count)
}

/// The other processes of `--workers`.
struct Helpers(Vec<Child>);

impl Helpers {
    fn start(count: usize, args: &[String], named: &[String], json: bool) -> Result<Self> {
        let mut args = args.to_vec();
        if let Some(at) = args.iter().position(|arg| arg == "--workers") {
            args.drain(at..at + 2);
        }
        let mut helpers = Self(vec![]);
        for _ in 1..count {
            let mut command = crate::this_program(false).map_err(failed)?;
            command
                .arg("worker")
                .args(&args)
                .args(json.then_some("--json"))
                .args(named);
            command.env(HELPER, "1").stdin(Stdio::piped());
            helpers.0.push(command.spawn().map_err(failed)?);
        }
        Ok(helpers)
    }

    /// The code of one that ended by itself with a failure.
    fn lost(&mut self) -> Option<u8> {
        let codes = self.0.iter_mut().filter_map(|child| child.try_wait().ok()?);
        codes
            .filter(|status| !status.success())
            .map(|status| {
                status
                    .code()
                    .and_then(|code| code.try_into().ok())
                    .unwrap_or(3)
            })
            .find(|code| *code != 1)
    }

    /// Lets each finish its job, and returns the highest code.
    fn end(&mut self) -> u8 {
        for child in &mut self.0 {
            child.stdin = None;
        }
        let codes = self.0.drain(..).map(|mut child| {
            let code = child.wait().ok().and_then(|status| status.code());
            code.and_then(|code| code.try_into().ok()).unwrap_or(3)
        });
        codes.max().unwrap_or_default()
    }
}

// Also when this process ends with an error.
impl Drop for Helpers {
    fn drop(&mut self) {
        self.end();
    }
}

fn listen(helper: bool) -> Result<()> {
    ctrlc::set_handler(move || {
        if STOP.swap(true, Ordering::Relaxed) {
            std::process::exit(INTERRUPTED.into());
        }
        if !helper {
            eprintln!("Finishing the job that runs. Press Ctrl-C again to stop now.");
        }
    })
    .map_err(failed)?;
    if helper {
        thread::spawn(|| {
            let _ = std::io::stdin().lock().read_to_end(&mut vec![]);
            STOP.store(true, Ordering::Relaxed);
        });
    }
    Ok(())
}

/// Takes the calls of the generated file out of a report, and says whether the
/// failure was in the handler of a job.
fn in_job(error: &mut Value) -> bool {
    let Some(calls) = error["calls"].as_array_mut() else {
        return false;
    };
    let ours = |call: &Value| call["file"] == modules::WORK;
    let job = calls
        .iter()
        .any(|call| ours(call) && call["function"].as_str().is_some_and(|f| f != "run"));
    calls.retain(|call| !ours(call));
    job
}

/// With `--json` standard output has the line of each job and nothing else.
/// What a handler prints goes to the other stream.
fn lines(text: &str) {
    let text = text.trim_end_matches('\n');
    // The last such line is the job's. A `failed` may have printed after it.
    let lines: Vec<_> = text.lines().collect();
    let job = lines.iter().rposition(|line| line.starts_with("{\"at\":"));
    for (at, line) in lines.iter().enumerate() {
        if Some(at) == job {
            // Whoever reads this may be gone. Then the next turn ends it.
            let _ = writeln!(std::io::stdout().lock(), "{line}");
        } else {
            eprintln!("{line}");
        }
    }
}

fn say(error: Value, human: bool) {
    let report = crate::report(error);
    if human {
        terminal::diagnostics(&report);
    } else {
        eprintln!("{report}");
    }
}

pub(crate) fn run(args: &[String], json: bool, human: bool) -> Result<ExitCode> {
    let mut args = args.to_vec();
    let (named, dev) = crate::chosen(
        &mut args,
        "Build the worker with kscript build worker --out FILE, and run that file.",
    )?;
    // The handlers have the settings that `kscript run` of the main program has.
    modules::environment::mode(modules::environment::Mode::Run);
    let modules::Worker { graph, mut jobs } = load(dev, false)?;
    graph[0].start_environment()?;
    let mut read = Sources::of(&graph);
    let mut compiled = ready(&graph)?;
    crate::not_in_production()?;
    let (mut options, mut given) = words::split(args.clone()).map_err(misfit)?;
    // Wherever it stands, unlike in a command that ends with one document.
    let json = json || options.iter().any(|flag| flag == "--json");
    options.retain(|flag| flag != "--json");
    let count = processes(&mut options)?;
    let listing = given.first().is_some_and(|word| word == "list");
    if json {
        given.extend(["--log".to_owned(), "json".to_owned()]);
    }
    words::give(given);
    words::check::<{ words::ANYTHING }>(&compiled.program.rules).map_err(misfit)?;
    let span =
        words::max_time(&compiled.program.rules).map_err(|why| diagnostic("KS_USAGE", why))?;
    let until = span.and_then(|span| Instant::now().checked_add(span));
    let over = || stopped() || until.is_some_and(|at| Instant::now() >= at);
    system::configure(&options).map_err(|code| failure(&code))?;
    let helper = env::var_os(HELPER).is_some();
    service::APART.store(true, Ordering::Relaxed);
    listen(helper)?;
    runtime::printing(if json {
        runtime::Printing::Last
    } else {
        runtime::Printing::Live
    });
    let mut helpers = Helpers(vec![]);
    if !listing && !helper {
        helpers = Helpers::start(count, &args, &named, json)?;
        if human {
            modules::environment::announce();
            println!("Working on {}. Stop with Ctrl-C.", jobs.join(", "));
        }
    }
    let _each = runtime::bounded();
    let mut first = true;
    let mut status = 0;
    // The words to put back after a turn that settled a job which ran out of time.
    let mut before = None;
    while !over() || before.is_some() {
        // Between two jobs, so no job runs with code of two versions.
        if !listing && read.changed() {
            match reload(dev, &mut read) {
                Ok((next, named)) => {
                    compiled = next;
                    if human && !helper && named != jobs {
                        println!("Working on {}.", named.join(", "));
                    }
                    jobs = named;
                }
                Err(error) => {
                    say(error, human);
                    if !helper {
                        eprintln!(
                            "The files changed and do not load. The worker goes on as before."
                        );
                    }
                }
            }
        }
        system::renew();
        let turn = system::run(
            || compiled.program.run_all(),
            // Only `--workers` of a service makes one.
            || || Ok((String::new(), 0)),
            |fault| &fault.code,
        );
        if let Some(words) = before.take() {
            words::give(words);
        }
        match turn {
            Ok((text, _)) => {
                // A list is one document, as in the other commands.
                if json && listing && runtime::exit_code() == 0 {
                    println!("{}", text.trim_end_matches('\n'));
                } else if json {
                    lines(&text);
                }
                match runtime::exit_code() {
                    words::AGAIN => {}
                    words::FAILED => status = 1,
                    0 => return Ok(ExitCode::from(status.max(helpers.end()))),
                    code => return Ok(ExitCode::from(code)),
                }
            }
            Err(fault) => {
                let mut error = compiled.report(fault);
                if let Some(task) = runtime::expired() {
                    before = Some(words::settle_expired(&task));
                    first = false;
                    continue;
                }
                let job = in_job(&mut error);
                // A missing right never comes back, and would use up the attempts
                // of every job. A first turn that ends so without a job says
                // that nothing works yet.
                let refused = matches!(error["code"].as_str(), Some("KS_GRANT" | "KS_EDIT"));
                if refused || first && !job {
                    return Err(error);
                }
                say(error, human);
                status = 1;
                let until = Instant::now() + PAUSE;
                while !job && !over() && Instant::now() < until {
                    thread::sleep(LOOK);
                }
            }
        }
        first = false;
        if let Some(code) = helpers.lost() {
            return Ok(ExitCode::from(code));
        }
    }
    let others = helpers.end();
    // `--max-time` is over: a planned end.
    Ok(ExitCode::from(match stopped() {
        false => status.max(others),
        true if helper => 0,
        true => INTERRUPTED,
    }))
}
