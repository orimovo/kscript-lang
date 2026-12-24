//! `kscript schedule`: the project's `schedule.kscript` as an ordinary run,
//! started again after each round. Its library ends a round with AGAIN, so
//! every round has a new step budget and reads the files again.
use crate::{Result, diagnostic, modules};
use serde_json::Value;
use std::{
    env,
    path::PathBuf,
    process::{Child, Command, ExitCode, ExitStatus},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

/// `schedule.run` of kscript/schedule returns this when its round is over.
const AGAIN: i32 = 75;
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

pub(crate) fn run(words: &[String], json: bool) -> Result<ExitCode> {
    let file = file()?;
    let program = env::current_exe().map_err(failed)?;
    ctrlc::set_handler(|| STOP.store(true, Ordering::Relaxed)).map_err(failed)?;
    let mut first = true;
    loop {
        let round = Command::new(&program)
            .arg(&file)
            .args(words)
            .args(json.then_some("--json"))
            .spawn()
            .map_err(failed)?;
        let Some(status) = follow(round)? else {
            return Ok(ExitCode::from(INTERRUPTED));
        };
        match status.code() {
            Some(AGAIN) => {}
            Some(0) => return Ok(ExitCode::SUCCESS),
            // It has said why. Wrong words or a missing grant never get better.
            code if first => {
                return Ok(ExitCode::from(
                    code.and_then(|code| code.try_into().ok()).unwrap_or(1),
                ));
            }
            _ => {
                let until = Instant::now() + PAUSE;
                while Instant::now() < until {
                    if STOP.load(Ordering::Relaxed) {
                        return Ok(ExitCode::from(INTERRUPTED));
                    }
                    thread::sleep(LOOK);
                }
            }
        }
        first = false;
    }
}
