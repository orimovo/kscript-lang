//! A single DAP launch over stdio. The VM suspends in its instruction loop,
//! so inspecting a frame never replays code or resets a resource budget.
use crate::json::json;
use crate::{
    compiler::{self, DebugInfo},
    embedded::Handler,
    lsp, modules, stdio,
    values::Val,
    vm::{Frame, Program},
    words,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    io::{self, BufRead, ErrorKind::InvalidData, Write},
    path::Path,
};

struct Request {
    id: i64,
    command: String,
    args: Value,
}

struct Channel<R, W> {
    input: R,
    output: W,
    protocol: Handler,
    seq: i64,
}

impl<R: BufRead, W: Write> Channel<R, W> {
    fn read(&mut self) -> io::Result<Option<Request>> {
        let Some(bytes) = lsp::frame(&mut self.input)? else {
            return Ok(None);
        };
        let mut msg: Value = serde_json::from_slice(&bytes)?;
        let id = msg["seq"].as_i64().ok_or(InvalidData)?;
        let command = msg["command"].as_str().ok_or(InvalidData)?;
        if msg["type"] != "request" || id <= 0 || command.is_empty() || command.len() > 128 {
            return Err(InvalidData.into());
        }
        Ok(Some(Request {
            id,
            command: command.into(),
            args: msg
                .get_mut("arguments")
                .map(Value::take)
                .unwrap_or_default(),
        }))
    }

    fn send(
        &mut self,
        id: Option<i64>,
        command: &str,
        data: Value,
        failure: Option<&str>,
    ) -> io::Result<()> {
        self.seq += 1;
        let args = [
            json!(self.seq),
            json!(id),
            json!(command),
            data,
            json!(failure),
        ]
        .into_iter()
        .map(stdio::from_json)
        .collect::<Result<Vec<_>, _>>()
        .map_err(io::Error::other)?;
        let response = self
            .protocol
            .call(args)
            .and_then(|v| stdio::to_json(&v))
            .map_err(io::Error::other)?;
        lsp::write_frame(&mut self.output, response)
    }

    fn reply(&mut self, req: &Request, data: Value) -> io::Result<()> {
        self.send(Some(req.id), &req.command, data, None)
    }

    fn fail(&mut self, req: &Request, reason: &str) -> io::Result<()> {
        self.send(Some(req.id), &req.command, Value::Null, Some(reason))
    }

    fn event(&mut self, name: &str, body: Value) -> io::Result<()> {
        self.send(None, name, body, None)
    }

    // Keep room for JSON escaping even for a full megabyte of control characters.
    fn output(&mut self, category: &str, mut text: &str) -> io::Result<()> {
        while !text.is_empty() {
            let (piece, rest) = text.split_at(text.floor_char_boundary(64 * 1024));
            self.event("output", json!({"category":category, "text":piece}))?;
            text = rest;
        }
        Ok(())
    }
}

struct Source {
    path: String,
    text: String,
    lines: Vec<usize>,
    executable: HashSet<usize>,
    breaks: HashSet<usize>,
}

impl Source {
    fn line(&self, byte: usize) -> usize {
        self.lines.partition_point(|&start| start <= byte)
    }
}

struct Session {
    bodies: Vec<DebugInfo>,
    names: Vec<String>,
    sources: Vec<Source>,
    on_entry: bool,
    step_depth: Option<usize>,
    first_id: usize,
    printed: usize,
}

struct Pause<'a> {
    // Suspended callers point at the instruction after Call.
    frames: Vec<(&'a Frame, usize)>,
    locals: &'a [Val],
    // Collection handles borrow immutable values only until the VM resumes.
    children: Vec<&'a Val>,
}

impl<'a> Pause<'a> {
    fn variable(&mut self, first: usize, name: &str, value: &'a Val) -> Value {
        let mut data = json!({"name":preview(name),"type":value.ty(),"variablesReference":0});
        let (key, count) = match value {
            Val::List(values) => ("indexedVariables", values.len()),
            Val::Map(values) => ("namedVariables", values.len()),
            Val::Bytes(bytes) => {
                data["value"] = json!(format!("bytes ({})", bytes.len()));
                return data;
            }
            _ => {
                data["value"] = json!(preview(&value.text()));
                return data;
            }
        };
        data["value"] = json!(format!("{} ({count})", value.ty()));
        data[key] = json!(count);
        if count != 0 {
            let idx = self
                .children
                .iter()
                .position(|&v| std::ptr::eq(v, value))
                .unwrap_or(self.children.len());
            if idx < 4096 {
                if idx == self.children.len() {
                    self.children.push(value);
                }
                data["variablesReference"] = json!(first + self.frames.len() + idx);
            }
        }
        data
    }
}

