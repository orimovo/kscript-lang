//! What a script takes from the command line, and what the person who ran it
//! is told when it stops. The CLI, the bundled runtime and generated Rust all
//! use this file, so a script means the same in each. Words are only data:
//! nothing here makes a grant, a path or code of them.
use crate::gc::Shared;
use crate::problems::{Listed, lines};
use crate::refinement::{Rule, owned, rule_id};
use crate::runtime::{self, Place, shown};
use crate::values::{MAX_BYTES, Val};
use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The rule that carries the parameters of `main`: names in `text`, types in
/// `variants` and flags in `numbers`, in order, and each default's text in
/// `fields`.
pub const MAIN: &str = "main";
pub const DEFAULT: i64 = 1;
pub const OPTIONAL: i64 = 2;
/// A named alternative has the number of its group, from one, times this.
pub const GROUP: i64 = 4;

/// The name of the main rule in a program that does one job in each run.
pub const TURNS: &str = "turns";
/// The mark of a service that writes a line for every request.
#[allow(dead_code)] // Only a build with a host serves.
pub const LOGGED: &str = "logged";
/// The origins and buckets that the application lets its provider ask over
/// plain HTTP, one a line.
#[allow(dead_code)] // Only a build with a host has a provider.
pub const PLAIN_HTTP: &str = "plain_http";
/// The mark of a built `schedule.kscript`: nobody watches it, so its run has a
/// step budget.
#[allow(dead_code)]
pub const ROUNDS: &str = "rounds";
/// What such a program answers after a job, or after none came: run it again.
#[allow(dead_code)]
pub const AGAIN: u8 = 75;
/// The same after a job that failed.
#[allow(dead_code)]
pub const FAILED: u8 = 76;

/// The option of a worker that ends it between two jobs, as `main` names it.
#[allow(dead_code)]
pub const MAX_TIME: &str = "max-time";

/// How long `--max-time` lets a worker run, given by its name or in its place
/// behind the queues. `Err` for a time that is not more than none.
#[allow(dead_code)]
pub fn max_time(rules: &[Rule]) -> Result<Option<std::time::Duration>, &'static str> {
    const REFUSED: &str = "Use --max-time with a number of seconds of at least 1";
    let main = rules.iter().find(|rule| rule.base == MAIN);
    let place = main.and_then(|rule| rule.text.iter().position(|name| name == MAX_TIME));
    let values = read::<{ ANYTHING }>(rules, &held()).map_err(|_| REFUSED)?;
    match place.and_then(|place| values.get(place)) {
        Some(Val::Int(seconds)) => u64::try_from(*seconds)
            .ok()
            .filter(|seconds| *seconds > 0)
            .map(|seconds| Some(std::time::Duration::from_secs(seconds)))
            .ok_or(REFUSED),
        _ => Ok(None),
    }
}

/// Puts the word that settles a job which ran out of time in the place of the
/// command, and returns the words to put back after that turn.
#[allow(dead_code)]
pub fn settle_expired(task: &str) -> Vec<String> {
    let mut words = held();
    let before = words.clone();
    if words.first().is_some_and(|word| !word.starts_with('-')) {
        words.remove(0);
    }
    words.insert(0, format!("expired {task}"));
    before
}

/// What a built worker needs from the program that carries it.
#[allow(dead_code)]
pub struct Worker<E, S: Fn(&E)> {
    /// Starts to note a stop that is asked for.
    pub watch: fn(),
    pub stopped: fn() -> bool,
    /// The code of a failure.
    pub code: fn(&E) -> &str,
    /// Tells of a failure that the worker goes on after.
    pub say: S,
}

/// After a turn that failed, such as one without its store.
const PAUSE: std::time::Duration = std::time::Duration::from_secs(10);
const LOOK: std::time::Duration = std::time::Duration::from_millis(50);

/// Failures that would only come back, and would use up the attempts of every job.
#[allow(dead_code)]
fn ends(code: &str) -> bool {
    matches!(
        code,
        "KS_GRANT" | "KS_EDIT" | "KS_USAGE" | "KS_MEMORY" | "KS_EXIT"
    )
}

