//! Standalone source formatter. Use the compiler's grammar without loading modules.
#[path = "../syntax.rs"]
#[allow(dead_code)]
mod syntax;

use serde_json::{Value, json};
use std::{env, path::Path, process::ExitCode};

fn formatted() -> Result<String, Value> {
    let mut args = env::args_os().skip(1).collect::<Vec<_>>();
    if args.last().is_some_and(|s| s == "--json") {
        args.pop();
    }
    let [file] = args.as_slice() else {
        return Err(json!({"code":"KS_USAGE","message":"Use kscript-fmt FILE [--json]."}));
    };
    match env::var("KSCRIPT_ENV").as_deref() {
        Err(env::VarError::NotPresent) | Ok("dev" | "local" | "ci") => {}
        Ok("prod") => {
            return Err(
                json!({"code":"KS_FMT_ENVIRONMENT","message":"Formatting is available in dev, local and ci."}),
            );
        }
        _ => return Err(json!({"code":"KS_ENVIRONMENT","message":"Use prod, dev, local or ci."})),
    }
    syntax::format(&syntax::read(Path::new(file))?)
}

fn main() -> ExitCode {
    match formatted() {
        Ok(text) => {
            println!("{}", json!({"schemaVersion":1,"result":{"formatted":text}}));
            ExitCode::SUCCESS
        }
        Err(error) => {
            let status = if matches!(error["code"].as_str(), Some("KS_INPUT" | "KS_USAGE")) {
                2
            } else {
                3
            };
            println!("{}", json!({"schemaVersion":1,"diagnostics":[error]}));
            ExitCode::from(status)
        }
    }
}
