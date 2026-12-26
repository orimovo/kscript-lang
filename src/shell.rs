//! `kscript shell`: a line is checked, runs and shows its value. It sees the
//! imports, functions, types and variables of the lines before it, which never
//! run again. A line that fails changes no variable.
#[cfg(unix)]
mod edit;

use crate::json::json;
use crate::{
    Result, codes,
    compiler::shell::{self as lines, Kind, Variable},
    diagnostic, failure, memory, misfit,
    modules::{self, environment},
    runtime, syntax,
    syntax::{S, Stmt},
    system, terminal, usage,
    values::Val,
    vm::{Fault, Op},
    words,
};
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashSet},
    io::{BufRead, ErrorKind, IsTerminal, Read, Write},
    path::Path,
    process::ExitCode,
};

/// The options of `kscript run` that make sense here.
const OPTIONS: [&str; 10] = [
    "--read",
    "--write",
    "--edit",
    "--read-env",
    "--connect",
    "--service",
    "--exec",
    "--deadline",
    "--steps",
    "--memory",
];

const ELSEWHERE: &str = "Start the shell on your own machine.";

struct Session {
    typed: modules::shell::Typed,
    dev: bool,
    /// All lines so far. One that failed is empty here, so that a place in an
    /// error is still where it was typed.
    text: String,
    /// The declarations of the earlier lines.
    kept: Vec<Stmt>,
    variables: Vec<Variable>,
}

/// The name before the first dot of `Book.Id`, which goes with `Book`.
fn family(name: &str) -> &str {
    let name = name.strip_prefix('#').unwrap_or(name);
    let end = name
        .find(['.', '#'])
        .filter(|_| !name.starts_with("import:"));
    &name[..end.unwrap_or(name.len())]
}

/// The name that a statement declares.
fn declared(stmt: &Stmt) -> Option<&str> {
    let name = match &stmt.kind {
        S::Fn(f) => &f.name,
        S::Type(t) => &t.name,
        S::AddOn(a) => &a.name,
        S::Import { alias, .. } => alias,
        S::Constant { name, .. } | S::Bind { name, .. } | S::Lambda(name, _) => name,
        _ => return None,
    };
    Some(family(name))
}

/// The name of a type that a statement declares. A model of a library, such as
/// `orm Book { .. }`, is a binding that brings the type of its rows.
fn typing(stmt: &Stmt) -> Option<&str> {
    match &stmt.kind {
        S::Type(ty) => Some(&ty.name),
        S::Bind { name, .. } => Some(name),
        _ => None,
    }
}

/// A value as a person reads it. Text has quotes, and what is hidden stays so.
fn write(value: &Val, out: &mut String) {
    match value {
        Val::Str(text) => {
            out.push_str(&serde_json::to_string(&text.to_string()).unwrap_or_default());
        }
        Val::List(items) => {
            out.push('[');
            for (at, item) in items.iter().enumerate() {
                out.push_str(if at > 0 { ", " } else { "" });
                write(item, out);
            }
            out.push(']');
        }
        Val::Map(items) => {
            out.push('{');
            for (at, (key, item)) in items.iter().enumerate() {
                out.push_str(if at > 0 { ", " } else { "" });
                out.push_str(key);
                out.push_str(": ");
                write(item, out);
            }
            out.push('}');
        }
        Val::Bytes(bytes) => out.push_str(&format!("bytes ({})", bytes.len())),
        _ => out.push_str(&value.masked_text().unwrap_or_default()),
    }
}

fn show(value: &Val, kind: &Kind) {
    if *value == Val::Null {
        return;
    }
    let mut text = String::new();
    write(value, &mut text);
    let text = terminal::clean(&text);
    // Whoever reads this may be gone, and then the next line ends it.
    let _ = writeln!(std::io::stdout().lock(), "{text}  {kind}");
}

impl Session {
    fn open(dev: bool) -> Result<Self> {
        Ok(Self {
            typed: modules::shell::Typed::open()?,
            dev,
            text: String::new(),
            kept: vec![],
            variables: vec![],
        })
    }

    /// Runs what was typed and shows the value of its last expression.
    fn line(&mut self, input: &str) -> Result<()> {
        let from = self.text.len();
        self.text.push_str(input);
        self.text.push('\n');
        let done = self.run(from);
        match &done {
            Ok(()) => self.typed.keep(),
            Err(_) => {
                if let Ok(mut typed) = codes::TYPED.lock() {
                    typed.clone_from(&self.text);
                }
                let lines = self.text[from..].matches('\n').count();
                self.text.truncate(from);
                self.text.extend(std::iter::repeat_n('\n', lines));
            }
        }
        done
    }

