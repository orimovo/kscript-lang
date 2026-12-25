//! `kscript debug FILE`: the debugger for a person at a terminal. It is one
//! more client of the server that editors use, so it can do what they can and
//! no more.
use super::{Given, serve};
use crate::json::json;
use crate::{codes, lsp, terminal::clean};
use serde_json::Value;
use std::{
    collections::{HashMap, VecDeque},
    io::{self, BufRead, BufReader, IsTerminal, PipeWriter, Write},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
};

const HELP: &str = "\
break 12              b   Stop at line 12 of this file
break lib/a.kscript:3     Stop in another file
break 12 if n > 5         Stop there only when this is true
break                     List where it stops
clear 12, clear all       Do not stop there any more
continue              c   Go on to the next stop, or to the end
step                  s   Go to the next statement, also into a function
next                  n   Go to the next statement of this function
out                   o   Go on until this function returns
print order.total     p   Show a value, or what comes of an expression
names                     Show every name here and its value
where                 w   Show the calls that led here
list                  l   Show the lines around this one
pause                     Stop a running program where it is
quit                  q   End the program and the debugger
Enter alone does step, next or continue again.";

/// Lines that one answer may take, and how deep it opens a value.
const LINES: usize = 200;
const DEPTH: usize = 3;
/// How many lines `list` shows on each side.
const AROUND: usize = 4;
const TOLD: &str = "Type help for the words that work here.";

/// Prints a line. Whoever no longer reads ends the debugger, not a panic.
macro_rules! say {
    ($($words:tt)*) => {
        writeln!(io::stdout(), $($words)*)?
    };
}

enum Heard {
    Line(String),
    /// Nobody types any more.
    End,
    Message(Value),
    Gone,
}

struct Point {
    path: String,
    line: u64,
    condition: Option<String>,
}

struct Talk {
    to: PipeWriter,
    heard: Receiver<Heard>,
    /// Somebody types, so a line counts at once. A list of words from a file
    /// waits for the next stop.
    typed: bool,
    requests: i64,
    events: VecDeque<Value>,
    lines: VecDeque<String>,
    ended: bool,
    /// The calls of a paused program, the nearest first.
    frames: Option<Vec<Value>>,
    points: Vec<Point>,
    file: String,
    again: &'static str,
    texts: HashMap<String, Vec<String>>,
    code: u8,
    over: bool,
}

/// Runs the program at `file` with the rights of the command line, and answers
/// with its exit code.
pub(crate) fn run(
    given: Given<'_>,
    file: &Path,
    words: Vec<String>,
    locked: bool,
    stops: Vec<String>,
) -> io::Result<u8> {
    let (commands, to) = io::pipe()?;
    let (messages, from) = io::pipe()?;
    let (sender, heard) = channel();
    let engine = sender.clone();
    std::thread::Builder::new().spawn(move || listen(messages, &engine))?;
    std::thread::Builder::new().spawn(move || read(&sender))?;
    let file = file.to_string_lossy().into_owned();
    let launch =
        json!({"program":file,"args":words,"stopOnEntry":stops.is_empty(),"locked":locked});
    let talk = Talk {
        to,
        heard,
        typed: io::stdin().is_terminal(),
        requests: 0,
        events: VecDeque::new(),
        lines: VecDeque::new(),
        ended: false,
        frames: None,
        points: vec![],
        file,
        again: "",
        texts: HashMap::new(),
        code: 0,
        over: false,
    };
    let person = std::thread::Builder::new().spawn(move || talk.hold(launch, stops))?;
    serve(given, BufReader::new(commands), from)?;
    person
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("KS_DEBUG_IO")))
}

fn listen(messages: io::PipeReader, to: &Sender<Heard>) {
    let mut messages = BufReader::new(messages);
    while let Ok(Some(bytes)) = lsp::frame(&mut messages) {
        let Ok(message) = serde_json::from_slice(&bytes) else {
            break;
        };
        if to.send(Heard::Message(message)).is_err() {
            return;
        }
    }
    let _ = to.send(Heard::Gone);
}

fn read(to: &Sender<Heard>) {
    let mut input = io::stdin().lock();
    loop {
        let mut line = String::new();
        // A line is a word and a question, which has at most 1 KiB.
        match io::Read::take(&mut input, 64 * 1024).read_line(&mut line) {
            Ok(1..) if to.send(Heard::Line(line.trim().into())).is_ok() => {}
            _ => break,
        }
    }
    let _ = to.send(Heard::End);
}

