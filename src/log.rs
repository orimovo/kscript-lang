//! One line on standard error for each thing that a program or its server logs:
//! text at a terminal, JSON for whatever collects it. Nothing hidden is in it,
//! and no value can end the line or move the cursor.
use crate::{
    runtime::report,
    system::Checked,
    values::Val::{self, Bool, Float, Hidden, Int, List, Map, Null, Str},
};
use std::sync::Mutex;
#[cfg(feature = "host")]
use std::sync::mpsc::SyncSender;
use std::{
    borrow::Cow,
    fmt::Write,
    io::IsTerminal,
    sync::{
        LazyLock,
        atomic::{AtomicU8, Ordering::Relaxed},
    },
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(feature = "testing")]
pub(crate) mod kept;

/// The most bytes of a line.
const LONGEST: usize = 16 * 1024;
/// What closes the lists, the maps and the line itself.
const END: usize = 256;
const DEPTH: usize = 32;
pub const LEVELS: [&str; 4] = ["debug", "info", "warn", "error"];
/// The logger's own. A field with such a name gets an underscore after it.
const OWN: [&str; 5] = ["time", "level", "message", "logger", "cut"];
/// Loggers of the host. Another one with such a name gets an underscore too.
const HOST: [&str; 2] = [HTTP, SCHEDULE];
const HTTP: &str = "http";
const SCHEDULE: &str = "schedule";
/// How many callers the line of a request names.
const CALLS: usize = 8;

/// The first level that is written.
static LEAST: AtomicU8 = AtomicU8::new(1);
/// 1 for text, 2 for JSON. Otherwise the terminal decides.
static SHAPE: AtomicU8 = AtomicU8::new(0);

/// What `--log-format` or `--log-level` says.
pub fn set(flag: &str, value: &str) -> Option<()> {
    let (words, at, first) = match flag {
        "--log-level" => (&LEVELS[..], &LEAST, 0),
        _ => (&["text", "json"][..], &SHAPE, 1),
    };
    let found = words.iter().position(|word| *word == value)?;
    at.store(found as u8 + first, Relaxed);
    Some(())
}

/// Where error lines go beside that, when `log.send` names a function.
#[cfg(feature = "host")]
static SINK: Mutex<Option<SyncSender<String>>> = Mutex::new(None);
/// The most lines that the function gets in one minute.
#[cfg(feature = "host")]
const A_MINUTE: usize = 60;
/// The minute in hand and how many lines it has had.
#[cfg(feature = "host")]
static SENT: Mutex<(i64, usize)> = Mutex::new((0, 0));

#[cfg(feature = "host")]
thread_local! {
    /// The thread that runs the function: what it logs is not sent again.
    static SENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Gives each error line to `sink` from here on, or to nothing.
#[cfg(feature = "host")]
pub(crate) fn send_to(sink: Option<SyncSender<String>>) {
    if let Ok(mut held) = SINK.lock() {
        *held = sink;
    }
}

#[cfg(feature = "host")]
pub(crate) fn sending() {
    SENDING.set(true);
}

#[cfg(feature = "host")]
fn sink(ms: i64) -> Option<SyncSender<String>> {
    if SENDING.get() {
        return None;
    }
    let sink = SINK.lock().ok()?.clone()?;
    let mut sent = SENT.lock().ok()?;
    let minute = ms / 60_000;
    if sent.0 != minute {
        *sent = (minute, 0);
    }
    sent.1 += 1;
    (sent.1 <= A_MINUTE).then_some(sink)
}

/// Where `--log-file` puts the lines, in place of standard error.
static FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);

/// Opens `path` to add to. A new file is for its owner alone.
pub fn file(path: &str) -> Option<()> {
    let mut options = std::fs::OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let opened = options.open(path).ok()?;
    *FILE.lock().ok()? = Some(opened);
    Some(())
}

static TERMINAL: LazyLock<bool> = LazyLock::new(|| std::io::stderr().is_terminal());

/// Asks for the terminal before a service writes. Windows keeps the question
/// waiting as long as a write to a full pipe does, and a request would wait too.
pub fn ready() {
    LazyLock::force(&TERMINAL);
}

fn text() -> bool {
    match SHAPE.load(Relaxed) {
        // A file is read later, mostly by a program.
        0 => *TERMINAL && FILE.lock().is_ok_and(|file| file.is_none()),
        shape => shape == 1,
    }
}

