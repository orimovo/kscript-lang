mod frontend;
mod mcp;

use frontend::{catalog, complete, parse};
use serde_json::{Value, json};
use std::{env, fs, process::ExitCode};

fn command(args: &[String]) -> Result<Value, Value> {
    let usage = json!({"code":"KS_USAGE","message":"Expected context, describe, check FILE, fmt FILE, explain FILE or complete FILE BYTE_OFFSET"});
    let Some(action) = args.first() else {
        return Err(usage);
    };
    match (action.as_str(), &args[1..]) {
        ("context", []) => Ok(
            json!({"version":env!("CARGO_PKG_VERSION"),"schemaVersion":1,"offsets":"zero-based UTF-8 bytes, end exclusive","commands":["context","describe","check","explain","fmt","complete","mcp"],"catalog":catalog()}),
        ),
        ("describe", []) => Ok(catalog()),
        ("check" | "fmt" | "explain", [file]) => {
            let source = read(file)?;
            let call = parse(&source)?;
            match action.as_str() {
                "check" => Ok(json!({"diagnostics":[]})),
                "fmt" => Ok(json!({"formatted":call.format()})),
                _ => Ok(call.explain()),
            }
        }
        ("complete", [file, offset]) => {
            let source = read(file)?;
            let position = offset.parse().map_err(|_| usage.clone())?;
            if !source.is_char_boundary(position) {
                return Err(usage);
            }
            Ok(complete(&source, position).unwrap_or_else(|| json!({"items":[]})))
        }
        _ => Err(usage),
    }
}

fn read(file: &str) -> Result<String, Value> {
    fs::read_to_string(file)
        .map_err(|_| json!({"code":"KS_INPUT","message":"Cannot read UTF-8 source"}))
}

fn main() -> ExitCode {
    let mut args: Vec<_> = env::args().skip(1).collect();
    if args.last().is_some_and(|s| s == "--json") {
        args.pop();
    }
    if args == ["mcp"] {
        return if mcp::serve(std::io::stdin().lock(), std::io::stdout().lock()).is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    match command(&args) {
        Ok(data) => {
            println!("{}", json!({"schemaVersion":1,"result":data}));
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
