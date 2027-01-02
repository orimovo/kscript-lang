// Keep the CLI protocol stable for pipes and --json. Human output is confined
// to interactive use. Project-controlled text cannot inject terminal controls.
use crate::json::json;
use serde_json::Value;
use std::io::IsTerminal;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

pub fn interactive(args: &[String]) -> bool {
    std::io::stdout().is_terminal() && args.last().is_none_or(|a| a != "--json")
}

pub fn clean(s: &str) -> String {
    s.chars()
        // U+2028 and U+2029 break a line without being control characters.
        .map(|c| {
            match c.is_control() || crate::runtime::turns(c) || matches!(c, '\u{2028}' | '\u{2029}')
            {
                true => '�',
                false => c,
            }
        })
        .collect()
}

// What `--ansi` or `--no-ansi` asked for, which the variables do not change.
static CHOSEN: AtomicU8 = AtomicU8::new(0);

pub fn choose(ansi: bool) {
    CHOSEN.store(if ansi { 1 } else { 2 }, Relaxed);
}

/// Whether to colour what goes to a stream. `NO_COLOR` turns it off,
/// `FORCE_COLOR` turns it on, and else only a terminal that can has it.
pub fn colour(terminal: bool) -> bool {
    match CHOSEN.load(Relaxed) {
        1 => true,
        2 => false,
        _ => wanted(terminal, |name| std::env::var(name).ok()),
    }
}

fn wanted(terminal: bool, variable: impl Fn(&str) -> Option<String>) -> bool {
    let set = |name: &str| variable(name).filter(|value| !value.is_empty());
    if set("NO_COLOR").is_some() {
        return false;
    }
    match set("FORCE_COLOR") {
        Some(force) => force != "0",
        None => terminal && set("TERM").is_none_or(|term| term != "dumb"),
    }
}

/// `text` in one of the terminal's colours: 31 red, 32 green, 33 yellow.
pub fn paint(on: bool, colour: u8, text: &str) -> String {
    match on {
        true => format!("\x1b[{colour}m{text}\x1b[0m"),
        false => text.to_owned(),
    }
}

/// One mistake in full, or several as a list.
pub fn diagnostics(report: &Value) {
    eprint!("{}", fixed(report));
    match report["diagnostics"].as_array().map(Vec::as_slice) {
        Some([error]) if report["more"].is_null() => {
            let shown = crate::codes::render(error);
            let on = colour(std::io::stderr().is_terminal());
            // Only the word and code that open it, never what the program says.
            match shown.split_once(':') {
                Some((head, rest)) => eprint!("{}:{rest}", paint(on, 31, head)),
                None => eprint!("{shown}"),
            }
        }
        _ => eprint!("{}", mistakes(report)),
    }
}

/// What `kscript check --fix` changed, a line each.
fn fixed(report: &Value) -> String {
    let text = |fix: &Value, key: &str| clean(fix[key].as_str().unwrap_or_default());
    let mut out = String::new();
    for fix in report["fixed"].as_array().into_iter().flatten() {
        let file = clean(&crate::codes::shorten(&text(fix, "file")));
        let at = |key: &str| fix["span"][key].as_u64().unwrap_or_default();
        out += &format!(
            "Fixed  {file}:{}:{}  {} -> {}\n",
            at("line"),
            at("column"),
            text(fix, "from"),
            text(fix, "to")
        );
    }
    out
}

/// What a lock gave each package and took from it, a line each. Accepting a
/// right is a review, so a person has to see it.
fn moved_rights(programs: &Value) -> String {
    let mut out = String::new();
    for line in programs.as_array().into_iter().flatten() {
        let program = clean(line["program"].as_str().unwrap_or_default());
        for (key, verb) in [("rights", "gained"), ("rightsRemoved", "lost")] {
            for (name, rights) in line[key].as_object().into_iter().flatten() {
                let rights = rights.as_array().into_iter().flatten();
                let rights: Vec<_> = rights.filter_map(Value::as_str).map(clean).collect();
                let (name, rights) = (clean(name), rights.join(", "));
                out += &format!("  {program}: {name} {verb} {rights}\n");
            }
        }
    }
    out
}

