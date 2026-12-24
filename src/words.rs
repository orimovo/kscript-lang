//! What a script takes from the command line, and what the person who ran it
//! is told when it stops. The CLI, the bundled runtime and generated Rust all
//! use this file, so a script means the same in each. Words are only data:
//! nothing here makes a grant, a path or code of them.
use crate::gc::Shared;
use crate::refinement::{Rule, rule_id};
use crate::runtime::{self, Place, shown};
use crate::values::{MAX_BYTES, Val};
use std::io::Write;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The rule that carries the parameters of `main`: names in `text`, types in
/// `variants` and flags in `numbers`, in order, and each default's text in
/// `fields`.
pub const MAIN: &str = "main";
pub const DEFAULT: i64 = 1;
pub const OPTIONAL: i64 = 2;
/// A named alternative has the number of its group, from one, times this.
pub const GROUP: i64 = 4;
/// The rule whose name lists where each `throw` and call was written.
pub const TRACE: &str = "trace";

/// Options of KScript itself, the first with a value. They mean the same in
/// every profile and wherever they stand, so no parameter can have their name.
const TAKES: &str = "read write edit exec read-env service connect listen listen-public workers deadline steps memory env port public socket-idle socket-head socket-per-ip pass-env step-exec docker timeout-ms";
const PLAIN: &str = "serve gc-stats audit locked json list plan help version";

const MOST: usize = 10_000;
const CALLS: usize = 16;

/// Why the words do not fit. It never holds a value somebody typed.
#[derive(Debug, Default)]
pub struct Problem {
    pub reason: &'static str,
    /// The parameter or option it is about, without its dashes.
    pub argument: String,
    /// What the parameter needs, or a name that was perhaps meant.
    pub needs: String,
}

fn problem(reason: &'static str, argument: &str, needs: String) -> Problem {
    Problem {
        reason,
        argument: shown(argument, 64),
        needs,
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (name, needs) = (&self.argument, &self.needs);
        match self.reason {
            "missing" => write!(out, "--{name} is missing: it needs {needs}"),
            "value" => write!(out, "--{name} needs {needs}"),
            "dash" => write!(
                out,
                "Write --{name}=VALUE for a value that begins with a dash"
            ),
            "repeated" => write!(out, "--{name} is given twice"),
            "choice" => write!(out, "Give exactly one of {needs}"),
            "form" => write!(out, "--{name} is an option of KScript, written without ="),
            "extra" => out.write_str("There are more words than this script takes"),
            "limit" => out.write_str("There are too many words, or too much text in them"),
            "text" => out.write_str("Every word must be UTF-8 text"),
            "file" => out.write_str("Name the script before its own words"),
            _ => {
                match name.as_str() {
                    "" => out.write_str("This script has no such option")?,
                    _ => write!(out, "This script has no option '{name}'")?,
                }
                if !needs.is_empty() {
                    write!(out, ". Did you mean --{needs}?")?;
                }
                Ok(())
            }
        }
    }
}

/// A name without its dashes and case, so `readEnv` is `read-env`.
fn plain(name: &str) -> String {
    let letters = name.chars().filter(|c| !matches!(c, '-' | '_'));
    letters.flat_map(char::to_lowercase).collect()
}

fn own<'a>() -> impl Iterator<Item = &'a str> {
    TAKES.split(' ').chain(PLAIN.split(' '))
}

/// Whether a parameter of `main` would look like an option of KScript.
#[allow(dead_code)]
pub fn reserved(name: &str) -> bool {
    own().any(|option| plain(option) == plain(name))
}

/// The arguments of this process.
pub fn typed() -> Result<Vec<String>, Problem> {
    let words = std::env::args_os().skip(1);
    words
        .map(|word| word.into_string())
        .collect::<Result<_, _>>()
        .map_err(|_| problem("text", "", String::new()))
}

/// Puts the script's own words aside. What is left are options of KScript.
/// Everything after `--` is for the script.
pub fn split(args: Vec<String>) -> Result<(Vec<String>, Vec<String>), Problem> {
    let (mut options, mut words) = (Vec::new(), Vec::new());
    let mut args = args.into_iter().peekable();
    while let Some(arg) = args.next() {
        let name = arg.strip_prefix("--").unwrap_or_default();
        if arg == "--" {
            words.push(arg);
            words.extend(args);
            break;
        } else if arg == "-h" || PLAIN.split(' ').any(|own| own == name) {
            options.push(arg);
        } else if TAKES.split(' ').any(|own| own == name) {
            options.push(arg);
            options.extend(args.next_if(|value| !value.starts_with('-')));
        } else if let Some((name, _)) = name.split_once('=')
            && own().any(|own| own == name)
        {
            return Err(problem("form", name, String::new()));
        } else {
            words.push(arg);
        }
    }
    Ok((options, words))
}

