//! Developer switches: `run --watch` starts the program again after each saved
//! file. It is taken out of the words before anything else reads them.
use crate::{Result, json::json, modules, test_runner};
use std::process::{Command, ExitCode};

/// Takes `flag` out, unless it stands behind `--`, where words are the script's.
fn take(args: &mut Vec<String>, flag: &str) -> bool {
    let mut options = args.iter().take_while(|arg| *arg != "--");
    match options.position(|arg| arg == flag) {
        Some(at) => {
            args.remove(at);
            true
        }
        None => false,
    }
}

/// Takes the switches out of `args`. With `run --watch` it does the whole run
/// itself, and gives the exit status.
pub(crate) fn switches(args: &mut Vec<String>) -> Result<Option<ExitCode>> {
    let first = args.first().map(String::as_str).unwrap_or_default();
    if !(first == "run" || first.ends_with(".kscript")) || !take(args, "--watch") {
        return Ok(None);
    }
    if modules::environment::heads_for_production(args)? {
        return Err(json!({"code":"KS_TOOL_ENVIRONMENT",
            "message":"--watch is for development."}));
    }
    let file = args.iter().find(|arg| arg.ends_with(".kscript"));
    let file = file.map_or(".", String::as_str);
    let command = || {
        let mut command = own()?;
        command.args(&*args);
        Ok(command)
    };
    test_runner::watch_run(command, file).map(Some)
}

fn own() -> Result<Command> {
    crate::this_program(false)
        .map_err(|_| json!({"code":"KS_IO","message":"Cannot start kscript again."}))
}