/// Runs a program once, or a worker until it has another answer. Every run has
/// a step budget of its own.
///
/// A worker goes on after a failed turn, and it ends
/// between two jobs when a stop was asked for or `--max-time` is over.
#[allow(dead_code)]
pub fn turns<T: Default, E, S: Fn(&E)>(
    rules: &[Rule],
    worker: Worker<E, S>,
    run: impl Fn() -> Result<T, E>,
) -> Result<T, E> {
    let jobs = rules.iter().any(|r| r.base == MAIN && *r.name == *TURNS);
    let rounds = rules.iter().any(|r| r.base == ROUNDS);
    let _each = (jobs || rounds).then(crate::runtime::bounded);
    let listing = held().first().is_some_and(|word| word == "list");
    let span = match jobs {
        true => max_time(rules)
            .unwrap_or_else(|why| crate::runtime::refuse(false, 2, format_args!("KS_USAGE {why}"))),
        false => None,
    };
    let until = span.and_then(|span| std::time::Instant::now().checked_add(span));
    if jobs && !listing {
        (worker.watch)();
    }
    let over = || (worker.stopped)() || until.is_some_and(|at| std::time::Instant::now() >= at);
    let mut failed = false;
    let mut first = true;
    let mut before = None;
    loop {
        let result = run();
        if let Some(words) = before.take() {
            give(words);
        }
        let result = match result {
            Ok(result) => result,
            Err(error) if !jobs => return Err(error),
            Err(error) => {
                if let Some(task) = crate::runtime::expired() {
                    before = Some(settle_expired(&task));
                    first = false;
                    continue;
                }
                let code = (worker.code)(&error);
                // Only a job runs out of steps or time. Another failure of the
                // first turn says that nothing works yet.
                if first && !matches!(code, "KS_STEP_LIMIT" | "KS_TIMEOUT") || ends(code) {
                    return Err(error);
                }
                (worker.say)(&error);
                failed = true;
                // A job that ran out is no sign that the store is away.
                let job = matches!(code, "KS_STEP_LIMIT" | "KS_TIMEOUT");
                let pause = std::time::Instant::now() + if job { LOOK } else { PAUSE };
                while !over() && std::time::Instant::now() < pause {
                    std::thread::sleep(LOOK);
                }
                if over() {
                    let _ = crate::runtime::exit(Some(Val::Int(0)));
                    return Ok(T::default());
                }
                continue;
            }
        };
        first = false;
        let code = crate::runtime::exit_code();
        // A round goes on in this process only after a library that names its
        // tasks ran one. An older one is started again from outside, as before.
        let tasked = rounds && crate::runtime::tasked(false);
        if !matches!(code, AGAIN | FAILED) || !(jobs || tasked) || crate::meter::tidy::came() {
            if failed && code == 0 {
                let _ = crate::runtime::exit(Some(Val::Int(1)));
            }
            return Ok(result);
        }
        failed |= code == FAILED;
        // Every job that was taken is settled. A planned end is no failure.
        if jobs && over() {
            let _ = crate::runtime::exit(Some(Val::Int(0)));
            return Ok(result);
        }
        if tasked {
            crate::runtime::follow();
        }
    }
}

/// Options of KScript itself, the first with a value. They mean the same in
/// every profile and wherever they stand, so no parameter can have their name.
const TAKES: &str = "read write edit exec read-env service connect connect-host listen listen-public workers deadline steps memory log-level log-format log-file env port public socket-idle socket-head socket-per-ip trust-proxy pass-env step-exec docker timeout-ms jobs tls-cert tls-key redirect-http docs-port";
const PLAIN: &str = "offline serve migrate app-data read-computer dev no-reload open-browser gc-stats timings audit locked json list plan help version stack-trace https with-docs";

const MOST: usize = 10_000;
const CALLS: usize = 16;
/// Stands for the calls that a terminal does not show.
pub const MORE: &str = "\n  ... add --stack-trace to see every call";

/// What a program takes, known when it is built. Its executable then has only
/// the code for that, and the refusal of every other word.
pub const NOTHING: u8 = 0;
/// Text, numbers and flags without rules, or lists of them.
pub const SIMPLE: u8 = 1;
pub const ANYTHING: u8 = 2;