/// The words this process was started with, for each run of its program.
static WORDS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn held() -> MutexGuard<'static, Vec<String>> {
    WORDS.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn give(words: Vec<String>) {
    *held() = words;
}

/// The words as they were typed, for a program that reads its own options.
#[allow(dead_code)]
pub fn given() -> Vec<String> {
    held().clone()
}

/// Checks the words before any code runs.
pub fn check(rules: &[Rule]) -> Result<(), Problem> {
    read(rules, &held()).map(drop)
}

/// The first locals of a program: what `main` is called with.
pub fn locals(rules: &[Rule], slots: usize) -> Result<Vec<Val>, String> {
    let mut locals = vec![Val::Null; slots];
    if rules.iter().any(|rule| rule.base == MAIN) {
        let values = read(rules, &held()).map_err(|_| "KS_USAGE")?;
        for (local, value) in locals.iter_mut().zip(values) {
            *local = value;
        }
    }
    Ok(locals)
}

struct Param<'a> {
    name: &'a str,
    ty: &'a str,
    /// The type of one item, for a list.
    item: Option<&'a str>,
    flags: i64,
    /// Declared `hidden T`, so the whole value is covered.
    cover: bool,
    hidden: bool,
}

fn params(rules: &[Rule]) -> Vec<Param<'_>> {
    let main = rules.iter().filter(|rule| rule.base == MAIN);
    main.flat_map(|rule| rule.text.iter().zip(&rule.variants).zip(&rule.numbers))
        .map(|((name, ty), flags)| {
            let open = ty.strip_prefix("hidden ").unwrap_or(ty);
            let cover = open.len() < ty.len();
            let rule = rule_id(open.trim_end_matches("[]")).map(|id| &rules[id]);
            Param {
                name,
                ty: open,
                item: open.strip_suffix("[]"),
                flags: *flags,
                cover,
                hidden: cover || rule.is_some_and(|rule| rule.hidden),
            }
        })
        .collect()
}

/// What words without a name fill: first the parameters that must be given,
/// then the optional ones. A list takes every word that is left.
fn order(params: &[Param]) -> Vec<usize> {
    let of = |flags: i64| (0..params.len()).filter(move |&at| params[at].flags == flags);
    let mut order: Vec<_> = of(0).chain(of(OPTIONAL)).collect();
    let list = order.iter().position(|&at| params[at].item.is_some());
    order.truncate(list.map_or(order.len(), |at| at + 1));
    order
}

/// Whether a word can only be a name: `-5` and `-` are values.
fn dashed(word: &str) -> bool {
    let rest = word.strip_prefix('-');
    rest.is_some_and(|rest| {
        let digits = rest.strip_prefix('.').unwrap_or(rest);
        !rest.is_empty() && !digits.starts_with(|c: char| c.is_ascii_digit())
    })
}