fn preview(text: &str) -> String {
    if text.len() <= 512 {
        return text.into();
    }
    format!(
        "{}…",
        &text[..text.floor_char_boundary(512 - '…'.len_utf8())]
    )
}

fn page(args: &Value, offset: &str, count: &str, limit: usize) -> Option<(usize, usize)> {
    let number = |key: &str| match args.get(key) {
        Some(n) => usize::try_from(n.as_u64()?).ok(),
        None => Some(0),
    };
    let size = number(count)?;
    Some((
        number(offset)?,
        if size == 0 { limit } else { size.min(limit) },
    ))
}

impl Session {
    fn launch(args: &Value) -> Result<(Self, Program), Value> {
        let invalid = || json!({"code":"Expected an absolute .kscript program, boolean launch flags and args as a list of text"});
        let path = args["program"]
            .as_str()
            .filter(|s| s.len() <= 4096)
            .ok_or_else(invalid)?;
        let path = Path::new(path);
        if !path.is_absolute() || path.extension().is_none_or(|e| e != "kscript") {
            return Err(invalid());
        }
        let flag = |name: &str| {
            args.get(name)
                .map_or(Ok(false), |v| v.as_bool().ok_or_else(invalid))
        };
        let words = match args.get("args") {
            None => vec![],
            Some(words) => serde_json::from_value(words.clone()).map_err(|_| invalid())?,
        };
        let on_entry = flag("stopOnEntry")?;
        let locked = flag("locked")?;
        let modules = modules::load(path, true)?;
        #[cfg(feature = "host")]
        {
            modules::environment::mode(modules::environment::Mode::Run);
            modules[0].start_environment()?;
        }
        modules::lock_auto(&modules, locked)?;
        let mut bodies = vec![];
        let compiled = compiler::compile_debug(&modules, &mut bodies)?;
        // DAP launch arguments can never grant file or network access.
        #[cfg(feature = "host")]
        if compiled
            .program
            .bodies
            .iter()
            .flat_map(|b| &b.ops)
            // Knowing the terminal and a line on standard error are neither.
            // Settings come from the project's own files, and no launch
            // argument allows a variable of the shell.
            .any(|op| {
                let crate::vm::Op::Host(name) = op else {
                    return false;
                };
                let name = &*compiled.program.strings[*name];
                !matches!(name, "hostTerminal" | "hostPrintError")
                    && !name.starts_with("hostSetting")
            })
        {
            return Err(json!({"code":"KS_DEBUG_HOST"}));
        }
        // They are the script's words, all of them: no option of KScript is read here.
        words::give(words);
        words::check::<{ words::ANYTHING }>(&compiled.program.rules)
            .map_err(|problem| json!({"code":format!("KS_USAGE {problem}")}))?;
        let mut sources = Vec::new();
        for (index, module) in modules.into_iter().enumerate() {
            let file = if index == 0 { path } else { &module.path };
            let path = file
                .to_str()
                .filter(|s| s.len() <= 4096)
                .ok_or_else(invalid)?;
            sources.push(Source {
                path: path.into(),
                lines: lsp::starts(&module.source).collect(),
                text: module.source,
                executable: HashSet::new(),
                breaks: HashSet::new(),
            });
        }
        let mut names = vec!["<main>".into()];
        for (id, body) in bodies.iter().enumerate() {
            if id > 0 {
                // Bodies after the named functions are deferred block methods.
                let name = compiled.symbols[id - 1]["name"].as_str();
                names.push(preview(name.unwrap_or(&body.name)));
            }
            let source = &mut sources[body.module];
            for &(_, byte) in &body.statements {
                source.executable.insert(source.line(byte));
            }
        }
        Ok((
            Self {
                bodies,
                names,
                sources,
                on_entry,
                step_depth: None,
                first_id: 1,
                printed: 0,
            },
            compiled.program,
        ))
    }

    // Match only already loaded source files. A breakpoint request cannot
    // open another path. Replace the old set atomically after validation.
    fn breakpoints(&mut self, args: &Value) -> Option<Value> {
        let path = args["source"]["path"].as_str()?;
        let points = args["breakpoints"].as_array().filter(|v| v.len() <= 256)?;
        let source = self
            .sources
            .iter_mut()
            .find(|s| Path::new(&s.path) == Path::new(path));
        let mut active = HashSet::new();
        let mut result = Vec::new();
        for point in points {
            let line = usize::try_from(point["line"].as_u64()?).ok()?;
            let verified = source
                .as_ref()
                .is_some_and(|s| s.executable.contains(&line))
                && ["condition", "hitCondition", "logMessage"]
                    .iter()
                    .all(|k| point[*k].is_null());
            if verified {
                active.insert(line);
            }
            result.push(json!({"line":line, "verified":verified}));
        }
        if let Some(source) = source {
            source.breaks = active;
        }
        Some(Value::Array(result))
    }