pub fn call(name: &str, args: &[Val]) -> Checked<Val> {
    let level = |word: &str| LEVELS.iter().position(|level| *level == word);
    match (name, args) {
        ("hostLogs", [Str(word)]) => {
            let level = level(word).ok_or("KS_ARGUMENT")?;
            Ok(Bool(written(level)))
        }
        ("hostLog", [Str(word), Str(message), from, Map(fields)]) => {
            let level = level(word).ok_or("KS_ARGUMENT")?;
            let from = match from {
                Str(from) => logger(from),
                _ => Cow::Borrowed(""),
            };
            let from = &*from;
            let named = |key| named(key, |name| fields.contains_key(name));
            let fields = || fields.iter().map(|(key, value)| (named(key), value));
            #[cfg(feature = "testing")]
            if kept::log(|| entry(level, from, message, fields())) {
                return Ok(Null);
            }
            if written(level) {
                write(level, from, message, fields());
            }
            Ok(Null)
        }
        #[cfg(feature = "testing")]
        ("hostLogged", []) => kept::logged(),
        _ => Err("KS_TYPE"),
    }
}

fn written(level: usize) -> bool {
    level >= usize::from(LEAST.load(Relaxed))
}

/// The name of a program's own logger in the line.
fn logger(name: &str) -> Cow<'_, str> {
    let same = |own: &&str| name.trim().eq_ignore_ascii_case(own);
    match HOST.iter().any(same) {
        true => Cow::Owned(format!("{name}_")),
        false => Cow::Borrowed(name),
    }
}

/// The name of a field in the line.
fn named(key: &str, taken: impl Fn(&str) -> bool) -> Cow<'_, str> {
    let mut name = Cow::Borrowed(key);
    while OWN.contains(&&*name) || name.len() > key.len() && taken(&name) {
        name.to_mut().push('_');
    }
    name
}

/// One request and its answer. Empty is not known. The names are those of the
/// program, never what a visitor chose, except `path` and `said`: they are only
/// for the developer at this computer.
#[derive(Default)]
pub struct Request<'a> {
    pub failed: bool,
    pub method: &'a str,
    /// The pattern of the route, not the address.
    pub route: &'a str,
    /// Without one nobody got an answer.
    pub status: Option<u16>,
    /// The type of a thrown error, or the code of any other failure.
    pub error: &'a str,
    /// `file:line` where it failed, and then of each caller.
    pub places: &'a [String],
    pub ms: Option<u64>,
    pub path: &'a str,
    /// What the error says.
    pub said: &'a str,
}

/// The task that a scheduler's run stopped at, and the setting that gives a
/// task more.
pub fn ran_out(message: &str, task: &str, setting: &str) {
    if written(3) {
        let (task, setting) = (Str(task.into()), Str(setting.into()));
        let fields = [("task", &task), ("setting", &setting)];
        let fields = fields.map(|(name, value)| (Cow::Borrowed(name), value));
        write(3, SCHEDULE, message, fields.into_iter());
    }
}

/// The one line that a request gets.
pub fn request(request: &Request) {
    let level = if request.failed { 3 } else { 1 };
    if !written(level) {
        return;
    }
    let text = |text: &str| (!text.is_empty()).then(|| Str(text.into()));
    let calls = request.places.iter().skip(1).take(CALLS);
    let calls: Vec<_> = calls.map(|at| Str(at.as_str().into())).collect();
    let fields = [
        ("method", text(request.method)),
        ("route", text(request.route)),
        ("status", request.status.map(|status| Int(status.into()))),
        ("error", text(request.error)),
        ("at", request.places.first().and_then(|at| text(at))),
        (
            "calls",
            (!calls.is_empty()).then(|| List(crate::gc::Shared::new(calls))),
        ),
        ("ms", request.ms.map(|ms| Int(ms as i64))),
        ("path", text(request.path)),
        // The logger has a `message` of its own.
        ("message_", text(request.said)),
    ];
    let known = fields
        .iter()
        .filter_map(|(key, value)| Some((Cow::Borrowed(*key), value.as_ref()?)));
    let message = if request.failed {
        "request failed"
    } else {
        "request answered"
    };
    write(level, HTTP, message, known);
}

/// `file:line` of each place that the program names, without repeats.
pub fn places(places: &[crate::runtime::Place], table: &str) -> Vec<String> {
    let found = places.iter().take(4 * CALLS);
    let mut found: Vec<_> = found
        .filter_map(|&place| crate::words::written(table, place))
        // A log reads the same on every system.
        .map(|at| format!("{}:{}", at.file.replace('\\', "/"), at.line()))
        .collect();
    found.dedup();
    found.truncate(CALLS + 1);
    found
}

