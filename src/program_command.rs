//! `kscript db migrate`: a command that a library runs as a program inside
//! the project. The library sees the project's models and files as the main
//! program does. What the main program itself does never runs.
use super::*;
use std::collections::BTreeMap;

/// Options of KScript that give the command a right or a limit. Every other
/// word is for the command.
const OPTIONS: [&str; 7] = [
    "--service",
    "--connect",
    "--read",
    "--read-env",
    "--exec",
    "--deadline",
    "--memory",
];
const FILES: usize = 64;

pub fn run(command: &str, args: &[String], human: bool) -> Result<Option<ExitCode>> {
    let Some(program) = modules::commands::program(command)? else {
        return Ok(None);
    };
    let root = env::current_dir()
        .and_then(|dir| dir.canonicalize())
        .map_err(|_| diagnostic("KS_INPUT", "Cannot read the project folder"))?;
    let entry = modules::app_main(&root)?.unwrap_or_else(|| root.join("main.kscript"));
    let (options, words, locked) = split(args)?;
    // The command has the packages of the program, checked by the same lock.
    // The lock of the environment that a `serve --migrate` runs in.
    let dev = env::var_os(crate::local_service::PRODUCTION_LOCK).is_none();
    modules::lock_auto(&modules::load(&entry, dev)?, locked)?;
    let graph = modules::load_call(&entry, &program.library, &program.function, &words)?;
    // The settings of the project are checked first, with the values a run has.
    modules::environment::mode(modules::environment::Mode::Run);
    modules::environment::ask(&mut vec![], &mut false)?;
    graph[0].start_environment()?;
    let mut compiled = compiler::compile(&graph)?;
    crate::not_in_production()?;
    if modules::environment::watched(&root, &words) {
        crate::service::show_notes();
    }
    compiled.program.arm_reads();
    compiled.program.lend();
    system::configure(&options).map_err(|code| failure(&code))?;
    system::attended();
    let refused = env::var_os(crate::local_service::NO_OPERATOR).is_some();
    if !refused && runs_migrations(&program.library, &words) {
        crate::service::operator_migrates();
    }
    runtime::printing(runtime::Printing::Held);
    let text = system::run(
        || compiled.program.run_all().map(|(text, _)| text),
        // Only `--workers` makes one, which a command does not take.
        || || Ok(String::new()),
        |fault| &fault.code,
    )
    .map_err(|fault| compiled.report(fault))?;
    let bad = || diagnostic("KS_COMMAND_RESULT", "The library returned no valid result");
    // The result is the last line. What the program printed stands before it.
    let (printed, result) = text
        .trim_end_matches('\n')
        .rsplit_once('\n')
        .unwrap_or(("", &text));
    let answer: Value = serde_json::from_str(result).map_err(|_| bad())?;
    let written = files(&root, &program.folders, &answer["files"]).ok_or_else(bad)??;
    let status = match &answer["exitCode"] {
        Value::Null => runtime::exit_code(),
        code => code
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .ok_or_else(bad)?,
    };
    let said = answer["text"].as_str().ok_or_else(bad)?;
    for line in printed.lines() {
        match human {
            true => println!("{}", terminal::clean(line)),
            // Standard output holds one document.
            false => eprintln!("{}", terminal::clean(line)),
        }
    }
    if human {
        for line in said.lines() {
            println!("{}", terminal::clean(line));
        }
    } else {
        let mut result = answer.clone();
        result["files"] = json!(written);
        result["exitCode"] = json!(status);
        println!("{}", json!({"schemaVersion":1,"result":result}));
    }
    Ok(Some(ExitCode::from(status)))
}

/// Whether the operator asked by name for migrations to run. Their provider
/// hears of it from the host, never from the program.
fn runs_migrations(library: &str, words: &[String]) -> bool {
    let action = words.first().map(String::as_str);
    library == "kscript/database" && matches!(action, Some("migrate" | "rollback" | "fresh"))
}

/// The options of KScript, the words of the command, and whether `--locked`
/// asks for the lock as it is, which then is not written.
fn split(args: &[String]) -> Result<(Vec<String>, Vec<String>, bool)> {
    let (mut options, mut words, mut locked) = (vec![], vec![], false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            words.extend(args.cloned());
            break;
        }
        if arg == "--locked" {
            locked = true;
        } else if OPTIONS.contains(&arg.as_str()) {
            let value = args.next().ok_or_else(|| {
                diagnostic("KS_COMMAND_USAGE", &format!("Write a value after {arg}"))
            })?;
            options.extend([arg.clone(), value.clone()]);
        } else {
            words.push(arg.clone());
        }
    }
    Ok((options, words, locked))
}

/// Writes the new source files the command made, all of them or none. They go
/// to the folders of the library, and cannot change a file that is there.
fn files(
    root: &Path,
    folders: &BTreeMap<String, String>,
    files: &Value,
) -> Option<Result<Vec<String>>> {
    let list = match files {
        Value::Null => return Some(Ok(vec![])),
        list => list.as_array().filter(|list| list.len() <= FILES)?,
    };
    let mut sources = BTreeMap::new();
    for file in list {
        let path = file["path"].as_str()?;
        let text = file["text"].as_str()?;
        let (folder, name) = path.split_once('/')?;
        let dir = folders.get(folder)?;
        if !modules::local_path(name) || name.contains('/') || !name.ends_with(".kscript") {
            return None;
        }
        let path = format!("{dir}/{name}");
        if sources.insert(path, text.to_owned()).is_some() {
            return None;
        }
    }
    Some(make::write(root, &sources).map(|()| sources.into_keys().collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_database_actions_that_run_migrations_mark_the_provider() {
        let marks = |library: &str, words: &str| {
            let words: Vec<_> = words.split_whitespace().map(str::to_owned).collect();
            runs_migrations(library, &words)
        };
        for words in ["migrate", "migrate --seed", "rollback --steps 2", "fresh"] {
            assert!(marks("kscript/database", words), "{words}");
        }
        for words in [
            "",
            "status",
            "check",
            "seed",
            "adopt",
            "make",
            "status migrate",
            "--plan migrate",
        ] {
            assert!(!marks("kscript/database", words), "{words}");
        }
        for library in ["kscript/queue", "acme/database", "kscript/database-extra"] {
            assert!(!marks(library, "migrate"), "{library}");
        }
    }
}