fn text<'v>(value: &'v Value, key: &str) -> &'v str {
    value[key].as_str().unwrap_or_default()
}

/// What a refused request says, a line at a time.
fn refusal(reply: &Value) -> String {
    let said = &reply["body"]["error"]["variables"]["text"];
    let said = said.as_str().unwrap_or_else(|| text(reply, "message"));
    let lines: Vec<_> = said.lines().map(clean).collect();
    lines.join("\n")
}

impl Talk {
    fn hold(mut self, launch: Value, stops: Vec<String>) -> io::Result<u8> {
        self.request("initialize", json!({}))?;
        let started = self.request("launch", launch)?;
        if started["success"] != true {
            writeln!(io::stderr(), "{}", refusal(&started))?;
            self.leave()?;
            return Ok(3);
        }
        let filters = json!({"filters":["uncaught"]});
        self.request("setExceptionBreakpoints", filters)?;
        // With a place to stop at, the program runs until it gets there.
        for stop in &stops {
            if !self.stop_at(stop)? {
                self.leave()?;
                return Ok(3);
            }
        }
        match stops.is_empty() {
            true => say!("The program is loaded and stands at its first statement. {TOLD}"),
            false => say!("{TOLD}"),
        }
        self.request("configurationDone", json!({}))?;
        while !self.over {
            if let Some(event) = self.events.pop_front() {
                self.event(&event)?;
                continue;
            }
            let ready = self.typed || self.frames.is_some();
            if let Some(line) = ready.then(|| self.lines.pop_front()).flatten() {
                self.word(&line)?;
                continue;
            }
            if self.frames.is_some() {
                if self.ended {
                    self.leave()?;
                    break;
                }
                write!(io::stdout(), "> ")?;
                io::stdout().flush()?;
            }
            self.hear()?;
        }
        Ok(self.code)
    }

    fn hear(&mut self) -> io::Result<()> {
        match self.heard.recv().map_err(io::Error::other)? {
            Heard::Line(line) => self.lines.push_back(line),
            Heard::End => self.ended = true,
            Heard::Message(message) => self.events.push_back(message),
            Heard::Gone => return Err(io::ErrorKind::BrokenPipe.into()),
        }
        Ok(())
    }

    fn request(&mut self, command: &str, args: Value) -> io::Result<Value> {
        self.requests += 1;
        let message =
            json!({"type":"request","seq":self.requests,"command":command,"arguments":args});
        lsp::write_frame(&mut self.to, message)?;
        let before = self.events.len();
        loop {
            self.hear()?;
            let last = self.events.back().filter(|_| self.events.len() > before);
            let answers = last.is_some_and(|m| m["request_seq"] == self.requests);
            if answers && let Some(reply) = self.events.pop_back() {
                return Ok(reply);
            }
        }
    }

    fn leave(&mut self) -> io::Result<()> {
        self.over = true;
        self.request("disconnect", json!({})).map(drop)
    }

    fn event(&mut self, event: &Value) -> io::Result<()> {
        let body = &event["body"];
        match text(event, "event") {
            "output" => match text(body, "category") {
                "stdout" => {
                    write!(io::stdout(), "{}", text(body, "output"))?;
                    io::stdout().flush()?;
                }
                "stderr" => write!(io::stderr(), "{}", text(body, "output"))?,
                _ => say!("{}", clean(text(body, "output").trim_end())),
            },
            "stopped" => {
                let stack = self.request("stackTrace", json!({"threadId":1,"levels":256}))?;
                let frames = stack["body"]["stackFrames"].as_array();
                self.frames = Some(frames.cloned().unwrap_or_default());
                for line in text(body, "text").lines() {
                    say!("{}", clean(line));
                }
                self.stands(0)?;
            }
            "exited" => {
                self.code = body["exitCode"].as_u64().map_or(3, |code| code as u8);
                say!("The program has ended with exit code {}.", self.code);
            }
            "terminated" => self.leave()?,
            _ => {}
        }
        Ok(())
    }

    /// Where a call stands, with the line of its source.
    fn stands(&mut self, index: usize) -> io::Result<()> {
        let Some(frame) = self.frames.as_ref().and_then(|frames| frames.get(index)) else {
            return Ok(());
        };
        let path = text(&frame["source"], "path").to_owned();
        let line = frame["line"].as_u64().unwrap_or_default();
        let name = clean(text(frame, "name"));
        let source = lines(&mut self.texts, path);
        let source = source.get((line as usize).wrapping_sub(1));
        let source = source.map_or("", |line| line.trim());
        let path = text(&frame["source"], "path");
        say!("{}:{line}  {name}  {source}", shown(path));
        Ok(())
    }