    fn run(&mut self, from: usize) -> Result<()> {
        let entry = self.typed.entry().to_owned();
        let placed = |mut e: Value| {
            if e.get("file").is_none() {
                e["file"] = json!(entry.to_string_lossy());
            }
            e
        };
        let mut new = syntax::typed(&self.text, from, &self.kept).map_err(placed)?;
        listed(&mut new, &self.kept);
        let Some((first, last)) = new.first().zip(new.last()) else {
            return Ok(());
        };
        let whole = (first.start, last.end);
        let here = |mut e: Value| {
            if e.get("start").is_none() {
                (e["start"], e["end"]) = (json!(whole.0), json!(whole.1));
            }
            placed(e)
        };
        let kept = self.without(&new).map_err(here)?;
        let mut stmts = kept.clone();
        stmts.extend(new.iter().cloned());
        let graph = self.typed.load(&self.text, stmts, self.dev)?;
        environment::mode(environment::Mode::Run);
        graph[0].start_environment()?;
        let names: HashSet<&str> = new.iter().filter_map(declaration).collect();
        let earlier: Vec<Variable> = self.variables.clone();
        let earlier: Vec<Variable> = earlier
            .into_iter()
            .filter(|var| !names.contains(var.name.as_str()))
            .collect();
        let mut line = lines::line(&graph, &earlier, from)?;
        crate::not_in_production()?;
        line.compiled.program.arm_reads();
        line.compiled.program.lend();
        system::renew();
        let ran = system::run(
            || line.run(&mut runtime::Output::new()),
            // Only a service has other workers.
            || || Ok((None, vec![])),
            |fault: &Fault| &fault.code,
        );
        let (value, locals) = ran.map_err(|fault| refused(&line, fault))?;
        let variables = line.keep(locals).map_err(here)?;
        if !memory::room_left() {
            return Err(here(failure(memory::CODE)));
        }
        let constants = line.constants();
        self.kept = kept;
        self.kept
            .extend(new.into_iter().filter(|stmt| match &stmt.kind {
                S::Bind { name, .. } => constants.contains(name),
                _ => declaration(stmt).is_some() || matches!(stmt.kind, S::Import { .. }),
            }));
        self.variables = variables;
        if let Some((value, kind)) = value.as_ref().zip(line.shown.as_ref()) {
            show(value, kind);
        }
        Ok(())
    }

    /// The earlier declarations that `new` does not replace. A type that a
    /// variable still needs stays as it is.
    fn without(&self, new: &[Stmt]) -> Result<Vec<Stmt>> {
        let mut names: HashSet<&str> = new.iter().filter_map(declared).collect();
        for stmt in new {
            if let S::Import { names: listed, .. } = &stmt.kind {
                names.extend(listed.iter().map(|(name, ..)| name.as_str()));
            }
        }
        let replaced = |stmt: &&Stmt| declared(stmt).is_some_and(|name| names.contains(name));
        let text = |stmt: &Stmt| self.text[stmt.start..stmt.end].trim();
        let mut changed: BTreeSet<&str> = BTreeSet::new();
        for stmt in self.kept.iter().filter(replaced) {
            let same = |new: &Stmt| typing(new) == typing(stmt) && text(new) == text(stmt);
            if let Some(name) = typing(stmt)
                && !new.iter().any(same)
            {
                changed.insert(family(name));
            }
        }
        // A type changes with one that it holds.
        loop {
            let before = changed.len();
            for stmt in &self.kept {
                let mut words = syntax::words(text(stmt)).into_iter();
                if let Some(name) = typing(stmt)
                    && words.any(|(_, word, _)| changed.contains(word))
                {
                    changed.insert(family(name));
                }
            }
            if changed.len() == before {
                break;
            }
        }
        let entry = self.typed.entry();
        let mut holding: Vec<&str> = vec![];
        for var in &self.variables {
            if var
                .types(entry)
                .iter()
                .any(|ty| changed.contains(family(ty)))
            {
                holding.push(&var.name);
            }
        }
        if !holding.is_empty() {
            return Err(lines::type_error(&holding));
        }
        let mut kept: Vec<Stmt> = self.kept.iter().filter(|s| !replaced(s)).cloned().collect();
        for stmt in &mut kept {
            if let S::Import { names: listed, .. } = &mut stmt.kind {
                listed.retain(|(name, ..)| !names.contains(name.as_str()));
            }
        }
        Ok(kept)
    }
}

/// The name of a statement that takes the place of a variable.
fn declaration(stmt: &Stmt) -> Option<&str> {
    match &stmt.kind {
        S::Fn(_) | S::Type(_) | S::AddOn(_) | S::Constant { .. } | S::Import { .. } => {
            declared(stmt)
        }
        // It takes no value from the lines before it.
        S::Bind { mode, .. } if mode == "const" => declared(stmt),
        _ => None,
    }
}

