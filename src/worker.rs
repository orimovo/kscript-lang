//! `kscript worker`: the application compiled once, and run again for each
//! job, so that every job has a step budget of its own. Ctrl-C is looked at
//! between two jobs.
use crate::{
    Result, beside::HELPER, compiler, diagnostic, failure, misfit, modules, runtime, service,
    system, terminal, words,
};
use serde_json::Value;
use std::{
    env,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitCode, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

/// After a turn that failed outside a job, such as one without its store.
const PAUSE: Duration = Duration::from_secs(10);
const LOOK: Duration = Duration::from_millis(50);
/// How often it looks for a saved change.
const CHANGES: Duration = Duration::from_millis(500);
const INTERRUPTED: u8 = 130;
const MOST: usize = 16;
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
pub(crate) fn made(graph: &[modules::Module]) -> bool {
    graph
        .last()
        .is_some_and(|m| m.path == Path::new(modules::WORK))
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

/// Takes `--max-time SECONDS` out of the words: when the worker ends by itself.
fn most_time(args: &mut Vec<String>) -> Result<Option<Instant>> {
    let Some(at) = args.iter().position(|arg| arg == "--max-time") else {
        return Ok(None);
    };
    let most = args.get(at + 1).and_then(|n| n.parse().ok());
    let end = most
        .filter(|seconds| *seconds > 0)
        .and_then(|seconds| Instant::now().checked_add(Duration::from_secs(seconds)));
    let end =
        end.ok_or_else(|| diagnostic("KS_USAGE", "Use --max-time with a number of seconds"))?;
    args.drain(at..at + 2);
    Ok(Some(end))
}

/// The other processes of `--workers`.
struct Helpers(Vec<Child>);

impl Helpers {
    fn start(
        count: usize,
        args: &[String],
        named: &[String],
        json: bool,
        role: &str,
    ) -> Result<Self> {
        let mut args = args.to_vec();
        if let Some(at) = args.iter().position(|arg| arg == "--workers") {
            args.drain(at..at + 2);
        }
        let program = env::current_exe().map_err(failed)?;
        let mut helpers = Self(vec![]);
        for _ in 1..count {
            let mut command = Command::new(&program);
            command
                .arg("worker")
                .args(&args)
                .args(json.then_some("--json"))
                .args(named);
            command.env(HELPER, role).stdin(Stdio::piped());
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

/// The application file of the graph, made ready to run again and again.
fn ready(graph: &[modules::Module]) -> Result<compiler::Compiled> {
    let mut compiled = compiler::compile(graph)?;
    crate::not_in_production()?;
    crate::repeat(&mut compiled.program.rules);
    compiled.program.arm_reads();
    compiled.program.lend();
    Ok(compiled)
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
    let mut rest: Vec<_> = text.split('\n').collect();
    // The last such line: `fn failed` of a job runs after it.
    let job = rest.iter().rposition(|line| line.starts_with("{\"at\":"));
    let line = job.map(|at| rest.remove(at));
    let rest = rest.join("\n");
    if !rest.is_empty() {
        eprintln!("{rest}");
    }
    if let Some(line) = line {
        // Whoever reads this may be gone. Then the next turn ends it.
        let _ = writeln!(std::io::stdout().lock(), "{line}");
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
    // The processes of `--workers` get the same words, and end then too.
    let started = args.clone();
    let end = most_time(&mut args)?;
    let over = || end.is_some_and(|end| Instant::now() >= end);
    // The handlers have the settings that `kscript run` of the main program has.
    modules::environment::mode(modules::environment::Mode::Run);
    let modules::Worker { graph, jobs } = load(dev, false)?;
    graph[0].start_environment()?;
    let mut compiled = ready(&graph)?;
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
    system::configure(&options).map_err(|code| failure(&code))?;
    let role = env::var(HELPER).ok();
    let helper = role.is_some();
    // While somebody develops, a saved change is taken up between two jobs.
    let watches = human || role.is_some_and(|role| role == crate::beside::DEVELOPING);
    let root = env::current_dir().map_err(failed)?;
    let mut seen = watches.then(|| crate::beside::sources(&root));
    let mut looked = Instant::now();
    service::APART.store(true, Ordering::Relaxed);
    listen(helper)?;
    runtime::printing(if json {
        runtime::Printing::Last
    } else {
        runtime::Printing::Live
    });
    let mut helpers = Helpers(vec![]);
    if !listing && !helper {
        let role = if watches {
            crate::beside::DEVELOPING
        } else {
            "1"
        };
        helpers = Helpers::start(count, &started, &named, json, role)?;
        if human {
            modules::environment::announce();
            println!("Working on {}. Stop with Ctrl-C.", jobs.join(", "));
        }
    }
    let _each = runtime::bounded();
    let mut first = true;
    let mut status = 0;
    while !stopped() && !over() {
        if let Some(seen) = &mut seen
            && looked.elapsed() >= CHANGES
        {
            looked = Instant::now();
            let now = crate::beside::sources(&root);
            if *seen != now {
                *seen = now;
                // What does not compile never replaces the jobs that run.
                match load(dev, false).and_then(|worker| ready(&worker.graph)) {
                    Ok(next) => compiled = next,
                    Err(error) => say(error, human),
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
                while !job && !stopped() && !over() && Instant::now() < until {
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
    Ok(ExitCode::from(match stopped() {
        true if helper => 0,
        true => INTERRUPTED,
        false => status.max(others),
    }))
}