/// Mistakes by file and line, a line each, with a count. One without a place,
/// such as a lock to review, comes first and in full.
#[cold]
pub fn mistakes(report: &Value) -> String {
    let text = |error: &Value, key: &str| clean(error[key].as_str().unwrap_or_default());
    let file = |e: &Value| {
        clean(&crate::codes::shorten(
            e["file"].as_str().unwrap_or_default(),
        ))
    };
    let at = |e: &Value, key: &str| e["span"][key].as_u64().unwrap_or_default();
    let place = |e: &Value| format!("{}:{}:{}", file(e), at(e, "line"), at(e, "column"));
    let (mut out, mut files, mut last) = (String::new(), 0, None);
    let mut all = report["diagnostics"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    all.retain(|e| {
        let placed = e["span"].is_object();
        if !placed {
            out += &format!("{}\n", crate::codes::render(e));
        }
        placed
    });
    crate::modules::sort_values(&mut all, &mut |a, b| {
        let place = file(a).cmp(&file(b));
        place.then_with(|| (at(a, "line"), at(a, "column")).cmp(&(at(b, "line"), at(b, "column"))))
    });
    let wide = all.iter().map(|e| place(e).len()).max().unwrap_or_default();
    let codes = all
        .iter()
        .map(|e| text(e, "code").len())
        .max()
        .unwrap_or_default();
    for e in &all {
        files += usize::from(last.replace(file(e)) != Some(file(e)));
        out += &format!(
            "{:<wide$}  {:<codes$}  {}\n",
            place(e),
            text(e, "code"),
            text(e, "message")
        );
    }
    let more = report["more"]
        .as_u64()
        .map_or(String::new(), |n| format!(", and {n} more"));
    let s = |n: usize| if n == 1 { "" } else { "s" };
    let n = all.len();
    out + &format!("{n} mistake{} in {files} file{}{more}\n", s(n), s(files))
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
            print!("{}", fixed(value));
            for warning in value["diagnostics"].as_array().into_iter().flatten() {
                let text = |key: &str| warning[key].as_str().map(clean).unwrap_or_default();
                let at = warning["start"].as_u64().unwrap_or_default();
                println!("Warning  {}  {}", text("code"), text("message"));
                println!("  {} (byte {at})", text("file"));
            }
            println!("Checked  {}   No errors", file())
        }
        #[cfg(feature = "host")]
        "env" if value["settings"].is_array() => environment(value),
        "build" => {
            println!("Built  {}", field("executable"));
            #[cfg(all(feature = "host", feature = "fast-build"))]
            crate::built_files::display(value);
        }
        "lock" => {
            println!("Locked dependencies for {}", file());
            let development = &value["development"];
            print!("{}", moved_rights(&value["programs"]));
            print!("{}", moved_rights(&development["programs"]));
            if let Some(kept) = development["kept"].as_str() {
                let why = &development["why"];
                let why = why["message"].as_str().or(why.as_str()).unwrap_or_default();
                println!("{kept} was not renewed: {why}");
            }
        }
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
        #[cfg(feature = "ide")]
        "lib" if value["removed"].is_array() => removed(value),
        #[cfg(feature = "ide")]
        "lib" if value["requiredBy"].is_array() => why(value),
        #[cfg(feature = "ide")]
        "lib" if value["updated"].is_array() => updated(value),
        "lib" if value["package"].is_string() => {
            let candidate = match value["prerelease"] == true {
                true => text!("  (there is no stable version yet)"),
                false => "",
            };
            println!(
                "Added  {}  {}{candidate}",
                field("package"),
                field("version")
            );
            #[cfg(feature = "ide")]
            added(value);
            if let Some(url) = value["notRemembered"].as_str() {
                let url = clean(url);
                println!(
                    "Your computer's list could not be changed. To allow its server: kscript lib repo add {url} --global"
                );
            }
            if let Some(url) = value["remembered"].as_str() {
                let url = clean(url);
                println!(
                    "Your computer's list now allows its server. To undo: kscript lib repo remove {url} --global"
                );
            }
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
        #[cfg(feature = "host")]
        "deploy"
            if args.iter().any(|arg| arg == "--plan")
                && (value["steps"].is_array() || value["program"].is_string()) =>
        {
            print!("{}", planned(value))
        }
        _ => println!("{}", escaped(&format!("{value:#}"))),
    }
}

