//! A question to the person who runs a script, and what their terminal can
//! show. Who may ask is decided in system.rs. An answer is text from outside:
//! bounded, checked and without what could command a terminal.
use crate::{gc::Shared, meter::terminal, system::Checked, values::Val};
use std::{
    collections::BTreeMap,
    io::{self, BufRead, IsTerminal, Read, Write},
    sync::{OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};

/// The longest answer. A terminal itself passes on about 1000 characters.
const LINE: u64 = 64 * 1024;

/// Whether what the program prints goes to a terminal as it comes.
fn printing() -> bool {
    crate::runtime::live() && io::stdout().is_terminal()
}

/// Where a person sees it, and never in output that goes to a pipe or a file.
fn show(text: &str) -> Checked<()> {
    fn write(mut out: impl Write, text: &str) -> io::Result<()> {
        out.write_all(text.as_bytes())?;
        out.flush()
    }
    if printing() {
        write(io::stdout().lock(), text)
    } else {
        write(io::stderr().lock(), text)
    }
    .map_err(|_| "KS_IO")
}

/// Whether the person has ended the run. Set only where Ctrl-C leaves the
/// process alive, because the services of its environment have to stop first.
static ENDED: OnceLock<fn() -> bool> = OnceLock::new();

#[allow(dead_code)]
pub fn until(ended: fn() -> bool) {
    let _ = ENDED.set(ended);
}

fn read() -> Checked<Vec<u8>> {
    let mut line = Vec::new();
    let read = io::stdin()
        .lock()
        .take(LINE + 1)
        .read_until(b'\n', &mut line);
    read.map(|_| line).map_err(|_| "KS_IO")
}

/// A signal that is handled does not end a read. So the read then has a thread
/// of its own, and nobody waits for that one when the run ends.
fn line(stop: Option<Instant>) -> Checked<Vec<u8>> {
    waited(stop, read)
}

fn waited<T: Send + 'static>(stop: Option<Instant>, read: fn() -> Checked<T>) -> Checked<T> {
    let ended = ENDED.get();
    if ended.is_none() && stop.is_none() {
        return read();
    }
    let (sender, answer) = mpsc::channel();
    thread::Builder::new()
        .spawn(move || sender.send(read()))
        .map_err(|_| "KS_RESOURCE_LIMIT")?;
    while !ended.is_some_and(|ended| ended()) {
        if stop.is_some_and(|stop| Instant::now() >= stop) {
            return Err("KS_TIMEOUT");
        }
        match answer.recv_timeout(Duration::from_millis(50)) {
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            answer => return answer.unwrap_or(Err("KS_IO")),
        }
    }
    Err("KS_CANCELLED")
}

/// One line of standard input, or nothing at its end. Nobody waits past `stop`.
pub fn ask(question: &str, hidden: bool, stop: Option<Instant>) -> Checked<Val> {
    let typed = io::stdin().is_terminal();
    // Before the question: whoever answers at once is not shown either.
    let quiet = match hidden && typed {
        true => Some(terminal::quiet().ok_or("KS_IO")?),
        false => None,
    };
    show(question)?;
    let line = line(stop);
    drop(quiet);
    // Nobody saw the line end, so what follows would stand beside the question.
    if hidden || !typed || !line.as_ref().is_ok_and(|line| line.ends_with(b"\n")) {
        show("\n")?;
    }
    let line = line?;
    if line.is_empty() {
        return Ok(Val::Null);
    }
    if line.len() as u64 > LINE {
        return Err("KS_VALUE_LIMIT");
    }
    let line = String::from_utf8(line).map_err(|_| "KS_UTF8")?;
    let answer = Val::Str(plain(&line).into());
    Ok(if hidden { answer.hide() } else { answer })
}

/// One key that a person presses, without Enter, and without showing it.
/// Nothing when nobody types: standard input is no terminal, or ends here.
pub fn key(stop: Option<Instant>) -> Checked<Val> {
    if !io::stdin().is_terminal() {
        return Ok(Val::Null);
    }
    let keys = terminal::keys().ok_or("KS_IO")?;
    let key = waited(stop, press);
    drop(keys);
    Ok(key?.map_or(Val::Null, |key| Val::Str(key.into())))
}