    /// The lines around the statement where the program stands.
    fn list(&mut self) -> io::Result<()> {
        let Some(frame) = self.frames.as_ref().and_then(|frames| frames.first()) else {
            return Ok(());
        };
        let path = text(&frame["source"], "path").to_owned();
        let here = frame["line"].as_u64().unwrap_or_default() as usize;
        let source = lines(&mut self.texts, path);
        let from = here.saturating_sub(AROUND + 1);
        for (index, line) in source.iter().enumerate().skip(from).take(2 * AROUND + 1) {
            let mark = if index + 1 == here { "->" } else { "  " };
            say!("{mark} {:>5}  {line}", index + 1);
        }
        Ok(())
    }

    fn word(&mut self, line: &str) -> io::Result<()> {
        let line = if line.is_empty() { self.again } else { line };
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        self.again = "";
        match word {
            "" => {}
            "help" | "h" | "?" => say!("{HELP}"),
            "quit" | "q" | "exit" => self.leave()?,
            "break" | "b" => drop(self.stop_at(rest)?),
            "clear" => self.clear(rest)?,
            "pause" if self.frames.is_none() => {
                self.request("pause", json!({"threadId":1}))?;
            }
            "continue" | "c" | "step" | "s" | "next" | "n" | "out" | "o" | "print" | "p"
            | "names" | "where" | "w" | "list" | "l" | "pause"
                if self.frames.is_none() =>
            {
                say!("The program is running. Type pause to stop it.");
            }
            "continue" | "c" => self.go("continue", "continue")?,
            "step" | "s" => self.go("step", "stepIn")?,
            "next" | "n" => self.go("next", "next")?,
            "out" | "o" => self.go("", "stepOut")?,
            "print" | "p" => self.print(rest)?,
            "names" => self.names()?,
            "where" | "w" => {
                for index in 0..self.frames.as_ref().map_or(0, Vec::len) {
                    self.stands(index)?;
                }
            }
            "list" | "l" => self.list()?,
            "pause" => say!("It is paused already."),
            _ => say!("There is no word {}. {TOLD}", clean(word)),
        }
        Ok(())
    }

    fn go(&mut self, again: &'static str, command: &str) -> io::Result<()> {
        self.again = again;
        self.frames = None;
        self.request(command, json!({"threadId":1})).map(drop)
    }

    /// The file and line of `12` or `lib/tax.kscript:12`.
    fn place(&self, text_: &str) -> Option<(String, u64)> {
        let (path, line) = match text_.rsplit_once(':') {
            Some((path, line)) => (Some(path), line),
            None => (None, text_),
        };
        let line = line.trim().parse().ok().filter(|line| *line > 0)?;
        let path = match path {
            None => {
                let here = self.frames.as_ref().and_then(|frames| frames.first());
                here.map_or(&*self.file, |frame| text(&frame["source"], "path"))
                    .to_owned()
            }
            Some(path) => {
                let beside = Path::new(&self.file).with_file_name(path);
                let found = [PathBuf::from(path), beside];
                let found = found.iter().find_map(|path| path.canonicalize().ok());
                found.map_or(path.into(), |path| path.to_string_lossy().into_owned())
            }
        };
        Some((path, line))
    }

    /// Sends the breakpoints of one file, and answers with what they became.
    fn send(&mut self, path: &str) -> io::Result<Vec<Value>> {
        let own = self.points.iter().filter(|point| point.path == path);
        let points: Vec<_> = own
            .map(|point| json!({"line":point.line,"condition":point.condition}))
            .collect();
        let args = json!({"source":{"path":path},"breakpoints":points});
        let mut reply = self.request("setBreakpoints", args)?;
        let set = reply["body"]["breakpoints"].take();
        Ok(set.as_array().cloned().unwrap_or_default())
    }