/// `kscript deploy --plan` for a person: each step with its number, and what a
/// program is fed over several lines, so that it can be reviewed.
#[cfg(feature = "host")]
fn planned(plan: &Value) -> String {
    // The lines of a value: JSON that is fed as text is laid out too.
    let lines = |value: &Value| {
        let held = value.as_str().map(|text| {
            serde_json::from_str::<Value>(text)
                .ok()
                .filter(|held| held.is_object() || held.is_array())
                .map_or_else(|| text.to_owned(), |held| format!("{held:#}"))
        });
        let text = held.unwrap_or_else(|| format!("{value:#}"));
        text.lines()
            .map(|line| format!("    {}\n", clean(line)))
            .collect::<String>()
    };
    let words = |value: &Value| {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(clean)
            .collect::<Vec<_>>()
    };
    let steps = plan["steps"]
        .as_array()
        .map_or_else(|| vec![plan], |steps| steps.iter().collect());
    let mut out = String::new();
    for (at, step) in steps.iter().enumerate() {
        out += &format!("Step {} of {}\n", at + 1, steps.len());
        let mut command = vec![clean(step["program"].as_str().unwrap_or_default())];
        command.extend(words(&step["args"]));
        out += &format!("  {}\n", command.join(" "));
        for (key, value) in step.as_object().into_iter().flatten() {
            // `passEnv`, `exec` and `settings` stand once, after the steps.
            let other = matches!(
                key.as_str(),
                "program" | "args" | "steps" | "passEnv" | "exec" | "settings"
            );
            if other || value.is_null() {
                continue;
            }
            if key == "required" {
                if !words(value).is_empty() {
                    out += &format!("  required  {}\n", words(value).join(", "));
                }
            } else {
                out += &format!("  {}\n{}", clean(key), lines(value));
            }
        }
    }
    for (key, label) in [("exec", "Programs"), ("passEnv", "Variables to pass")] {
        if !words(&plan[key]).is_empty() {
            out += &format!("{label}  {}\n", words(&plan[key]).join(", "));
        }
    }
    if !plan["settings"].is_null() {
        out += &format!("Settings\n{}", lines(&plan["settings"]));
    }
    out
}

#[cfg(all(test, feature = "host"))]
mod tests {
    use super::*;

    #[test]
    fn a_plan_is_numbered_and_its_input_is_laid_out() {
        let plan = json!({"steps": [
            {"program": "docker", "args": ["compose", "up"], "required": ["KEY"],
             "input": "{\"services\":{\"web\":{\"image\":\"a\"}}}"},
            {"program": "ssh", "args": ["host"], "input": "first\nsecond\u{1b}[2J", "required": []}
        ], "exec": ["docker", "ssh"], "passEnv": ["KEY"]});
        let shown = planned(&plan);
        for line in [
            "Step 1 of 2\n  docker compose up\n",
            "  required  KEY\n",
            "      \"web\": {\n",
            "Step 2 of 2\n  ssh host\n  input\n    first\n    second\u{fffd}[2J\n",
            "Programs  docker, ssh\nVariables to pass  KEY\n",
        ] {
            assert!(shown.contains(line), "{line:?} in {shown}");
        }
        assert!(!shown.contains('\u{1b}'));
        let one = planned(&json!({"program": "docker", "args": [], "input": "x", "required": []}));
        assert!(one.starts_with("Step 1 of 1\n  docker\n"), "{one}");
    }
}