fn write<'a>(
    level: usize,
    from: &str,
    message: &str,
    fields: impl Iterator<Item = (Cow<'a, str>, &'a Val)>,
) {
    // The clock of the machine, whatever a test or the program says it is.
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64);
    #[cfg(feature = "host")]
    let fields: Vec<_> = fields.collect();
    #[cfg(feature = "host")]
    if level == 3
        && let Some(sink) = sink(ms)
    {
        let copy = fields.iter().map(|(key, value)| (key.clone(), *value));
        // A full queue drops the line: nothing waits for the function.
        let _ = sink.try_send(json(ms, level, from, message, copy));
    }
    #[cfg(feature = "host")]
    let fields = fields.into_iter();
    let line = match text() {
        true => plain(ms, level, from, message, fields),
        false => json(ms, level, from, message, fields),
    };
    let filed = FILE.lock().is_ok_and(|mut file| {
        file.as_mut().is_some_and(|file| {
            // As standard error, it never stops the program.
            let _ = std::io::Write::write_all(file, format!("{line}\n").as_bytes());
            true
        })
    });
    if !filed {
        report(format_args!("{line}"));
    }
}

fn json<'a>(
    ms: i64,
    level: usize,
    from: &str,
    message: &str,
    fields: impl Iterator<Item = (Cow<'a, str>, &'a Val)>,
) -> String {
    let (day, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let (year, month, number) = crate::domain::civil(day);
    let mut line = Line::default();
    let _ = write!(
        line.text,
        "{{\"time\":\"{year:04}-{month:02}-{number:02}T{}.{:03}Z\",\"level\":\"{}\",\"message\":",
        clock(rest / 1000),
        rest % 1000,
        LEVELS[level],
    );
    line.quote(message);
    if !from.is_empty() {
        line.entry("logger", &Str(from.into()), 0);
    }
    for (key, value) in fields {
        if !line.entry(&key, value, 0) {
            break;
        }
    }
    line.text
        .push_str(if line.cut { ",\"cut\":true}" } else { "}" });
    line.text
}

fn plain<'a>(
    ms: i64,
    level: usize,
    from: &str,
    message: &str,
    fields: impl Iterator<Item = (Cow<'a, str>, &'a Val)>,
) -> String {
    let mut line = Line::default();
    let word = LEVELS[level].to_ascii_uppercase();
    let time = clock(ms.div_euclid(1000).rem_euclid(86_400));
    let _ = write!(line.text, "{time}Z {word:<5} ");
    if !from.is_empty() {
        line.text.push('[');
        line.name(from);
        line.text.push_str("] ");
    }
    line.message(message);
    for (key, value) in fields {
        if !line.fits(&key) {
            break;
        }
        line.text.push(' ');
        line.word(&key);
        line.text.push('=');
        match value {
            Str(text) => line.word(text),
            Null | Bool(_) | Int(_) | Float(_) | List(_) | Map(_) => {
                line.value(value, 0);
            }
            value => line.word(&words(value)),
        }
    }
    if line.cut {
        line.text.push_str(" cut=true");
    }
    line.text
}

fn clock(seconds: i64) -> String {
    let (hour, minute) = (seconds / 3600, seconds / 60 % 60);
    format!("{hour:02}:{minute:02}:{:02}", seconds % 60)
}

/// A value that is no list, map, number or text of its own.
fn words(value: &Val) -> String {
    match value {
        Hidden(_) => "<hidden>".into(),
        Val::Function(_) => "<function>".into(),
        Val::Duration(0) => "0s".into(),
        // As a person writes one.
        Val::Duration(ms) => {
            let units = [("h", 3_600_000), ("m", 60_000), ("s", 1000), ("ms", 1)];
            let whole = units.into_iter().find(|(_, size)| ms % size == 0);
            whole.map_or(String::new(), |(unit, size)| format!("{}{unit}", ms / size))
        }
        // Never text. A debugger says it the same way.
        Val::Bytes(bytes) => format!("bytes ({})", bytes.len()),
        value => value.checked_text().unwrap_or_default(),
    }
}

#[derive(Default)]
struct Line {
    text: String,
    /// Something is left out, so nothing more is added.
    cut: bool,
}

impl Line {
    /// Whether a name and the start of its value have room.
    fn fits(&mut self, key: &str) -> bool {
        // An escaped byte takes six.
        self.cut |= self.text.len() + key.len().saturating_mul(6) + 2 * END > LONGEST;
        !self.cut
    }

    /// Text on the one line of a terminal or between the quotes of JSON.
    fn escape(&mut self, text: &str, quoted: bool) {
        for c in text.chars() {
            if self.text.len() + END > LONGEST {
                self.cut = true;
                return;
            }
            match c {
                '\n' => self.text.push_str("\\n"),
                '\r' => self.text.push_str("\\r"),
                '\t' => self.text.push_str("\\t"),
                // They end a line, make a terminal show another one, or show
                // nothing and so let one name pass for another.
                '\u{61c}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{2069}'
                | '\u{feff}' => self.code(c),
                c if c.is_control() => self.code(c),
                '"' | '\\' if quoted => {
                    self.text.push('\\');
                    self.text.push(c);
                }
                c => self.text.push(c),
            }
        }
    }

