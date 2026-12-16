// Keep the CLI protocol stable for pipes and --json. Human output is confined
// to interactive use. Project-controlled text cannot inject terminal controls.
use serde_json::{Value, json};
use std::io::IsTerminal;

pub fn interactive(args: &[String]) -> bool {
    std::io::stdout().is_terminal() && args.last().is_none_or(|a| a != "--json")
}

pub fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { '�' } else { c })
        .collect()
}

pub fn diagnostic(error: &Value) {
    let field = |key: &str| error[key].as_str().map(clean).unwrap_or_default();
    let code = field("code");
    let file = field("file");
    let message = match code.as_str() {
        "KS_USAGE" => "Run 'kscript help' or 'kscript help COMMAND' for usage.".to_owned(),
        "KS_COMMAND_MISSING" => "Unknown command. Run 'kscript help' to list commands.".to_owned(),
        _ => field("message"),
    };
    eprintln!("Error  {code}  {message}");
    if !file.is_empty() {
        let at = error["start"]
            .as_u64()
            .map(|n| format!(" (byte {n})"))
            .unwrap_or_default();
        eprintln!("  {file}{at}");
    }
}

pub fn result(args: &[String], value: &Value, human: bool) {
    if !human {
        println!("{}", json!({"schemaVersion":1,"result":value}));
        return;
    }
    let field = |key: &str| value[key].as_str().map(clean).unwrap_or_default();
    let file = || args.get(1).map(|s| clean(s)).unwrap_or_default();
    match args.first().map(String::as_str).unwrap_or_default() {
        "run" if value["output"].is_string() && value["gc"].is_null() => {
            println!("{}", value["output"].as_str().unwrap())
        }
        #[cfg(feature = "host")]
        "make" if value["files"].is_array() || value["templates"].is_array() => {
            crate::make::display(value)
        }
        "check" => {
            for warning in value["diagnostics"].as_array().into_iter().flatten() {
                let text = |key: &str| warning[key].as_str().map(clean).unwrap_or_default();
                let at = warning["start"].as_u64().unwrap_or_default();
                println!("Warning  {}  {}", text("code"), text("message"));
                println!("  {} (byte {at})", text("file"));
            }
            println!("Checked  {}   No errors", file())
        }
        "build" => println!("Built  {}", field("executable")),
        "lock" => println!("Locked dependencies for {}", file()),
        "make" if value["name"].is_string() => println!(
            "Created library  {}  in {}",
            field("name"),
            field("directory")
        ),
        "make" => println!(
            "Created  {}\n  cd {}\n  kscript {}",
            field("directory"),
            field("directory"),
            field("entry")
        ),
        #[cfg(feature = "ide")]
        "chrome" | "kscript/chrome" if value["directory"].is_string() => println!(
            "KScript for Chrome {}\n\n{}\n  {}",
            field("version"),
            field("instructions"),
            field("directory")
        ),
        "ide" => println!(
            "KScript for VS Code\n\n  Installed        {}\n  Language server  {}\n\nOpen a .kscript file in a trusted workspace. Reload any open VS Code window.",
            field("installed"),
            field("server")
        ),
        "lib" if value["libraries"].is_array() => {
            let entries = value["libraries"].as_array().unwrap();
            println!("{} libraries  ({})", field("scope"), entries.len());
            if !entries.is_empty() {
                println!(
                    "\n  {:<28} {:<15} {:<10} Labels / command",
                    "Package", "Version", "Status"
                );
            }
            for item in entries {
                let col = |k: &str| item[k].as_str().map(clean).unwrap_or_default();
                let labels = item["labels"]
                    .as_array()
                    .map(|labels| {
                        labels
                            .iter()
                            .filter_map(Value::as_str)
                            .map(clean)
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_else(|| col("command"));
                println!(
                    "  {:<28} {:<15} {:<10} {labels}",
                    col("package"),
                    col("version"),
                    col("status")
                );
            }
        }
        "lib" if value["package"].is_string() => {
            println!("Added  {}  {}", field("package"), field("version"))
        }
        "lib" if value["selected"].is_array() => {
            for kind in ["selected", "omitted"] {
                let names = value[kind]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(Value::as_str)
                    .map(clean)
                    .collect::<Vec<_>>();
                println!("  {kind:<10} {}  {}", names.len(), names.join(", "));
            }
        }
        "emit-rust" => print!("{}", value["source"].as_str().unwrap_or_default()),
        "bench" => println!("Median  {} ns over 9 runs", value["medianNs"]),
        #[cfg(feature = "ide")]
        name if args.get(1).is_some_and(|arg| arg == "--list") && value["targets"].is_array() => {
            println!("{} targets", clean(name));
            for entry in value["targets"].as_array().unwrap() {
                let field = |key: &str| entry[key].as_str().map(clean).unwrap_or_default();
                println!(
                    "  {:<20} {:<28} {}",
                    field("name"),
                    field("provider"),
                    field("file")
                );
            }
            if let Some(provider) = value["selector"].as_str() {
                println!(
                    "  {} uses an explicit selector. Supply the target name.",
                    clean(provider)
                );
            }
        }
        #[cfg(feature = "ide")]
        name if args.get(1).is_some_and(|arg| arg == "--lock") && value["locked"] == true => {
            println!("Locked inputs for {}", clean(name))
        }
        _ => println!("{value:#}"),
    }
}