/// `kscript env` for a person.
#[cfg(feature = "host")]
fn environment(value: &Value) {
    let text = |value: &Value| match value {
        Value::Null => String::new(),
        Value::String(text) => clean(text),
        other => clean(&other.to_string()),
    };
    match value["environment"].as_str() {
        Some(name) => println!("Environment  {}  ({})", clean(name), text(&value["reason"])),
        None => println!("Environment  none"),
    }
    let rows = |key: &str| value[key].as_array().cloned().unwrap_or_default();
    let all = rows("environments");
    if !all.is_empty() {
        println!(
            "\n  {:<16} {:<8} {:<16} Declared in",
            "Name", "Default", ".env.NAME"
        );
    }
    for entry in all {
        let yes = |key: &str, word: &'static str| if entry[key] == true { word } else { "" };
        let extends = match entry["extends"].as_str().filter(|s| !s.is_empty()) {
            Some(parent) => format!("  extends {}", clean(parent)),
            None => String::new(),
        };
        println!(
            "  {:<16} {:<8} {:<16} {}{extends}",
            text(&entry["name"]),
            yes("default", "yes"),
            yes("file", "present"),
            text(&entry["from"])
        );
    }
    let settings = rows("settings");
    if !settings.is_empty() {
        println!(
            "\n  {:<24} {:<24} {:<20} Value",
            "Setting", "Variable", "From"
        );
    }
    for entry in settings {
        let shown = match (&entry["value"], entry["hidden"] == true) {
            (Value::Null, true) if entry["state"] == "set" => "<hidden>".into(),
            (Value::Null, _) => text(&entry["state"]),
            (value, _) => text(value),
        };
        let name = format!("{}.{}", text(&entry["block"]), text(&entry["field"]));
        println!(
            "  {name:<24} {:<24} {:<20} {shown}",
            text(&entry["variable"]),
            text(&entry["from"])
        );
    }
}

