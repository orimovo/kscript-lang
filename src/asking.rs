//! A question to the person who runs a script, and what their terminal can
//! show. Who may ask is decided in system.rs. An answer is text from outside:
//! bounded, checked and without what could command a terminal.
use crate::{gc::Shared, meter::terminal, system::Checked, values::Val};
use std::{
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

/// What one key press sends: a character, or the few bytes of an arrow.
fn pressed() -> Checked<Vec<u8>> {
    let mut bytes = [0; 16];
    let read = io::stdin().lock().read(&mut bytes);
    read.map(|n| bytes[..n].to_vec()).map_err(|_| "KS_IO")
}

fn line(stop: Option<Instant>) -> Checked<Vec<u8>> {
    waited(read, stop)
}

/// A signal that is handled does not end a read. So the read then has a thread
/// of its own, and nobody waits for that one when the run ends.
fn waited(read: fn() -> Checked<Vec<u8>>, stop: Option<Instant>) -> Checked<Vec<u8>> {
    let ended = ENDED.get();
    if ended.is_none() && stop.is_none() && !crate::meter::tidy::watching() {
        return read();
    }
    let (sender, answer) = mpsc::channel();
    thread::Builder::new()
        .spawn(move || sender.send(read()))
        .map_err(|_| "KS_RESOURCE_LIMIT")?;
    while !ended.is_some_and(|ended| ended()) && !crate::meter::tidy::pending() {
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

/// The next key at a terminal, after the question. Nothing when standard input
/// is no terminal: what comes through a pipe is not a key and is not read.
pub fn key(question: &str, stop: Option<Instant>) -> Checked<Val> {
    if !io::stdin().is_terminal() {
        return Ok(Val::Null);
    }
    let one = terminal::one_key().ok_or("KS_IO")?;
    show(question)?;
    let bytes = waited(pressed, stop);
    drop(one);
    show("\n")?;
    let bytes = bytes?;
    Ok(match bytes.is_empty() {
        true => Val::Null,
        false => Val::Str(named(&String::from_utf8_lossy(&bytes)).into()),
    })
}

/// A key by name, or the character it typed. "" for one that has neither.
fn named(sent: &str) -> String {
    match sent {
        "\r" | "\n" | "\r\n" => "enter",
        "\t" => "tab",
        "\u{1b}" => "escape",
        "\u{7f}" | "\u{8}" => "backspace",
        "\u{1b}[A" => "up",
        "\u{1b}[B" => "down",
        "\u{1b}[C" => "right",
        "\u{1b}[D" => "left",
        // Another key that sends a sequence, such as F5, has no name here.
        _ if sent.starts_with('\u{1b}') => "",
        _ => return sent.chars().filter(|c| !c.is_control()).take(1).collect(),
    }
    .to_owned()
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

/// `{input, output, error, colour, width}`. `asks` is whether this run may ask.
pub fn screen(asks: bool) -> Val {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let output = printing();
    let colour = set("NO_COLOR").is_none() && set("TERM").is_none_or(|term| term != "dumb");
    let width = output.then(terminal::columns).flatten();
    Val::Map(Shared::new(crate::values::Entries::from([
        ("input".into(), Val::Bool(asks && io::stdin().is_terminal())),
        ("output".into(), Val::Bool(output)),
        ("error".into(), Val::Bool(io::stderr().is_terminal())),
        ("colour".into(), Val::Bool(colour)),
        (
            "width".into(),
            width.map_or(Val::Null, |n| Val::Int(n.into())),
        ),
    ])))
}