    /// Adds a breakpoint, and answers whether the program can stop there.
    fn stop_at(&mut self, rest: &str) -> io::Result<bool> {
        if rest.is_empty() {
            if self.points.is_empty() {
                say!("It stops nowhere yet. Type break 12 to stop at line 12.");
            }
            for point in &self.points {
                let when = point.condition.as_ref();
                let when = when.map_or(String::new(), |when| format!(" if {}", clean(when)));
                say!("{}:{}{when}", shown(&point.path), point.line);
            }
            return Ok(false);
        }
        let (place, condition) = match rest.split_once(" if ") {
            Some((place, condition)) => (place, Some(condition.trim().to_owned())),
            None => (rest, None),
        };
        let Some((path, line)) = self.place(place) else {
            say!("Write break 12, break lib/a.kscript:3 or break 12 if n > 5.");
            return Ok(false);
        };
        let same = |point: &Point| point.path == path && point.line == line;
        self.points.retain(|point| !same(point));
        self.points.push(Point {
            path: path.clone(),
            line,
            condition,
        });
        let set = self.send(&path)?;
        let set = set.last();
        let verified = set.is_some_and(|point| point["verified"] == true);
        match set {
            Some(point) if verified => {
                let line = point["line"].as_u64().unwrap_or(line);
                // An empty line stops at the statement after it.
                if let Some(last) = self.points.last_mut() {
                    last.line = line;
                }
                say!("It stops at {}:{line}.", shown(&path));
            }
            set => {
                self.points.pop();
                let why = set.map_or("", |point| text(point, "message"));
                say!("It cannot stop there. {}", clean(why));
            }
        }
        Ok(verified)
    }

    fn clear(&mut self, rest: &str) -> io::Result<()> {
        let gone = match rest {
            "all" => std::mem::take(&mut self.points),
            _ => {
                let place = self.place(rest);
                let points = std::mem::take(&mut self.points);
                let (gone, kept) = points
                    .into_iter()
                    .partition(|p| place.as_ref() == Some(&(p.path.clone(), p.line)));
                self.points = kept;
                gone
            }
        };
        if gone.is_empty() {
            say!("It does not stop there. Type break to list where it does.");
        }
        for point in gone {
            self.send(&point.path)?;
            say!(
                "It no longer stops at {}:{}.",
                shown(&point.path),
                point.line
            );
        }
        Ok(())
    }

    fn here(&self) -> Value {
        let first = self.frames.as_ref().and_then(|frames| frames.first());
        first.map_or(Value::Null, |frame| frame["id"].clone())
    }

    fn print(&mut self, asked: &str) -> io::Result<()> {
        if asked.is_empty() {
            say!("Write what to show, as in print total or print items.length.");
            return Ok(());
        }
        let args = json!({"expression":asked,"frameId":self.here(),"context":"repl"});
        let reply = self.request("evaluate", args)?;
        if reply["success"] != true {
            say!("{}", refusal(&reply));
            return Ok(());
        }
        say!("{}", clean(text(&reply["body"], "result")));
        let mut left = LINES;
        self.inside(&reply["body"]["variablesReference"], 1, &mut left)
    }

    fn names(&mut self) -> io::Result<()> {
        let scopes = self.request("scopes", json!({"frameId":self.here()}))?;
        let mut left = LINES;
        for scope in scopes["body"]["scopes"].as_array().into_iter().flatten() {
            say!("{}", text(scope, "name"));
            self.inside(&scope["variablesReference"], 1, &mut left)?;
        }
        Ok(())
    }

    /// What a list, a map or a scope holds, each on a line of its own.
    fn inside(&mut self, id: &Value, depth: usize, left: &mut usize) -> io::Result<()> {
        if id.as_u64().unwrap_or_default() == 0 || depth > DEPTH || *left == 0 {
            return Ok(());
        }
        let reply = self.request("variables", json!({"variablesReference":id}))?;
        for each in reply["body"]["variables"].as_array().into_iter().flatten() {
            if *left == 0 {
                say!("There is more. Ask for a part of it.");
                return Ok(());
            }
            *left -= 1;
            let (name, value) = (clean(text(each, "name")), clean(text(each, "value")));
            say!("{:indent$}{name} = {value}", "", indent = depth * 2);
            self.inside(&each["variablesReference"], depth + 1, left)?;
        }
        Ok(())
    }
}

/// The source of a file as it was when it was first shown.
fn lines(texts: &mut HashMap<String, Vec<String>>, path: String) -> &Vec<String> {
    texts.entry(path).or_insert_with_key(|path| {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        text.lines()
            .map(|line| clean(&line.replace('\t', "    ")))
            .collect()
    })
}

fn shown(path: &str) -> String {
    clean(&codes::shorten(path))
}