/// Which of these a program needs.
#[allow(dead_code)]
pub fn wants(rules: &[Rule]) -> u8 {
    let main = rules.iter().filter(|rule| rule.base == MAIN);
    let kinds = main.flat_map(|rule| &rule.variants).map(|ty| {
        let open = ty.strip_prefix("hidden ").unwrap_or(ty);
        match open.trim_end_matches("[]") {
            "string" | "int" | "float" | "bool" => SIMPLE,
            _ => ANYTHING,
        }
    });
    kinds.max().unwrap_or(NOTHING)
}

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
            "extra" => out.write_str("More words than this script takes"),
            "limit" => out.write_str("Too many words, or too much text in them"),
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
fn plain<const WANTS: u8>(name: &str) -> String {
    let mut plain = name.replace(['-', '_'], "");
    if WANTS == NOTHING {
        // Only compared with the options of KScript, which are all ASCII.
        plain.make_ascii_lowercase();
        return plain;
    }
    plain.to_lowercase()
}

/// Whether a list of options has this name.
fn among(options: &str, name: &str) -> bool {
    options.split(' ').any(|option| option == name)
}

/// Whether a parameter of `main` would look like an option of KScript.
#[allow(dead_code)]
pub fn reserved(name: &str) -> bool {
    let name = plain::<ANYTHING>(name);
    let same = |option: &str| plain::<ANYTHING>(option) == name;
    let taken = TAKES.split(' ').chain(PLAIN.split(' ')).any(same);
    // The switches of `run` and `serve` that only a developer build takes.
    #[cfg(all(feature = "host", feature = "ide"))]
    let taken = taken
        || "trace watch with-worker with-scheduler"
            .split(' ')
            .any(same);
    taken
}

/// The arguments of this process.
pub fn typed() -> Result<Vec<String>, Problem> {
    let mut words = Vec::new();
    for word in std::env::args_os().skip(1) {
        let word = word.into_string();
        words.push(word.map_err(|_| problem("text", "", String::new()))?);
    }
    Ok(words)
}