    fn stack(&self, pause: &Pause<'_>, args: &Value) -> Option<Value> {
        let (start, count) = page(args, "startFrame", "levels", 32)?;
        let mut frames = Vec::new();
        for (i, &(frame, pc)) in pause.frames.iter().enumerate().skip(start).take(count) {
            let body = &self.bodies[frame.body];
            let source = &self.sources[body.module];
            let idx = body
                .statements
                .partition_point(|&(at, _)| at <= pc)
                .checked_sub(1)?;
            let byte = body.statements[idx].1;
            let line = source.line(byte);
            let column = 1 + source
                .text
                .get(source.lines[line - 1]..byte)?
                .encode_utf16()
                .count();
            frames.push(
                json!({"id":self.first_id+i, "name":self.names[frame.body], "line":line,
                "column":column, "source":{"path":source.path}}),
            );
        }
        Some(json!({"frames":frames, "total":pause.frames.len()}))
    }

    fn inspect(&self, pause: &mut Pause<'_>, command: &str, args: &Value) -> Option<Value> {
        if command == "stackTrace" {
            return (args["threadId"] == 1).then(|| self.stack(pause, args))?;
        }
        let key = if command == "scopes" {
            "frameId"
        } else {
            "variablesReference"
        };
        let id = usize::try_from(args[key].as_u64()?).ok()?;
        let index = id.checked_sub(self.first_id)?;
        if command == "scopes" {
            pause.frames.get(index)?;
            return Some(json!(id));
        }
        let (start, count) = page(args, "start", "count", 128)?;
        let filter = match args.get("filter") {
            None => None,
            Some(v) => Some(v.as_str().filter(|f| matches!(*f, "named" | "indexed"))?),
        };
        let mut variables = Vec::new();
        if let Some(child) = index.checked_sub(pause.frames.len()) {
            match *pause.children.get(child)? {
                Val::List(values) if filter != Some("named") => {
                    for (i, v) in values.iter().enumerate().skip(start).take(count) {
                        variables.push(pause.variable(self.first_id, &format!("[{i}]"), v));
                    }
                }
                Val::Map(values) if filter != Some("indexed") => {
                    for (key, v) in values.iter().skip(start).take(count) {
                        variables.push(pause.variable(self.first_id, key, v));
                    }
                }
                _ => {}
            }
            return Some(Value::Array(variables));
        }
        if filter == Some("indexed") {
            return Some(json!([]));
        }
        let (frame, pc) = pause.frames[index];
        let mut visible = BTreeMap::new();
        for (name, slot, range) in &self.bodies[frame.body].locals {
            if range.contains(&pc) {
                // Inner scopes close first and shadow outer names.
                visible
                    .entry(name)
                    .or_insert(&pause.locals[frame.base + slot]);
            }
        }
        for (name, value) in visible.into_iter().skip(start).take(count) {
            variables.push(pause.variable(self.first_id, name, value));
        }
        Some(Value::Array(variables))
    }

    // Read commands only during configuration and while the VM is stopped.
    fn commands(
        &mut self,
        io: &mut Channel<impl BufRead, impl Write>,
        mut pause: Option<&mut Pause<'_>>,
    ) -> io::Result<bool> {
        while let Some(req) = io.read()? {
            let args = &req.args;
            let data = match req.command.as_str() {
                "disconnect" => {
                    io.reply(&req, Value::Null)?;
                    return Ok(false);
                }
                "threads" => Some(Value::Null),
                "setBreakpoints" => self.breakpoints(args),
                "setExceptionBreakpoints" if args["filters"] == json!([]) => Some(Value::Null),
                "configurationDone" if pause.is_none() => {
                    io.reply(&req, Value::Null)?;
                    return Ok(true);
                }
                "stackTrace" | "scopes" | "variables" => pause
                    .as_deref_mut()
                    .and_then(|p| self.inspect(p, &req.command, args)),
                "next" | "stepIn" | "stepOut" | "continue"
                    if pause.is_some() && args["threadId"] == 1 =>
                {
                    let depth = pause.unwrap().frames.len();
                    self.step_depth = match req.command.as_str() {
                        "next" => Some(depth),
                        "stepIn" => Some(usize::MAX),
                        "stepOut" => Some(depth - 1),
                        _ => None,
                    };
                    io.reply(&req, Value::Null)?;
                    return Ok(true);
                }
                _ => None,
            };
            match data {
                Some(value) => io.reply(&req, value)?,
                None => io.fail(&req, "Unsupported command, arguments or session state")?,
            }
        }
        Ok(false)
    }