/// JSON escapes only what is below a space, and a terminal also obeys U+009B.
fn escaped(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c.is_control() && c != '\n' {
            out.push_str(&format!("\\u{:04x}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(feature = "ide")]
fn text(value: &Value, key: &str) -> String {
    value[key].as_str().map(clean).unwrap_or_default()
}

#[cfg(feature = "ide")]
fn words(value: &Value) -> String {
    let words = value.as_array().into_iter().flatten();
    let words: Vec<_> = words.filter_map(Value::as_str).map(clean).collect();
    words.join(", ")
}

/// What `lib add` installed, what each member is, and what the application
/// still has to allow.
#[cfg(feature = "ide")]
fn added(value: &Value) {
    let status = |item: &Value| match item["catalogue"].as_str() {
        Some(newer) => format!("kept (catalogue has {})", clean(newer)),
        None => text(item, "status"),
    };
    let members = value["members"].as_array().map_or(&[][..], Vec::as_slice);
    if !members.is_empty() {
        println!(
            "\n  {:<14} {:<24} {:<15} Status",
            "Member", "Package", "Version"
        );
    }
    for item in members {
        println!(
            "  {:<14} {:<24} {:<15} {}",
            text(item, "member"),
            text(item, "package"),
            text(item, "version"),
            status(item)
        );
    }
    let along: Vec<_> = value["installed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| {
            let package = &item["package"];
            *package != value["package"] && members.iter().all(|m| m["package"] != *package)
        })
        .collect();
    if !along.is_empty() {
        println!("\nInstalled with it");
    }
    for item in along {
        let (package, version) = (text(item, "package"), text(item, "version"));
        println!("  {package:<39} {version:<15} {}", status(item));
    }
    for item in value["allowed"].as_array().into_iter().flatten() {
        println!(
            "Allowed  {}  {}",
            text(item, "package"),
            text(item, "right")
        );
    }
    needed(value);
    let package = text(value, "package");
    if value["installed"].is_array()
        && let Some((_, name)) = package.split_once('/')
    {
        println!("\nimport \"{package}\" as {}", name.replace('-', ""));
    }
}

/// The rights that packages ask for and do not have.
#[cfg(feature = "ide")]
fn needed(value: &Value) {
    let needs = value["needs"].as_array().map_or(&[][..], Vec::as_slice);
    if !needs.is_empty() {
        println!("\nNeeds your permission (nothing was granted)");
    }
    let mut rights = vec![];
    for item in needs {
        println!("  {:<24} {}", text(item, "package"), words(&item["needs"]));
        for right in item["needs"].as_array().into_iter().flatten() {
            if let Some(right) = right.as_str().map(clean)
                && !rights.contains(&right)
            {
                rights.push(right);
            }
        }
    }
    let named = text(value, "package");
    if let Some(first) = needs.first() {
        let package = match named.is_empty() {
            true => text(first, "package"),
            false => named,
        };
        println!(
            "  To allow it: kscript lib add {package} --allow {}",
            rights.join(",")
        );
    }
}

/// What `lib update` did, or would do.
#[cfg(feature = "ide")]
fn updated(value: &Value) {
    for item in value["updated"].as_array().into_iter().flatten() {
        let [package, from, to] = ["package", "from", "to"].map(|key| text(item, key));
        println!("  {package:<28} {from} -> {to}");
    }
    for item in value["added"].as_array().into_iter().flatten() {
        let (package, version) = (text(item, "package"), text(item, "version"));
        println!("  {package:<28} {version}  new");
    }
    for item in value["kept"].as_array().into_iter().flatten() {
        let why = match item["reason"].as_str() {
            Some("changed") => "it holds changes of yours",
            Some("elsewhere") => "kscript lib add did not install it",
            Some("newer") => "newer than this KScript release",
            Some("absent") => "not in this KScript release",
            Some("local") => "it was added from a folder",
            Some("right") => "the new version needs a right",
            Some("command") => "the new version has no such command",
            Some("dropped") => "its bundle no longer lists it; lib remove takes it out",
            Some("project") => "add it in a project",
            // It has this version already.
            _ => continue,
        };
        println!("  {:<28} kept: {why}", text(item, "package"));
    }
    if value["compiles"] == false {
        println!("\nThe main program does not compile. To see why: kscript check");
    }
    needed(value);
    let any = |key: &str| value[key].as_array().is_some_and(|items| !items.is_empty());
    let mut kept = value["kept"].as_array().into_iter().flatten();
    let stayed = kept.any(|item| item["reason"] != "current");
    println!(
        "\n{}",
        match (value["changed"] == true, any("updated") || any("added")) {
            (true, _) if value["scope"] == "Global" => "Updated your user-wide tools.",
            (true, _) => "Review the change, then run: kscript lock",
            (false, true) => "Nothing was changed.",
            (false, false) if stayed => "Nothing was changed.",
            (false, false) => "Everything has the version of this KScript release.",
        }
    );
}

#[cfg(feature = "ide")]
fn removed(value: &Value) {
    for item in value["removed"].as_array().into_iter().flatten() {
        println!("Removed  {}", text(item, "package"));
        let grants = words(&item["grants"]);
        if !grants.is_empty() {
            println!("  Removed grant: {grants}");
        }
        if item["left"].is_string() {
            println!(
                "  Left {}, which was changed or is your own",
                text(item, "left")
            );
        }
    }
    let unused = value["unused"].as_array().into_iter().flatten();
    let unused: Vec<_> = unused.filter_map(Value::as_str).map(clean).collect();
    if !unused.is_empty() {
        println!("\nNo installed library needs these now. If you do not import them:");
        println!("  kscript lib remove {}", unused.join(" "));
    }
}

#[cfg(feature = "ide")]
fn why(value: &Value) {
    println!("{}  {}", text(value, "package"), text(value, "version"));
    let members = value["memberOf"].as_array().into_iter().flatten();
    let members: Vec<_> = members
        .map(|m| format!("{} as {}", text(m, "package"), text(m, "member")))
        .collect();
    for (label, value) in [
        ("Grants", words(&value["grants"])),
        ("Needed by", words(&value["requiredBy"])),
        ("Offered by", members.join(", ")),
    ] {
        let value = if value.is_empty() { "none" } else { &value };
        println!("  {label:<11} {value}");
    }
}

#[cfg(test)]
mod colour_tests {
    #[test]
    fn colour_follows_the_terminal_and_what_the_person_set() {
        let with = |terminal, set: &[(&str, &str)]| {
            super::wanted(terminal, |name| {
                let found = set.iter().find(|(key, _)| *key == name);
                found.map(|(_, value)| (*value).to_owned())
            })
        };
        assert!(with(true, &[]));
        assert!(!with(false, &[]));
        assert!(!with(true, &[("NO_COLOR", "1"), ("FORCE_COLOR", "1")]));
        assert!(with(true, &[("NO_COLOR", "")]));
        assert!(with(false, &[("FORCE_COLOR", "1")]));
        assert!(!with(true, &[("FORCE_COLOR", "0")]));
        assert!(!with(true, &[("TERM", "dumb")]));
    }
}