/// `import "x" { b }` after `import "x" { a }` gives both names.
fn listed(new: &mut [Stmt], kept: &[Stmt]) {
    for stmt in new {
        let S::Import { alias, names, .. } = &mut stmt.kind else {
            continue;
        };
        let earlier = kept.iter().filter_map(|stmt| match &stmt.kind {
            S::Import {
                alias: old, names, ..
            } if old == alias => Some(names),
            _ => None,
        });
        let more: Vec<_> = earlier.flatten().cloned().collect();
        let own: Vec<String> = names.iter().map(|(name, ..)| name.clone()).collect();
        names.extend(more.into_iter().filter(|(name, ..)| !own.contains(name)));
    }
}

/// The options for a host call that the shell takes. It refuses `--app-data`.
fn offered(call: &str) -> Vec<&'static str> {
    let ours = |option: &&str| OPTIONS.contains(&option.split(' ').next().unwrap_or(option));
    let all = crate::programs::options(call).iter().copied();
    all.filter(ours).collect()
}

/// The report of a run that failed. A missing right names its flag.
fn refused(line: &lines::Line, fault: Fault) -> Value {
    let program = &line.compiled.program;
    let op = program.bodies[fault.body].ops.get(fault.pc);
    let options = match op {
        Some(Op::Host(name)) => offered(&program.strings[*name]),
        _ => vec![],
    };
    let mut error = line.compiled.report(fault);
    if matches!(error["code"].as_str(), Some("KS_GRANT" | "KS_EDIT")) {
        let mut start = "with the right that it needs".to_owned();
        if let Some(last) = options.last() {
            error["flag"] = json!(last.split(' ').next());
            start = format!("as kscript shell {}", options.join(" "));
        } else if let Some(Op::Host(name)) = op
            && let [first, ..] = crate::programs::options(&program.strings[*name])
        {
            error["help"] = json!(format!(
                "The shell never has this right. Put the lines in a script and start that with {first}."
            ));
            return error;
        }
        error["help"] = json!(format!(
            "No line can add a right. Leave the shell and start it again {start}."
        ));
    }
    error
}

/// Gives the typed lines a short name in place of the file they are not.
fn named(error: &mut Value, entry: &str) {
    match error {
        Value::Object(fields) => fields.iter_mut().for_each(|(key, value)| {
            if key == "file" && *value == entry {
                *value = json!(codes::SHELL);
            }
            named(value, entry);
        }),
        Value::Array(items) => items.iter_mut().for_each(|item| named(item, entry)),
        _ => {}
    }
}

fn say(mut error: Value, entry: &Path, human: bool) {
    named(&mut error, &entry.to_string_lossy());
    let report = crate::report(error);
    if human {
        terminal::diagnostics(&report);
    } else {
        eprintln!("{report}");
    }
}

/// The words that Tab completes beside the names of the session.
#[cfg(unix)]
const WORDS: [&str; 23] = [
    "assert", "break", "catch", "const", "continue", "echo", "else", "enum", "exit", "false",
    "finally", "for", "import", "match", "null", "parallel", "return", "throw", "true", "type",
    "var", "while", "let",
];

#[cfg(unix)]
impl Session {
    fn names(&self) -> BTreeSet<String> {
        let mut names: BTreeSet<String> = WORDS.map(str::to_owned).into();
        names.extend(self.kept.iter().filter_map(declared).map(str::to_owned));
        for stmt in &self.kept {
            if let S::Import { names: listed, .. } = &stmt.kind {
                names.extend(listed.iter().map(|(name, ..)| name.clone()));
            }
        }
        names.extend(self.variables.iter().map(|var| var.name.clone()));
        names
    }
}

/// Where a person types, when the shell draws the line itself.
#[cfg(unix)]
struct Line {
    editor: edit::Editor,
    names: BTreeSet<String>,
}

#[cfg(not(unix))]
struct Line;

impl Line {
    fn open(asks: bool) -> Option<Self> {
        let draws = asks
            && std::io::stdout().is_terminal()
            && std::env::var_os("TERM").is_none_or(|term| term != "dumb")
            && crate::meter::terminal::keys().is_some();
        #[cfg(unix)]
        return draws.then(|| {
            let file = crate::global_root().ok();
            let file = file.map(|home| home.join("shell-history"));
            Self {
                editor: edit::Editor::open(file),
                names: BTreeSet::new(),
            }
        });
        #[cfg(not(unix))]
        {
            let _ = draws;
            None
        }
    }