fn press() -> Checked<Option<String>> {
    Ok(match next()? {
        Some(Pressed::Key(key)) => Some(key),
        _ => None,
    })
}

/// The next key that has a name, or nothing where typing has ended for good.
/// What follows it stays to be read. The terminal has to hand over each key.
pub(crate) fn next() -> Checked<Option<Pressed>> {
    let mut input = io::stdin().lock();
    loop {
        let typed = input.fill_buf().map_err(|_| "KS_IO")?;
        if typed.is_empty() {
            return Ok(None);
        }
        let (length, key) = pressed(typed);
        input.consume(length);
        if key != Pressed::Other {
            return Ok(Some(key));
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Pressed {
    Key(String),
    /// Ctrl-D, which ends typing as it does for a line.
    End,
    /// A key with no name here.
    Other,
}

/// The first key of what a terminal sent, and how many bytes it took.
pub(crate) fn pressed(typed: &[u8]) -> (usize, Pressed) {
    let named = |name: &str| Pressed::Key(name.to_owned());
    match typed {
        [0x1b, b'[' | b'O', rest @ ..] => {
            // Up to the letter or `~` that ends what a key sends.
            let end = rest.iter().position(|c| (0x40..=0x7e).contains(c));
            let Some(end) = end else {
                return (typed.len(), Pressed::Other);
            };
            let key = match &rest[..=end] {
                b"A" => named("up"),
                b"B" => named("down"),
                b"C" => named("right"),
                b"D" => named("left"),
                b"H" | b"1~" => named("home"),
                b"F" | b"4~" => named("end"),
                b"3~" => named("delete"),
                b"5~" => named("pageup"),
                b"6~" => named("pagedown"),
                _ => Pressed::Other,
            };
            (3 + end, key)
        }
        [first, ..] => {
            let key = match first {
                b'\r' | b'\n' => named("enter"),
                b'\t' => named("tab"),
                b' ' => named("space"),
                0x1b => named("escape"),
                0x08 | 0x7f => named("backspace"),
                4 => Pressed::End,
                0..0x20 => Pressed::Other,
                _ => {
                    let length = match first {
                        0xf0.. => 4,
                        0xe0.. => 3,
                        0xc0.. => 2,
                        _ => 1,
                    };
                    let one = typed.get(..length).unwrap_or(typed);
                    let key = std::str::from_utf8(one);
                    return (one.len(), key.map_or(Pressed::Other, named));
                }
            };
            (1, key)
        }
        [] => (0, Pressed::Other),
    }
}

/// Without control characters, the end of the line among them, and without
/// what an arrow or function key sends. The tab stays.
fn plain(line: &str) -> String {
    let mut kept = String::with_capacity(line.len());
    let mut rest = line.chars().peekable();
    while let Some(c) = rest.next() {
        if c == '\u{1b}' {
            match rest.next_if(|c| matches!(c, '[' | 'O')) {
                Some('[') => while rest.next_if(|c| (' '..='?').contains(c)).is_some() {},
                Some(_) => {}
                None => continue,
            }
            rest.next_if(|c| ('@'..='~').contains(c));
        } else if c == '\t' || !c.is_control() {
            kept.push(c);
        }
    }
    kept
}

/// `{input, output, live, error, colour, width}`. `asks` is whether this run may ask.
pub fn screen(asks: bool) -> Val {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let output = printing();
    let moves = set("TERM").is_none_or(|term| term != "dumb");
    let colour = set("NO_COLOR").is_none() && moves;
    let width = output.then(terminal::columns).flatten();
    Val::Map(Shared::new(BTreeMap::from([
        ("input".into(), Val::Bool(asks && io::stdin().is_terminal())),
        ("output".into(), Val::Bool(output)),
        // A terminal where a line can be drawn again.
        ("live".into(), Val::Bool(output && moves)),
        ("error".into(), Val::Bool(io::stderr().is_terminal())),
        ("colour".into(), Val::Bool(colour)),
        (
            "width".into(),
            width.map_or(Val::Null, |n| Val::Int(n.into())),
        ),
    ])))
}