    fn code(&mut self, c: char) {
        let _ = write!(self.text, "\\u{:04x}", u32::from(c));
    }

    fn quote(&mut self, text: &str) {
        self.text.push('"');
        self.escape(text, true);
        self.text.push('"');
    }

    /// A text of its own at a terminal: quoted only when it would be unclear.
    fn word(&mut self, text: &str) {
        let clear = |c: char| !c.is_whitespace() && !c.is_control() && !matches!(c, '"' | '=');
        match !text.is_empty() && text.chars().all(clear) {
            true => self.escape(text, false),
            false => self.quote(text),
        }
    }

    /// A name between brackets, which it cannot close.
    fn name(&mut self, text: &str) {
        match text.contains(['[', ']']) {
            true => self.quote(text),
            false => self.word(text),
        }
    }

    /// A sentence: quoted when it would read as a logger or as a field.
    fn message(&mut self, text: &str) {
        match text.contains(['"', '=']) || text.trim_start().starts_with('[') {
            true => self.quote(text),
            false => self.escape(text, false),
        }
    }

    /// `,"key":value`, or nothing of it.
    fn entry(&mut self, key: &str, value: &Val, depth: usize) -> bool {
        let fits = self.fits(key);
        if fits {
            if !self.text.ends_with('{') {
                self.text.push(',');
            }
            self.quote(key);
            self.text.push(':');
            self.value(value, depth);
        }
        fits
    }

    fn value(&mut self, value: &Val, depth: usize) {
        let value = value.json_view().unwrap_or(&Null);
        match value {
            List(_) | Map(_) if depth == DEPTH => {
                self.text.push_str("null");
                self.cut = true;
            }
            Null => self.text.push_str("null"),
            Bool(b) => self.text.push_str(if *b { "true" } else { "false" }),
            Int(n) => {
                let _ = write!(self.text, "{n}");
            }
            Float(n) if n.is_finite() => {
                let _ = write!(self.text, "{n:?}");
            }
            List(items) => {
                self.text.push('[');
                for (i, item) in items.iter().enumerate() {
                    if !self.fits("") {
                        break;
                    }
                    if i > 0 {
                        self.text.push(',');
                    }
                    self.value(item, depth + 1);
                }
                self.text.push(']');
            }
            Map(items) => {
                self.text.push('{');
                // A private field is for the file that declares it.
                for (key, item) in items.iter().filter(|(_, item)| !item.is_private()) {
                    if !self.entry(key, item, depth + 1) {
                        break;
                    }
                }
                self.text.push('}');
            }
            Str(text) => self.quote(text),
            value => self.quote(&words(value)),
        }
    }
}

/// What a test reads back, with the names that stand in a line. One that is too
/// large to keep says so, as a line does.
#[cfg(feature = "testing")]
fn entry<'a>(
    level: usize,
    from: &str,
    message: &str,
    fields: impl Iterator<Item = (Cow<'a, str>, &'a Val)>,
) -> Option<crate::packed::Packed> {
    let pack = |from: &str, message: &str, fields| {
        let from = match from {
            "" => Null,
            from => Str(from.into()),
        };
        let entry = [
            ("level", Str(LEVELS[level].into())),
            ("message", Str(message.into())),
            ("logger", from),
            ("fields", fields),
        ];
        let entry = entry.into_iter();
        let entry = map(entry.map(|(key, value)| (key.to_owned(), value)));
        crate::packed::Room::new(10_000, 1 << 20).pack(&entry, 0)
    };
    let fields = map(fields.map(|(key, value)| (key.into_owned(), kept(value, 0))));
    pack(from, message, fields).or_else(|| {
        let short = |text: &str| text.chars().take(LONGEST).collect::<String>();
        let cut = map([("cut".to_owned(), Bool(true))].into_iter());
        pack(&short(from), &short(message), cut)
    })
}

#[cfg(feature = "testing")]
fn map(entries: impl Iterator<Item = (String, Val)>) -> Val {
    let entries: crate::values::Entries = entries.collect();
    Map(crate::gc::Shared::new(entries))
}

#[cfg(feature = "testing")]
fn kept(value: &Val, depth: usize) -> Val {
    let value = value.json_view().unwrap_or(&Null);
    match value {
        List(_) | Map(_) if depth == DEPTH - 2 => Null,
        List(items) => {
            let items = items.iter().map(|item| kept(item, depth + 1)).collect();
            List(crate::gc::Shared::new(items))
        }
        Map(items) => map(items
            .iter()
            .filter(|(_, item)| !item.is_private())
            .map(|(key, item)| (key.clone(), kept(item, depth + 1)))),
        Hidden(_) | Val::Function(_) | Val::Native(_) => Str(words(value).into()),
        value => value.clone(),
    }
}

#[cfg(test)]
mod tests;