/// The value of each parameter, null where `main` uses its default.
fn read(rules: &[Rule], words: &[String]) -> Result<Vec<Val>, Problem> {
    let params = params(rules);
    if words.len() > MOST || words.iter().map(String::len).sum::<usize>() > MAX_BYTES {
        return Err(problem("limit", "", String::new()));
    }
    let missing = |p: &Param| problem("missing", p.name, needs(p, rules));
    let mut given: Vec<Vec<&str>> = params.iter().map(|_| Vec::new()).collect();
    let mut rest = Vec::new();
    let mut words = words.iter().map(String::as_str).peekable();
    while let Some(word) = words.next() {
        if word == "--" {
            rest.extend(words);
            break;
        }
        if !dashed(word) {
            rest.push(word);
            continue;
        }
        let (name, value) = match word.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (word, None),
        };
        let long = name.strip_prefix("--");
        let Some(at) = params.iter().position(|p| Some(p.name) == long) else {
            let mut name = name.trim_start_matches('-');
            let meant = meant(name, &params);
            // What was typed can be the value of a hidden one.
            if params.iter().any(|p| p.hidden) {
                name = "";
            }
            return Err(problem("unknown", name, meant));
        };
        let p = &params[at];
        let value = match value {
            Some(value) => value,
            None if p.ty == "bool" => "true",
            None if words
                .peek()
                .is_some_and(|next| dashed(next) || *next == "--") =>
            {
                return Err(problem("dash", p.name, String::new()));
            }
            None => words.next().ok_or_else(|| missing(p))?,
        };
        if !given[at].is_empty() && p.item.is_none() {
            return Err(problem("repeated", p.name, String::new()));
        }
        given[at].push(value);
    }
    let mut rest = rest.into_iter();
    for at in order(&params) {
        if given[at].is_empty() {
            let most = if params[at].item.is_some() { MOST } else { 1 };
            given[at].extend(rest.by_ref().take(most));
        }
    }
    if rest.next().is_some() {
        return Err(problem("extra", "", String::new()));
    }
    let mut values = Vec::new();
    for (p, given) in params.iter().zip(&given) {
        if given.is_empty() {
            if p.flags == 0 {
                return Err(missing(p));
            }
            values.push(Val::Null);
            continue;
        }
        let ty = p.item.unwrap_or(p.ty);
        let mut items = Vec::new();
        for text in given {
            let value = runtime::parse(Val::Str((*text).into()), ty, rules);
            if matches!(value, Val::Null) {
                return Err(problem("value", p.name, needs(p, rules)));
            }
            items.push(value);
        }
        let value = match p.item {
            Some(_) => Val::List(Shared::new(items)),
            None => items.remove(0),
        };
        values.push(if p.cover { value.hide() } else { value });
    }
    for p in params.iter().filter(|p| p.flags >= GROUP) {
        let same = |other: &&Param| other.flags / GROUP == p.flags / GROUP;
        let members = || params.iter().zip(&values).filter(|(other, _)| same(other));
        let chosen = members().filter(|(_, v)| !matches!(v, Val::Null | Val::Bool(false)));
        let needed = members().all(|(other, _)| other.flags & OPTIONAL == 0);
        let chosen = chosen.count();
        if chosen > 1 || needed && chosen == 0 {
            let names: Vec<_> = members().map(|(p, _)| format!("--{}", p.name)).collect();
            return Err(problem("choice", p.name, names.join(", ")));
        }
    }
    Ok(values)
}

/// The name that was perhaps meant: spelled another way, or two letters off.
fn meant(name: &str, params: &[Param]) -> String {
    let typed = plain(name);
    let all = own().chain(params.iter().map(|p| p.name));
    let near = |other: &&str| {
        let other = plain(other);
        let mut row: Vec<usize> = (0..=other.len()).collect();
        for (i, a) in typed.bytes().enumerate() {
            let mut corner = std::mem::replace(&mut row[0], i + 1);
            for (j, b) in other.bytes().enumerate() {
                let least = (corner + usize::from(a != b)).min(row[j] + 1);
                let least = least.min(row[j + 1] + 1);
                corner = std::mem::replace(&mut row[j + 1], least);
            }
        }
        row[other.len()]
    };
    let best = all.min_by_key(near).filter(|other| {
        let off = near(other);
        off == 0 || off <= 2 && typed.len() > 3
    });
    best.unwrap_or_default().to_owned()
}

/// What a value of this parameter looks like, in plain words. The values that
/// a hidden one may or may not have are as secret as its own.
fn needs(p: &Param, rules: &[Rule]) -> String {
    let ty = p.item.unwrap_or(p.ty);
    let rule = rule_id(ty).map(|id| &rules[id]);
    let base = rule.map_or(ty, |rule| rule.base);
    let mut text = match base {
        "int" => "a whole number",
        "float" => "a number",
        "bool" => "true or false",
        "string" => "text",
        "duration" => "a duration, such as 90s or 1h30m",
        "money" => "an amount, such as GBP12.50",
        "handle" => "a handle, such as @ada",
        "email" => "an email address",
        "filePath" => "a file path",
        "semver" => "a version, such as 1.4.0",
        other => return format!("a valid {other}"),
    }
    .to_owned();
    let Some(rule) = rule.filter(|rule| !rule.hidden) else {
        return text;
    };
    let mut listed = rule.variants.clone();
    let named = !listed.is_empty();
    if !p.hidden {
        listed.extend(rule.text.iter().cloned());
        listed.extend(rule.numbers.iter().map(i64::to_string));
    }
    let listed = shown(&listed.join(", "), 1000);
    if named || rule.one_of && !p.hidden {
        return format!("one of {listed}");
    }
    let unit = if base == "int" { "" } else { " characters" };
    text += &match (rule.min, rule.max) {
        (Some(min), Some(max)) => format!(" from {min} to {max}{unit}"),
        (Some(min), None) => format!(" of at least {min}{unit}"),
        (None, Some(max)) => format!(" of at most {max}{unit}"),
        _ => String::new(),
    };
    if rule.pattern.is_some() {
        text = format!("{text} in the form of {}", rule.name);
    }
    if !listed.is_empty() {
        text = format!("{text}, but not {listed}");
    }
    text
}

