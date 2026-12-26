//! `kscript schedule`: the project's `schedule.kscript` as an ordinary run,
//! started again after each round. Its library ends a round with AGAIN, so
//! every round has a new step budget and reads the files again. Nobody watches
//! a round, so it has a step budget without `--steps` too.
use crate::{Result, diagnostic, modules};
use serde_json::Value;
use std::{
    env,
    io::Read,
    path::PathBuf,
    process::{Child, Command, ExitCode, ExitStatus},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

/// `schedule.run` of kscript/schedule returns this when its round is over.
const AGAIN: i32 = 75;
/// The same after a task of `once` failed.
const FAILED: i32 = 76;
/// Set for a round: its steps are bounded without `--steps`, and it ends with
/// `RAN_OUT` when it has none left.
pub(crate) const RAN_OUT: u8 = 77;
pub(crate) use crate::runtime::ROUND;
/// Rounds in a row that may run out of steps with no pause: one for each task
/// that a scheduler may have.
const RERUNS: usize = 64;
/// After a round that failed, such as one without its store.
const PAUSE: Duration = Duration::from_secs(10);
const LOOK: Duration = Duration::from_millis(50);
const INTERRUPTED: u8 = 130;
static STOP: AtomicBool = AtomicBool::new(false);

fn failed(_: impl std::fmt::Display) -> Value {
    diagnostic("KS_IO", "Cannot start or follow the scheduler")
}

/// Beside the nearest kscript.json, or here without one.
fn file() -> Result<PathBuf> {
    let here = env::current_dir().map_err(failed)?;
    let mut root = here.as_path();
    for dir in here.ancestors() {
        if modules::has_manifest(dir)? {
            root = dir;
            break;
        }
    }
    let path = root.join("schedule.kscript");
    if path.is_file() {
        return Ok(path);
    }
    let mut error = diagnostic(
        "KS_ENTRY",
        concat!(
            "This project has no schedule.kscript. A first one:\n\n",
            include_str!("make/stubs/schedule.kscript")
        ),
    );
    error["help"] = "Run kscript make schedule, which writes this file.".into();
    Err(error)
}

/// Waits for the end of a round. Nothing when the scheduler has to stop: then
/// the round is over too, whoever was told to.
fn follow(mut round: Child) -> Result<Option<ExitStatus>> {
    loop {
        if STOP.load(Ordering::Relaxed) {
            let _ = round.kill();
            let _ = round.wait();
            return Ok(None);
        }
        if let Some(status) = round.try_wait().map_err(failed)? {
            return Ok(Some(status));
        }
        thread::sleep(LOOK);
    }
}

/// False when the scheduler has to stop.
fn pause() -> bool {
    let until = Instant::now() + PAUSE;
    while Instant::now() < until {
        if STOP.load(Ordering::Relaxed) {
            return false;
        }
        thread::sleep(LOOK);
    }
    true
}

pub(crate) fn run(words: &[String], json: bool) -> Result<ExitCode> {
    let file = file()?;
    let program = env::current_exe().map_err(failed)?;
    ctrlc::set_handler(|| STOP.store(true, Ordering::Relaxed)).map_err(failed)?;
    // Beside `kscript serve`, which closes the input to say that it ends.
    if env::var_os(crate::beside::HELPER).is_some() {
        thread::spawn(|| {
            let _ = std::io::stdin().lock().read_to_end(&mut vec![]);
            STOP.store(true, Ordering::Relaxed);
        });
    }
    let given = |word: &str| words.iter().any(|w| w == word);
    let (by_hand, once) = (given("run"), given("once"));
    let mut first = true;
    let mut ran_out = 0;
    let mut failures = false;
    loop {
        let round = Command::new(&program)
            .arg(&file)
            .args(words)
            .args(json.then_some("--json"))
            .env(ROUND, if once && !first { "again" } else { "1" })
            .spawn()
            .map_err(failed)?;
        let Some(status) = follow(round)? else {
            return Ok(ExitCode::from(INTERRUPTED));
        };
        match status.code() {
            Some(AGAIN) => ran_out = 0,
            Some(FAILED) if once => (ran_out, failures) = (0, true),
            // A task failed, though the rounds after it did the others.
            Some(0) if once && failures => return Ok(ExitCode::from(1)),
            Some(0) => return Ok(ExitCode::SUCCESS),
            // The task that ran out is still held, so the next round does the
            // others first. A pause could outlast the hold.
            Some(code) if code == i32::from(RAN_OUT) => {
                ran_out += 1;
                failures = true;
                if by_hand || once && ran_out > RERUNS {
                    return Ok(ExitCode::from(3));
                }
                if ran_out > RERUNS && !pause() {
                    return Ok(ExitCode::from(INTERRUPTED));
                }
            }
            // It has said why. Wrong words or a missing grant never get better.
            code if first => {
                return Ok(ExitCode::from(
                    code.and_then(|code| code.try_into().ok()).unwrap_or(1),
                ));
            }
            _ => {
                if !pause() {
                    return Ok(ExitCode::from(INTERRUPTED));
                }
            }
        }
        first = false;
    }
}