    /// One line with its end, or nothing at the end of typing.
    fn read(&mut self, prompt: &str) -> std::io::Result<Vec<u8>> {
        #[cfg(unix)]
        return Ok(match self.editor.line(prompt, &self.names)? {
            Some(line) => format!("{line}\n").into_bytes(),
            None => vec![],
        });
        #[cfg(not(unix))]
        {
            let _ = prompt;
            Err(ErrorKind::Unsupported.into())
        }
    }
}

/// Reads what belongs together: a line, or a block up to its closing bracket.
/// More than `modules::MAX_BYTES` is one that never ends, and is not kept.
fn read(asks: bool, mut drawn: Option<&mut Line>) -> std::io::Result<Option<String>> {
    let mut text = String::new();
    let mut typing = syntax::Typing::default();
    loop {
        let prompt = if text.is_empty() { "ks> " } else { "... " };
        let start = text.len();
        let mut line = vec![];
        if let Some(drawn) = drawn.as_deref_mut() {
            line = drawn.read(prompt)?;
        } else {
            if asks {
                print!("{prompt}");
                let _ = std::io::stdout().flush();
            }
            let room = (modules::MAX_BYTES + 1).saturating_sub(start as u64);
            let mut input = std::io::stdin().lock().take(room);
            input.read_until(b'\n', &mut line)?;
        }
        if (start + line.len()) as u64 > modules::MAX_BYTES {
            return Err(ErrorKind::FileTooLarge.into());
        }
        text.push_str(std::str::from_utf8(&line).map_err(|_| ErrorKind::InvalidData)?);
        if line.is_empty() {
            if asks {
                println!();
            }
            return Ok((!text.is_empty()).then_some(text));
        }
        // Two empty lines leave a block that was opened by mistake.
        let gave_up = asks && text[..start].ends_with("\n\n") && text[start..].trim().is_empty();
        if gave_up || !typing.goes_on(&text) {
            text.truncate(text.trim_end_matches(['\r', '\n']).len());
            return Ok(Some(text));
        }
    }
}

pub(crate) fn run(args: &[String], human: bool) -> Result<ExitCode> {
    let mut given = args.to_vec();
    let (_, dev) = crate::chosen(&mut given, ELSEWHERE)?;
    let (mut options, given) = words::split(given).map_err(misfit)?;
    options.retain(|flag| flag != "--json");
    let ours = |flag: &String| !flag.starts_with("--") || OPTIONS.contains(&flag.as_str());
    if !given.is_empty() || !options.iter().all(ours) {
        return Err(usage());
    }
    system::configure(&options).map_err(|code| failure(&code))?;
    runtime::printing(runtime::Printing::Live);
    let _each = runtime::bounded();
    let mut session = Session::open(dev)?;
    let entry = session.typed.entry().to_owned();
    let asks = std::io::stdin().is_terminal();
    if asks {
        println!(
            "KScript {}. End with exit or Ctrl-D.",
            env!("CARGO_PKG_VERSION")
        );
    }
    let mut failed = false;
    let mut drawn = Line::open(asks);
    loop {
        #[cfg(unix)]
        if let Some(drawn) = &mut drawn {
            drawn.names = session.names();
        }
        let done = match read(asks, drawn.as_mut()) {
            Ok(None) => break,
            Ok(Some(text)) if text.trim() == "exit" => break,
            Ok(Some(text)) => {
                #[cfg(unix)]
                if let Some(drawn) = &mut drawn {
                    drawn.editor.keep(&text);
                }
                session.line(&text)
            }
            Err(e) if e.kind() == ErrorKind::InvalidData => {
                Err(diagnostic("KS_INPUT", "The line is not UTF-8 text"))
            }
            Err(e) if e.kind() == ErrorKind::FileTooLarge => {
                let message = "A line or block is larger than a file may be";
                let mut error = diagnostic("KS_MODULE_LIMIT", message);
                error["help"] = "Put a long program into a file and use kscript run.".into();
                return Err(error);
            }
            Err(_) => return Err(diagnostic("KS_IO", "Cannot read the next line")),
        };
        if let Err(error) = done {
            failed = true;
            say(error, &entry, human);
        }
    }
    Ok(ExitCode::from(u8::from(failed && !asks)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A report never names an option that the shell then refuses.
    #[test]
    fn only_the_options_of_the_shell_are_offered() {
        assert_eq!(crate::programs::options("hostApp"), ["--app-data"]);
        assert!(offered("hostApp").is_empty());
        assert_eq!(offered("hostCopy"), crate::programs::options("hostCopy"));
        assert_eq!(offered("hostReadOrNull"), offered("hostRead"));
        assert!(!offered("hostRead").is_empty());
    }
}