/// The help of a script, from the signature of its `main`.
pub fn help(rules: &[Rule], command: &str) -> String {
    let params = params(rules);
    let defaults = rules.iter().find(|rule| rule.base == MAIN);
    let width = params.iter().map(|p| p.name.chars().count()).max();
    let width = width.unwrap_or_default();
    let mut usage = format!("Usage\n  {}", shown(command, 200));
    let mut lines = String::new();
    let order = order(&params);
    for &at in &order {
        let Param { name, item, .. } = params[at];
        let more = if item.is_some() { "..." } else { "" };
        usage += &match params[at].flags {
            0 => format!(" <{name}>{more}"),
            _ => format!(" [{name}]{more}"),
        };
    }
    for (at, p) in params.iter().enumerate() {
        let name = p.name;
        if !order.contains(&at) {
            let value = if p.ty == "bool" { "" } else { " VALUE" };
            usage += &format!(" [--{name}{value}]");
        }
        let takes = match p.ty {
            "bool" if p.flags & !OPTIONAL != 0 => format!("a flag, turned off by --{name}=false"),
            _ => needs(p, rules),
        };
        let mut notes = Vec::new();
        if let Some(text) = defaults.and_then(|main| main.fields.get(name)) {
            notes.push(format!("default {}", shown(text, 60)));
        } else if p.flags & (DEFAULT | OPTIONAL) != 0 {
            notes.push("optional".into());
        }
        if p.hidden {
            notes.push("hidden, but the process list shows it".into());
        }
        lines += &format!("  --{name:width$}  {takes}");
        if !notes.is_empty() {
            lines += &format!(" ({})", notes.join(", "));
        }
        lines.push('\n');
    }
    if lines.is_empty() {
        return format!("{usage}\n\nThis script takes no words.\n");
    }
    format!(
        "{usage}\n\nArguments\n{lines}\nWrite --name VALUE, or only the value where <name> stands. After -- every word is a value.\n"
    )
}

/// Starts a standalone program: help and wrong words end it here. What is
/// left are options of KScript.
#[allow(dead_code)]
pub fn begin(rules: &[Rule]) -> Vec<String> {
    let options = typed().and_then(split).and_then(|(options, words)| {
        give(words);
        if options.iter().any(|flag| flag == "--help" || flag == "-h") {
            return Ok(options);
        }
        check(rules).map(|()| options)
    });
    let command = std::env::args_os().next().unwrap_or_default();
    let command = command.to_string_lossy();
    match options {
        Ok(options) if options.iter().any(|flag| flag == "--help" || flag == "-h") => {
            // Whoever reads this may be gone.
            let _ = std::io::stdout().write_all(help(rules, &command).as_bytes());
            std::process::exit(0)
        }
        Ok(options) => options,
        Err(problem) => {
            eprintln!("KS_USAGE {problem}\n  = help: Add --help to see what this program takes");
            std::process::exit(2)
        }
    }
}

/// What a standalone program says when it stops: the code, and the message
/// and places of an exception nothing caught.
#[allow(dead_code)]
pub fn stopped(rules: &[Rule], code: &str, message: Option<&str>, places: &[Place]) -> String {
    let (function, pc) = places.first().copied().unwrap_or_default();
    let place = format!("(function {function}, instruction {pc})");
    let Some(message) = message else {
        return format!("{code} {place}");
    };
    let table = rules.iter().find(|rule| rule.base == TRACE);
    let written: Vec<_> = places
        .iter()
        .filter_map(|place| written(&table?.name, *place))
        .take(CALLS + 1)
        .collect();
    match written.as_slice() {
        [] => format!("{code} {message} {place}"),
        [at, calls @ ..] => {
            let mut text = format!("{code} {message}\n  --> {at}");
            for call in calls {
                text += "\n  = called at: ";
                text += call;
            }
            text
        }
    }
}

/// `file:line in name` of one instruction. The table has the files on its
/// first line, then for each function its number, its file's place among
/// them, its name and `instruction line` pairs.
fn written(table: &str, (function, pc): Place) -> Option<String> {
    let (files, functions) = table.split_once('\n')?;
    let number = function.to_string();
    let mut parts = functions
        .lines()
        .map(|line| line.split('\t'))
        .find_map(|mut parts| (parts.next()? == number).then_some(parts))?;
    let file = files.split('\t').nth(parts.next()?.parse().ok()?)?;
    let name = parts.next()?;
    let pc = pc.to_string();
    let mut pairs = parts.next()?.split(' ');
    while let Some(at) = pairs.next() {
        let line = pairs.next()?;
        if at == pc {
            return Some(match name {
                "" => format!("{file}:{line}"),
                _ => format!("{file}:{line} in {name}"),
            });
        }
    }
    None
}