    fn stop(&mut self, frame: &Frame, callers: &[Frame]) -> Option<&'static str> {
        let depth = callers.len() + 1;
        // The check of the settings runs ahead of the first line, so it has no
        // place in the program to show.
        let outer = callers.first().unwrap_or(frame);
        let first = self.bodies[outer.body].statements.first();
        if first.is_none_or(|&(pc, _)| outer.pc < pc) {
            return None;
        }
        let body = &self.bodies[frame.body];
        let idx = body
            .statements
            .binary_search_by_key(&frame.pc, |&(pc, _)| pc)
            .ok()?;
        if std::mem::take(&mut self.on_entry) {
            return Some("entry");
        }
        let source = &self.sources[body.module];
        if !source.breaks.is_empty() && source.breaks.contains(&source.line(body.statements[idx].1))
        {
            return Some("breakpoint");
        }
        self.step_depth
            .filter(|&target| depth <= target)
            .map(|_| "step")
    }

    fn run(
        &mut self,
        io: &mut Channel<impl BufRead, impl Write>,
        program: Program,
    ) -> io::Result<()> {
        if !self.commands(io, None)? {
            return Ok(());
        }
        let mut output = crate::runtime::Output::held();
        let mut connected = Ok(true);
        let result = program.run_to(
            &mut output,
            Some(&mut |frame, callers, locals, text| {
                let Some(reason) = self.stop(frame, callers) else {
                    return true;
                };
                let frames = std::iter::once((frame, frame.pc))
                    .chain(callers.iter().rev().map(|f| (f, f.pc - 1)))
                    .collect();
                let mut pause = Pause {
                    frames,
                    locals,
                    children: vec![],
                };
                connected = io
                    .output("stdout", &text[self.printed..])
                    .and_then(|_| io.event("stopped", json!(reason)))
                    .and_then(|_| self.commands(io, Some(&mut pause)));
                self.printed = text.len();
                self.first_id += pause.frames.len() + pause.children.len();
                matches!(connected, Ok(true))
            }),
        );
        if !connected? {
            return Ok(());
        }
        io.output("stdout", &output.text[self.printed..])?;
        let code = match result {
            Ok(()) => crate::runtime::exit_code(),
            Err(fault) => {
                let body = &self.bodies[fault.body];
                let source = &self.sources[body.module];
                let byte = body
                    .statements
                    .iter()
                    .rev()
                    .find(|&&(pc, _)| pc <= fault.pc)
                    .map_or(0, |&(_, byte)| byte);
                let mut text = format!("{}:{}: {}", source.path, source.line(byte), fault.code);
                if let Some(message) = fault.message {
                    text += &format!(" {message}");
                }
                for problem in crate::problems::lines(&fault.problems) {
                    text += &format!("\n  = {problem}");
                }
                io.output("stderr", &(text + "\n"))?;
                3
            }
        };
        io.event("exited", json!(code))?;
        io.event("terminated", Value::Null)?;
        while let Some(req) = io.read()? {
            if req.command == "disconnect" {
                io.reply(&req, Value::Null)?;
                break;
            }
            io.fail(&req, "Program exited")?;
        }
        Ok(())
    }
}

pub(crate) fn serve(input: impl BufRead, output: impl Write) -> io::Result<()> {
    let libraries =
        crate::catalogue::Catalogue::load().map_err(|e| io::Error::other(e.to_string()))?;
    let source = libraries
        .package("kscript/debug")
        .map_err(|e| io::Error::other(e.to_string()))?
        .1;
    let protocol = Handler::compile(source, "reply").map_err(io::Error::other)?;
    let mut io = Channel {
        input,
        output,
        protocol,
        seq: 0,
    };
    let mut initialized = false;
    while let Some(req) = io.read()? {
        match req.command.as_str() {
            "initialize" if !initialized => {
                if req.args["linesStartAt1"] == false
                    || req.args["columnsStartAt1"] == false
                    || !(req.args["pathFormat"].is_null() || req.args["pathFormat"] == "path")
                {
                    io.fail(&req, "Expected file paths and one-based lines and columns")?;
                    continue;
                }
                initialized = true;
                io.reply(&req, Value::Null)?;
            }
            "launch" if initialized => match Session::launch(&req.args) {
                Err(failure) => {
                    io.fail(&req, failure["code"].as_str().unwrap_or("Launch failed"))?
                }
                Ok((mut session, program)) => {
                    io.reply(&req, Value::Null)?;
                    io.event("initialized", Value::Null)?;
                    return session.run(&mut io, program);
                }
            },
            "disconnect" => return io.reply(&req, Value::Null),
            _ => io.fail(&req, "Expected initialize followed by launch")?,
        }
    }
    Ok(())
}