/// Puts the script's own words aside. What is left are options of KScript.
/// Everything after `--` is for the script. `--stack-trace` holds from here.
pub fn split(args: Vec<String>) -> Result<(Vec<String>, Vec<String>), Problem> {
    let (mut options, mut words) = (Vec::new(), Vec::new());
    let mut args = args.into_iter().peekable();
    while let Some(arg) = args.next() {
        let name = arg.strip_prefix("--").unwrap_or_default();
        if arg == "--" {
            words.push(arg);
            words.extend(args);
            break;
        } else if arg == "--stack-trace" {
            STACK_TRACE.store(true, Ordering::Relaxed);
        } else if arg == "-h" || among(PLAIN, name) {
            options.push(arg);
        } else if among(TAKES, name) {
            options.push(arg);
            options.extend(args.next_if(|value| !value.starts_with('-')));
        } else if let Some((name, _)) = name.split_once('=')
            && (among(TAKES, name) || among(PLAIN, name))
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
    FROM_SETUP.store(false, Ordering::Relaxed);
    *held() = words;
}

/// The words of `run(args:)` in a project's file. `main` gets them as it gets
/// typed words, but nobody typed them, so they are never read as options.
#[allow(dead_code)]
pub fn give_from_setup(words: Vec<String>) {
    give(words);
    FROM_SETUP.store(true, Ordering::Relaxed);
}

static FROM_SETUP: AtomicBool = AtomicBool::new(false);

#[allow(dead_code)]
pub fn from_setup() -> bool {
    FROM_SETUP.load(Ordering::Relaxed)
}

/// The words as they were typed, for a program that reads its own options:
/// what is read here can grant a right, so a project's words are not in it.
#[allow(dead_code)]
pub fn given() -> Vec<String> {
    if FROM_SETUP.load(Ordering::Relaxed) {
        return Vec::new();
    }
    held().clone()
}

/// Checks the words before any code runs.
pub fn check<const WANTS: u8>(rules: &[Rule]) -> Result<(), Problem> {
    match WANTS {
        NOTHING => refuse(&held()),
        _ => read::<WANTS>(rules, &held()).map(drop),
    }
}

/// The first locals of a program: what `main` is called with.
pub fn locals<const WANTS: u8>(rules: &[Rule], slots: usize) -> Result<Vec<Val>, String> {
    let mut locals = vec![Val::Null; slots];
    if WANTS != NOTHING && rules.iter().any(|rule| rule.base == MAIN) {
        let values = read::<WANTS>(rules, &held()).map_err(|_| "KS_USAGE")?;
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

fn fits(words: &[String]) -> Result<(), Problem> {
    if words.len() > MOST || words.iter().map(String::len).sum::<usize>() > MAX_BYTES {
        return Err(problem("limit", "", String::new()));
    }
    Ok(())
}

/// Every word of a program that takes none is wrong.
fn refuse(words: &[String]) -> Result<(), Problem> {
    fits(words)?;
    let mut named = words.iter().take_while(|word| *word != "--");
    if let Some(word) = named.find(|word| dashed(word)) {
        let name = word.split_once('=').map_or(&**word, |(name, _)| name);
        return Err(unknown::<NOTHING>(name, &[]));
    }
    match words {
        [] => Ok(()),
        [end] if end == "--" => Ok(()),
        _ => Err(problem("extra", "", String::new())),
    }
}

/// An option that neither the script nor KScript has.
fn unknown<const WANTS: u8>(name: &str, params: &[Param]) -> Problem {
    let mut name = name.trim_start_matches('-');
    let meant = meant::<WANTS>(name, params);
    // What was typed can be the value of a hidden one.
    if params.iter().any(|p| p.hidden) {
        name = "";
    }
    problem("unknown", name, meant)
}

/// The value of each parameter, null where `main` uses its default.
fn read<const WANTS: u8>(rules: &[Rule], words: &[String]) -> Result<Vec<Val>, Problem> {
    fits(words)?;
    let params = params(rules);
    let missing = |p: &Param| problem("missing", p.name, needs::<WANTS>(p, rules));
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
            return Err(unknown::<WANTS>(name, &params));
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
            let value = match WANTS {
                ANYTHING => runtime::parse(Val::Str((*text).into()), ty, rules),
                _ => match runtime::scalar(text, ty) {
                    Some(read) => read.unwrap_or(Val::Null),
                    None => Val::Str((*text).into()),
                },
            };
            if matches!(value, Val::Null) {
                return Err(problem("value", p.name, needs::<WANTS>(p, rules)));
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
fn meant<const WANTS: u8>(name: &str, params: &[Param]) -> String {
    let typed = plain::<WANTS>(name);
    let near = |other: &str| {
        let other = plain::<WANTS>(other);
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
    let mut best = "";
    let mut least = if typed.len() > 3 { 3 } else { 1 };
    let own = [TAKES, PLAIN].into_iter().flat_map(|list| list.split(' '));
    for other in own.chain(params.iter().map(|p| p.name)) {
        let off = near(other);
        if off < least {
            (best, least) = (other, off);
        }
    }
    best.to_owned()
}

/// What a value of this parameter looks like, in plain words. The values that
/// a hidden one may or may not have are as secret as its own.
fn needs<const WANTS: u8>(p: &Param, rules: &[Rule]) -> String {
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
        "date" => "a date, such as 2026-12-25",
        "datetime" => "a time with its offset, such as 2026-12-25T10:00:00Z",
        "regex" => "a pattern, such as /[a-z]+/",
        other => return format!("a valid {other}"),
    }
    .to_owned();
    let Some(rule) = rule.filter(|rule| WANTS == ANYTHING && !rule.hidden) else {
        return text;
    };
    let named = !rule.variants.is_empty();
    let more = if p.hidden { &[][..] } else { &rule.text };
    let names = rule.variants.iter().chain(more);
    let mut listed: Vec<String> = names.map(|name| owned(name)).collect();
    if !p.hidden {
        listed.extend(rule.numbers.iter().map(i64::to_string));
    }
    let listed = shown(&listed.join(", "), 1000);
    if named || rule.one_of && !p.hidden {
        return format!("one of {listed}");
    }
    let unit = match base {
        "int" | "float" | "money" | "duration" => "",
        _ => " characters",
    };
    let bound = |n: Option<i64>| n.map(|n| bound_text(rule, n));
    text += &match (bound(rule.min), bound(rule.max)) {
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

/// A bound of a rule, written as a value of its base.
pub(crate) fn bound_text(rule: &Rule, n: i64) -> String {
    match rule.base {
        // `ordered` is its own reverse.
        "float" => Val::Float(f64::from_bits(crate::refinement::ordered_bits(n))).text(),
        "duration" => Val::Duration(n).text(),
        "money" => match rule.fields.get("#currency") {
            Some(code) => Val::Money(code.to_string().into(), n).text(),
            None => n.to_string(),
        },
        _ => n.to_string(),
    }
}

/// The help of a script, from the signature of its `main`.
pub fn help<const WANTS: u8>(rules: &[Rule], command: &str) -> String {
    let mut usage = format!("Usage\n  {}", shown(command, 200));
    let defaults = rules.iter().find(|rule| rule.base == MAIN);
    if WANTS == NOTHING || defaults.is_none() {
        return format!("{usage}\n\nThis script takes no words.\n");
    }
    let params = params(rules);
    let width = params.iter().map(|p| p.name.chars().count()).max();
    let width = width.unwrap_or_default();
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
            _ => needs::<WANTS>(p, rules),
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
    format!(
        "{usage}\n\nArguments\n{lines}\nWrite --name VALUE, or only the value where <name> stands. After -- every word is a value.\n"
    )
}

/// Starts a standalone program: help and wrong words end it here. What is
/// left are options of KScript.
#[allow(dead_code)]
pub fn begin<const WANTS: u8>(rules: &[Rule], serves: bool) -> Vec<String> {
    let problem = match typed().and_then(split) {
        Ok((options, words)) => {
            if options.iter().any(|flag| flag == "--help" || flag == "-h") {
                let command = std::env::args_os().next().unwrap_or_default();
                let text = help::<WANTS>(rules, &command.to_string_lossy());
                // Whoever reads this may be gone.
                let _ = std::io::stdout().lock().write_all(text.as_bytes());
                std::process::exit(0)
            }
            give(words);
            match check::<WANTS>(rules) {
                Ok(()) => return options,
                Err(problem) => problem,
            }
        }
        Err(problem) => problem,
    };
    crate::runtime::refuse(
        serves,
        2,
        format_args!("KS_USAGE {problem}\n  = help: Add --help to see what this program takes"),
    )
}

/// What a standalone program says when it stops: its code and place, and then
/// each call that led there. A program without `CALLS` makes none, and without
/// `LISTS` none of its failures has a list.
#[allow(dead_code)]
#[cold]
#[inline(never)]
pub fn stopped<const CALLS: bool, const LISTS: bool>(
    code: &str,
    message: Option<&str>,
    places: &[Place],
    table: &str,
    problems: &Listed,
) -> String {
    let first = places.first().copied().unwrap_or_default();
    let mut text = String::from(code);
    match written(table, first) {
        Some(at) => add(&mut text, &[" ", at.file, ":", at.at]),
        None => text += &format!(" (function {}, instruction {})", first.0, first.1),
    }
    let room = crate::memory::said(code);
    let message = message.or(room.as_deref());
    let message = message.unwrap_or_else(|| crate::faults::said(code));
    if !message.is_empty() {
        add(&mut text, &["  ", message]);
    }
    if LISTS {
        for problem in lines(problems) {
            add(&mut text, &["\n  = ", &problem]);
        }
    }
    if CALLS {
        callers(&mut text, places, table);
    }
    text
}

/// Smaller than `write!` and `concat`.
#[inline(never)]
fn add(text: &mut String, parts: &[&str]) {
    for part in parts {
        *text += part;
    }
}

fn callers(text: &mut String, places: &[Place], table: &str) {
    let most = self::calls(std::io::stderr().is_terminal());
    let (mut next, mut shown) = (1, 0);
    while let Some(&caller) = places.get(next) {
        let called = places[next - 1];
        let name = written(table, called).map_or("", |at| at.name);
        next += 1;
        let Some(at) = written(table, caller) else {
            continue;
        };
        if shown == most {
            text.push_str(MORE);
            break;
        }
        shown += 1;
        let name = if name.is_empty() { "a function" } else { name };
        add(
            text,
            &["\n  in ", name, ", called at ", at.file, ":", at.at],
        );
        // A function that calls itself from one place is one line.
        let from = next;
        while places.get(next) == Some(&caller) && caller.0 == called.0 {
            next += 1;
        }
        if next > from {
            *text += &format!(" ({} times)", next - from + 1);
        }
    }
}

/// `--stack-trace`: a terminal then shows every call.
static STACK_TRACE: AtomicBool = AtomicBool::new(false);

/// How many calls to show where a person reads them.
pub fn calls(terminal: bool) -> usize {
    match terminal && !STACK_TRACE.load(Ordering::Relaxed) {
        true => CALLS,
        false => usize::MAX,
    }
}

/// Where one instruction was written, and the function it is in.
pub struct At<'a> {
    pub file: &'a str,
    /// The line and the column, as `7:1`.
    pub at: &'a str,
    pub name: &'a str,
}

impl At<'_> {
    pub fn line(&self) -> i64 {
        number(self.at.split(':').next().unwrap_or_default()) as i64
    }
    pub fn column(&self) -> i64 {
        number(self.at.split(':').nth(1).unwrap_or_default()) as i64
    }
}

/// Finds an instruction in a table with the files on its first line. Then each
/// function has a line with its number, its file's place among them, its name
/// and `instruction line:column` pairs. One that the table leaves out cannot
/// fail or stands with the one before it.
#[cold]
#[inline(never)]
pub fn written(table: &str, (function, pc): Place) -> Option<At<'_>> {
    let mut rows = table;
    let mut files = part(&mut rows, '\n')?;
    let mut row = loop {
        let mut row = part(&mut rows, '\n')?;
        if number(part(&mut row, '\t')?) == function {
            break row;
        }
    };
    for _ in 0..number(part(&mut row, '\t')?) {
        part(&mut files, '\t')?;
    }
    let file = part(&mut files, '\t')?;
    let name = part(&mut row, '\t')?;
    let mut found = None;
    while part(&mut row, ' ').is_some_and(|at| number(at) <= pc) {
        found = part(&mut row, ' ');
    }
    // The compiler marks a call of its own with a dash.
    let at = found.filter(|at| *at != "-")?;
    Some(At { file, at, name })
}

/// Takes what stands before `end`, or all that is left.
#[inline(never)]
fn part<'a>(text: &mut &'a str, end: char) -> Option<&'a str> {
    if text.is_empty() {
        return None;
    }
    let at = text.bytes().position(|b| b == end as u8);
    let (found, rest) = text.split_at(at.unwrap_or(text.len()));
    *text = rest.get(1..).unwrap_or_default();
    Some(found)
}

/// The compiler wrote the table, so a number is only digits.
#[inline(never)]
fn number(text: &str) -> usize {
    let digit = |n: usize, b: u8| n.wrapping_mul(10).wrapping_add(usize::from(b & 15));
    text.bytes().fold(0, digit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_shows_sixteen_calls_unless_it_is_asked_for_all() {
        // Three functions of two files. The compiler made the call at 9 itself.
        let table =
            "a.kscript\tb.kscript\n0\t0\t\t2 7:1 9 -\n1\t0\tone\t0 2:5 4 3:9\n2\t1\ttwo\t3 1:4";
        let places: Vec<Place> = (0..60).map(|n| (1 + n % 2, 5)).collect();
        let told = |table: &str| {
            stopped::<true, true>("KS_INDEX", None, &places, table, &Default::default())
        };
        assert!(told(table).contains("a.kscript:3:9") && !told("").contains("kscript:"));
        let words = ["--stack-trace", "--steps", "9"].map(str::to_owned);
        assert_eq!((calls(true), calls(false)), (CALLS, usize::MAX));
        let (options, _) = split(words.into()).unwrap();
        assert_eq!((options.len(), calls(true)), (2, usize::MAX));
        STACK_TRACE.store(false, Ordering::Relaxed);
        // After the end of the options it is a word of the script.
        let (options, words) = split(["--", "--stack-trace"].map(str::to_owned).into()).unwrap();
        assert_eq!((options.len(), words.len(), calls(true)), (0, 2, CALLS));
        let at = |place| written(table, place).map(|at| (at.file, at.line(), at.at, at.name));
        assert_eq!(at((1, 3)), Some(("a.kscript", 2, "2:5", "one")));
        assert_eq!(at((1, 400)), Some(("a.kscript", 3, "3:9", "one")));
        assert_eq!(at((2, 3)), Some(("b.kscript", 1, "1:4", "two")));
        assert_eq!(at((0, 2)), Some(("a.kscript", 7, "7:1", "")));
        assert_eq!([at((0, 1)), at((0, 9)), at((2, 2)), at((3, 0))], [None; 4]);
    }
}
