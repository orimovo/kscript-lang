//! One program for an editor that speaks DAP over stdio. The VM asks before
//! each instruction, so inspecting a frame never replays code or resets a
//! resource budget.
mod ask;
mod points;
pub(crate) mod talk;
mod view;
mod wire;

use crate::json::json;
use crate::{
    codes,
    compiler::{self, DebugInfo, Debugging, inspect::Wants},
    lsp, modules,
    runtime::{self, Output},
    values::Val,
    vm::{Fault, Frame, Live, Moment, Program},
    words,
};
use ask::{Asker, Place, mistake, said};
use points::Points;
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    io::{self, BufRead, Write},
    path::Path,
    rc::Rc,
    sync::Arc,
};
use view::{Failure, Pause, clipped, preview, text};
use wire::{Heard, Request, Wire};

/// Lists and maps whose content one pause can show.
const HOLDS_MOST: usize = 4096;
/// A program that reaches no statement for so long is paused anywhere.
const PATIENCE: usize = 10_000;
/// The longest log line, and all of them in one session.
const LINE: usize = 4 * 1024;
const LOGGED: usize = 1024 * 1024;
const UNSUPPORTED: &str = "Unsupported command, arguments or session state";

struct Source {
    path: String,
    text: String,
    lines: Vec<usize>,
    /// The first statement of each line that has one, and where it is compiled.
    starts: BTreeMap<usize, usize>,
    places: HashMap<usize, (usize, usize)>,
}

impl Source {
    fn line(&self, byte: usize) -> usize {
        self.lines.partition_point(|&start| start <= byte)
    }

    /// The line and column of a byte, as an editor counts them.
    fn position(&self, byte: usize) -> Option<(usize, usize)> {
        let line = self.line(byte);
        let before = self.text.get(self.lines[line - 1]..byte)?;
        Some((line, 1 + before.encode_utf16().count()))
    }
}

/// The compiled program, as its source sees it.
struct Code {
    bodies: Vec<DebugInfo>,
    names: Vec<String>,
    sources: Vec<Source>,
    constants: Vec<Vec<(String, Val)>>,
    /// For each instruction of a body, one more than the statement it starts.
    starts: Vec<Vec<u32>>,
}

impl Code {
    /// Whether a program is at its first line. The check of its settings runs
    /// ahead of that, and has no place to show.
    fn begun(&self, outer: &Frame) -> bool {
        let first = self.bodies[outer.body].statements.first();
        first.is_none_or(|&(pc, _)| outer.pc >= pc)
    }

    /// The byte of the statement that starts at this instruction.
    fn start(&self, body: usize, pc: usize) -> Option<usize> {
        let index = self.starts[body].get(pc).and_then(|at| at.checked_sub(1))?;
        Some(self.bodies[body].statements[index as usize].1)
    }

    /// The byte of the statement that this instruction is a part of.
    fn statement(&self, body: usize, pc: usize) -> usize {
        let statements = &self.bodies[body].statements;
        let index = statements.partition_point(|&(at, _)| at <= pc);
        statements
            .get(index.saturating_sub(1))
            .map_or(0, |&(_, byte)| byte)
    }
}

/// Why the program stops.
struct Stop {
    reason: &'static str,
    description: Option<&'static str>,
    text: Option<String>,
    points: Vec<usize>,
    failure: Option<Failure>,
}

impl Stop {
    fn at(reason: &'static str) -> Self {
        Stop {
            reason,
            description: None,
            text: None,
            points: vec![],
            failure: None,
        }
    }
}

struct Session {
    code: Rc<Code>,
    asker: Asker,
    points: Points,
    heard: Arc<Heard>,
    wire: Wire,
    /// Which errors pause: those nothing catches, and all of them.
    uncaught: bool,
    thrown: bool,
    on_entry: bool,
    /// A person asked for a pause, this many instructions ago.
    pausing: Option<usize>,
    step_depth: Option<usize>,
    first_id: usize,
    /// The last exception that paused. One that a handler passes on is no news.
    seen: Option<Val>,
    /// The failure that follows was already told as an exception.
    told: bool,
    logged: usize,
}

/// The rights and the environment of the command line, all this session has.
pub(crate) struct Given<'a> {
    pub flags: &'a [String],
    pub environment: &'a str,
}

/// What a `launch` can say that is no right.
struct Launch {
    path: String,
    words: Vec<String>,
    on_entry: bool,
    locked: bool,
    env: BTreeMap<String, Option<String>>,
}

/// Every right by the name an editor could give it.
const RIGHTS: [&str; 19] = [
    "grants",
    "read",
    "write",
    "edit",
    "readEnv",
    "read-env",
    "connect",
    "exec",
    "service",
    "public",
    "listen",
    "listenPublic",
    "listen-public",
    "port",
    "serve",
    "workers",
    "memory",
    "app-data",
    "read-computer",
];

/// The command that gives a program the rights a launch asked for.
fn command(args: &Value, given: &Given<'_>) -> String {
    let mut words = vec![];
    for key in RIGHTS {
        match &args[key] {
            Value::Null => {}
            Value::Array(items) if key == "grants" => {
                words.extend(items.iter().filter_map(Value::as_str).map(str::to_owned));
            }
            value => {
                words.push(format!(
                    "--{}",
                    key.replace("Env", "-env").replace("Public", "-public")
                ));
                words.extend(value.as_str().map(str::to_owned));
            }
        }
    }
    let words = words.iter().map(|word| {
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_./:@".contains(c);
        match word.chars().all(plain) {
            true => word.clone(),
            false => format!("'{}'", word.replace('\'', r"'\''")),
        }
    });
    let words: Vec<_> = words.collect();
    let line = format!(
        "kscript debug --env {} {}",
        given.environment,
        words.join(" ")
    );
    clipped(&line, 1024)
}

impl Launch {
    fn read(args: &Value, given: &Given<'_>) -> Result<Self, Value> {
        let invalid = |message: &str| mistake("KS_USAGE", message);
        if RIGHTS.iter().any(|key| !args[*key].is_null()) {
            let line = command(args, given);
            return Err(mistake(
                "KS_GRANT",
                &format!("A launch cannot give rights. Start the debugger with them: {line}"),
            ));
        }
        let path = args["program"]
            .as_str()
            .filter(|s| s.len() <= 4096)
            .filter(|s| {
                let path = Path::new(s);
                path.is_absolute() && path.extension().is_some_and(|e| e == "kscript")
            })
            .ok_or_else(|| invalid("program must be the absolute path of a .kscript file"))?;
        let flag = |name: &str| match args.get(name) {
            None => Ok(false),
            Some(value) => value
                .as_bool()
                .ok_or_else(|| invalid(&format!("{name} must be true or false"))),
        };
        let words = match args.get("args") {
            None => vec![],
            Some(words) => serde_json::from_value(words.clone())
                .map_err(|_| invalid("args must be a list of text"))?,
        };
        if args
            .get("environment")
            .is_some_and(|e| *e != given.environment)
        {
            return Err(invalid(
                "environment is chosen with kscript debug --env dev or --env local",
            ));
        }
        let here = std::env::current_dir()
            .and_then(|dir| dir.canonicalize())
            .ok();
        let folder = args.get("cwd").filter(|cwd| !cwd.is_null());
        if folder.is_some_and(|cwd| {
            let cwd = cwd
                .as_str()
                .and_then(|cwd| Path::new(cwd).canonicalize().ok());
            cwd.is_none() || cwd != here
        }) {
            return Err(invalid(
                "cwd is the folder that the debugger was started in. Start kscript debug there",
            ));
        }
        Ok(Self {
            path: path.into(),
            words,
            on_entry: flag("stopOnEntry")?,
            locked: flag("locked")?,
            env: variables(args)?,
        })
    }
}

/// Values for the names that `--read-env` lets a script read. Null is a name
/// that is not set.
fn variables(args: &Value) -> Result<BTreeMap<String, Option<String>>, Value> {
    let invalid = || {
        mistake(
            "KS_USAGE",
            "env takes up to 64 names such as SHOP_KEY, none that starts with KSCRIPT_, with text of up to 4 KiB or null",
        )
    };
    let named = |name: &str| {
        let mut bytes = name.bytes();
        name.len() <= 64
            && !name.starts_with("KSCRIPT_")
            && bytes.next().is_some_and(|b| b.is_ascii_uppercase())
            && bytes.all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    };
    match args.get("env") {
        None | Some(Value::Null) => Ok(BTreeMap::new()),
        Some(Value::Object(names)) if names.len() <= 64 => names
            .iter()
            .map(|(name, value)| match value {
                _ if !named(name) => Err(invalid()),
                Value::Null => Ok((name.clone(), None)),
                Value::String(text) if text.len() <= 4096 => Ok((name.clone(), Some(text.clone()))),
                _ => Err(invalid()),
            })
            .collect(),
        Some(_) => Err(invalid()),
    }
}

/// Whether these flags ask for a service, which then runs as `kscript serve`.
#[cfg(feature = "host")]
fn listens(flags: &[String]) -> bool {
    flags
        .iter()
        .any(|flag| matches!(flag.as_str(), "--serve" | "--port" | "--listen"))
}

/// Refuses a right that no debugger gives, before an editor is heard.
pub(crate) fn rights(flags: &[String]) -> Result<(), String> {
    #[cfg(feature = "host")]
    return crate::system::configure_debug(flags, listens(flags), BTreeMap::new());
    #[cfg(not(feature = "host"))]
    match flags {
        [] => Ok(()),
        _ => Err("KS_GRANT".into()),
    }
}

/// The flag that allows a host operation, with a value to start from when it
/// takes one.
pub(crate) fn right(operation: &str) -> Option<&'static [&'static str]> {
    Some(match operation {
        "hostRead" | "hostReadBytes" | "hostReadLines" | "hostReadOrNull" | "hostStat"
        | "hostCreated" | "hostList" => &["--read", "data"],
        "hostWrite" | "hostCreateFolder" | "hostCopy" => &["--write", "data"],
        "hostReplace" | "hostAppend" | "hostMove" | "hostDelete" => &["--edit", "data"],
        "hostEnv" => &["--read-env", "NAME"],
        "hostExchange" | "hostRedisRead" => &["--connect", "127.0.0.1:5432"],
        "hostService" | "hostServiceRead" | "hostServiceBytes" | "hostServiceSave"
        | "hostServiceReplace" => &["--service", "/path/to/program"],
        "hostOwn" | "hostOwnWait" => &["--service", "desktop=/path/to/program"],
        "hostProcess" => &["--exec", "/path/to/program"],
        "hostReceive" | "hostReceiveBytes" | "hostSend" | "hostSocket" => {
            &["--listen", "127.0.0.1:8000"]
        }
        "hostFileInfo" | "hostSendFile" => &["--public", "public"],
        "hostApp" => &["--app-data"],
        "hostTemp" | "hostUser" | "hostMachine" => &["--read-computer"],
        _ => return None,
    })
}

fn load(
    launch: Launch,
    #[cfg_attr(not(feature = "host"), allow(unused_variables))] flags: &[String],
    wire: Wire,
    heard: Arc<Heard>,
) -> Result<(Session, Program, Env), Value> {
    let path = Path::new(&launch.path);
    let modules = modules::load(path, true)?;
    #[cfg(feature = "host")]
    {
        modules::environment::mode(modules::environment::Mode::Run);
        modules[0].start_environment()?;
    }
    modules::lock_auto(&modules, launch.locked)?;
    let mut debugging = Debugging::default();
    let compiled = compiler::compile_debug(&modules, &mut debugging)?;
    #[cfg(feature = "host")]
    if listens(flags) && !crate::receives(&compiled.program) {
        return Err(mistake(
            "KS_USAGE",
            "The program answers no web requests. Start the debugger without --listen, --port and --serve",
        ));
    }
    // They are the script's words, all of them: no option of KScript is read here.
    words::give(launch.words);
    words::check::<{ words::ANYTHING }>(&compiled.program.rules)
        .map_err(|problem| mistake("KS_USAGE", &problem.to_string()))?;
    let mut sources = Vec::new();
    for (index, module) in modules.iter().enumerate() {
        let file = if index == 0 { path } else { &module.path };
        let path = file.to_str().filter(|s| s.len() <= 4096).ok_or_else(|| {
            mistake(
                "KS_USAGE",
                "A path is not Unicode text of up to 4,096 bytes",
            )
        })?;
        sources.push(Source {
            path: path.into(),
            lines: lsp::starts(&module.source).collect(),
            text: module.source.to_string(),
            starts: BTreeMap::new(),
            places: HashMap::new(),
        });
    }
    let mut names = vec!["<main>".into()];
    let mut starts = vec![];
    for (id, body) in debugging.bodies.iter().enumerate() {
        if id > 0 {
            // Bodies after the named functions are deferred block methods.
            let name = compiled.symbols[id - 1]["name"].as_str();
            names.push(preview(name.unwrap_or(&body.name)));
        }
        let source = &mut sources[body.module];
        let mut at = vec![0; compiled.program.bodies[id].ops.len()];
        for (index, &(pc, byte)) in body.statements.iter().enumerate() {
            if let Some(at) = at.get_mut(pc) {
                *at = index as u32 + 1;
            }
            let line = source.line(byte);
            // The start of a line stops once, whatever else the line holds.
            source
                .starts
                .entry(line)
                .and_modify(|first| *first = byte.min(*first))
                .or_insert(byte);
            source.places.entry(byte).or_insert((id, pc));
        }
        starts.push(at);
    }
    let code = Code {
        bodies: debugging.bodies,
        names,
        sources,
        constants: debugging.constants,
        starts,
    };
    let session = Session {
        code: Rc::new(code),
        asker: Asker::new(modules),
        points: Points::default(),
        heard,
        wire,
        uncaught: false,
        thrown: false,
        on_entry: launch.on_entry,
        pausing: None,
        step_depth: None,
        first_id: 1,
        seen: None,
        told: false,
        logged: 0,
    };
    Ok((session, compiled.program, launch.env))
}

type Env = BTreeMap<String, Option<String>>;

impl Session {
    /// What an editor can ask in any state of the program.
    fn always(&mut self, req: &Request) -> bool {
        let args = &req.args;
        match req.command.as_str() {
            "threads" => self.wire.reply(req, Value::Null),
            "setBreakpoints" => {
                let set = self.points.set(&self.code, &mut self.asker, args);
                match set {
                    Some(points) => self.wire.reply(req, points),
                    None => return false,
                }
            }
            "setExceptionBreakpoints" => {
                let Some(filters) = args["filters"].as_array() else {
                    return false;
                };
                if !filters.iter().all(|f| f == "uncaught" || f == "thrown") {
                    return false;
                }
                self.uncaught = filters.iter().any(|f| f == "uncaught");
                self.thrown = filters.iter().any(|f| f == "thrown");
                self.wire.reply(req, Value::Null);
            }
            _ => return false,
        }
        true
    }

    /// Answers what came while the program runs. It goes on.
    fn hear(&mut self) {
        crate::memory::aside(|| {
            while let Some(req) = self.heard.take() {
                if req.command == "pause" {
                    self.pausing.get_or_insert(0);
                    self.wire.reply(&req, Value::Null);
                } else if !self.always(&req) {
                    self.wire.fail(&req, UNSUPPORTED, None);
                }
            }
        });
    }

    /// Until the program may start. False when the editor left instead.
    fn configure(&mut self) -> io::Result<bool> {
        while let Some(req) = self.heard.wait()? {
            match req.command.as_str() {
                "configurationDone" => {
                    self.wire.reply(&req, Value::Null);
                    return Ok(true);
                }
                "disconnect" | "terminate" => {
                    self.wire.reply(&req, Value::Null);
                    return Ok(false);
                }
                _ if self.always(&req) => {}
                _ => self.wire.fail(&req, UNSUPPORTED, None),
            }
        }
        Ok(false)
    }

    /// The program starts from its first line, for the next request too.
    fn begin(&mut self) {
        self.step_depth = None;
        self.seen = None;
        self.told = false;
    }

    /// Called before each instruction and at each failure. False ends the run.
    fn observe(&mut self, mut live: Live<'_>) -> bool {
        if self.heard.news() {
            self.hear();
        }
        if self.heard.ending() {
            return false;
        }
        let stop = match live.moment {
            Moment::Step(_) => {
                self.told = false;
                let start = self.code.start(live.frame.body, live.frame.pc);
                if let Some(waited) = &mut self.pausing {
                    *waited += 1;
                }
                let late = self.pausing.is_some_and(|waited| waited > PATIENCE);
                if start.is_none() && !late
                    || !self.code.begun(live.callers.first().unwrap_or(live.frame))
                {
                    return true;
                }
                self.arrived(&mut live, start)
            }
            Moment::Thrown(value, guards) => self.exception(&live, value, guards),
            Moment::Failed(code) => self.failure(&live, code),
        };
        match stop {
            Some(stop) => crate::memory::aside(|| self.pause(&mut live, stop)),
            None => true,
        }
    }

    /// Whether to stop at a statement, or anywhere for a late pause.
    fn arrived(&mut self, live: &mut Live<'_>, start: Option<usize>) -> Option<Stop> {
        let depth = live.callers.len() + 1;
        let mut stop = None;
        if let Some(byte) = start {
            let module = self.code.bodies[live.frame.body].module;
            if self.points.any(module, byte) {
                stop = crate::memory::aside(|| self.point(live, module, byte));
            }
        }
        if std::mem::take(&mut self.on_entry) {
            return Some(Stop::at("entry"));
        }
        stop.or_else(|| self.pausing.map(|_| Stop::at("pause")))
            .or_else(|| {
                self.step_depth
                    .filter(|&target| depth <= target)
                    .map(|_| Stop::at("step"))
            })
    }

    /// Asks each breakpoint of a statement whether it stops here.
    fn point(&mut self, live: &mut Live<'_>, module: usize, byte: usize) -> Option<Stop> {
        #[cfg(feature = "host")]
        let clocks = crate::system::hold_clocks();
        let code = Rc::clone(&self.code);
        let place = Place {
            body: live.frame.body,
            pc: live.frame.pc,
            values: live.locals.get(live.frame.base..).unwrap_or_default(),
        };
        let mut stop: Option<Stop> = None;
        for index in 0..self.points.at(module, byte).len() {
            let point = self.points.at(module, byte)[index].clone();
            if let Some(condition) = &point.condition {
                match self
                    .asker
                    .ask(&code, place, &[condition], Wants::Truth, false)
                {
                    Ok(Val::Bool(true)) => {}
                    Ok(_) => continue,
                    // Going on would hide that it was never asked.
                    Err(error) => {
                        let text = format!("{condition}: {}", said(&error));
                        self.wire
                            .output("console", &format!("{text}\n"), &Value::Null);
                        let stop = stop.get_or_insert_with(|| Stop::at("breakpoint"));
                        stop.description = Some("The condition of a breakpoint failed");
                        stop.text = Some(text);
                        stop.points.push(point.id);
                        continue;
                    }
                }
            }
            if !self.points.counted(&point) {
                continue;
            }
            if let Some(message) = &point.log {
                let _ = live.output.send();
                self.log(&code, place, message, module, byte);
                continue;
            }
            stop.get_or_insert_with(|| Stop::at("breakpoint"))
                .points
                .push(point.id);
        }
        #[cfg(feature = "host")]
        clocks.go_on();
        stop
    }

    fn log(&mut self, code: &Code, place: Place<'_>, message: &str, module: usize, byte: usize) {
        if self.logged > LOGGED {
            return;
        }
        let line = ask::message(message).and_then(|(around, asked)| {
            let values = match self.asker.ask(code, place, &asked, Wants::All, false)? {
                Val::List(values) => values,
                _ => return Err(ask::known("KS_TYPE")),
            };
            let mut line = around[0].to_owned();
            for (value, after) in values.iter().zip(&around[1..]) {
                line += &clipped(&text(value), LINE);
                line += after;
            }
            Ok(line)
        });
        let line = line.unwrap_or_else(|error| format!("{message}: {}", said(&error)));
        let line = clipped(&line, LINE) + "\n";
        self.logged += line.len();
        let source = &code.sources[module];
        let body = json!({"source":{"path":source.path},"line":source.line(byte)});
        if self.logged > LOGGED {
            let end = "Log points have written 1 MiB. No more is shown in this session.\n";
            return self.wire.output("console", end, &Value::Null);
        }
        self.wire.output("console", &line, &body);
    }

    fn exception(
        &mut self,
        live: &Live<'_>,
        value: &Val,
        guards: &[((usize, usize, usize), bool)],
    ) -> Option<Stop> {
        self.told = guards.is_empty();
        let field = |name: &str| match value {
            Val::Map(fields) => fields.get(name).map(Val::text),
            _ => None,
        };
        let kind = field("type").unwrap_or_default();
        let named = crate::faults::named_only(value);
        let caught = guards.iter().any(|&((depth, _, at), all)| {
            if named && !all {
                return false;
            }
            let frame = live.callers.get(depth).unwrap_or(live.frame);
            let handlers = &self.code.bodies[frame.body].handlers;
            // The compiler's own take everything.
            let handler = handlers.iter().find(|handler| handler.at == at);
            handler.is_none_or(|handler| handler.takes(&kind))
        });
        let wanted = self.thrown || self.uncaught && !caught;
        if !wanted || self.seen.as_ref().is_some_and(|v| v.same_object(value)) {
            return None;
        }
        self.seen = Some(value.clone());
        let text = format!("{kind}: {}", field("message").unwrap_or_default());
        let code = field("code").unwrap_or_else(|| "KS_THROW".into());
        Some(failed(code, text, caught))
    }

    /// A failure that no handler can take, such as an overflow.
    fn failure(&mut self, live: &Live<'_>, code: &str) -> Option<Stop> {
        if std::mem::take(&mut self.told) || !(self.uncaught || self.thrown) {
            return None;
        }
        let mut text = codes::lookup(code).map_or_else(String::new, |entry| entry.title.into());
        if let Some(right) = self.points.right(live).filter(|_| code == "KS_GRANT") {
            text += &format!(
                ". To allow it, add \"grants\": [\"{}\"] to the launch configuration, or start kscript debug with {}",
                right.join("\", \""),
                right.join(" ")
            );
        }
        Some(failed(code.into(), text, false))
    }

    fn pause(&mut self, live: &mut Live<'_>, stop: Stop) -> bool {
        #[cfg(feature = "host")]
        let clocks = crate::system::hold_clocks();
        let _ = live.output.send();
        self.pausing = None;
        let code = Rc::clone(&self.code);
        let back = usize::from(!matches!(live.moment, Moment::Step(_)));
        let mut body = json!({});
        if let Some(description) = stop.description {
            body["description"] = json!(description);
        }
        if let Some(text) = &stop.text {
            body["text"] = json!(preview(text));
        }
        if !stop.points.is_empty() {
            body["hitBreakpointIds"] = json!(stop.points);
        }
        let mut pause = Pause::new(live, back, self.first_id);
        pause.failure = stop.failure;
        self.heard.running(false);
        self.wire.event("stopped", json!(stop.reason), body);
        let on = self.commands(&code, &mut pause);
        self.first_id = pause.after();
        self.heard.running(true);
        #[cfg(feature = "host")]
        clocks.go_on();
        on
    }

    /// Answers an editor until the program may go on, or false to end it.
    fn commands<'a>(&mut self, code: &'a Code, pause: &mut Pause<'a>) -> bool {
        // What broke the input is told once the program has ended.
        while let Ok(Some(req)) = self.heard.wait() {
            let args = &req.args;
            let thread = args["threadId"] == 1;
            match req.command.as_str() {
                "disconnect" | "terminate" => {
                    self.heard.back(req);
                    return false;
                }
                "next" | "stepIn" | "stepOut" | "continue" if thread => {
                    let depth = pause.frames.len();
                    self.step_depth = match req.command.as_str() {
                        "next" => Some(depth),
                        "stepIn" => Some(usize::MAX),
                        "stepOut" => Some(depth - 1),
                        _ => None,
                    };
                    self.wire.reply(&req, Value::Null);
                    return true;
                }
                // It is paused already.
                "pause" if thread => self.wire.reply(&req, Value::Null),
                "evaluate" => self.evaluate(code, pause, &req),
                "scopes" => match pause.scopes(code, args) {
                    Some(body) => self.wire.answer(&req, json!(0), body),
                    None => self.wire.fail(&req, UNSUPPORTED, None),
                },
                "exceptionInfo" if thread && pause.failure.is_some() => {
                    let info = pause.failure.as_ref().map(information);
                    self.wire
                        .answer(&req, Value::Null, info.unwrap_or_default());
                }
                command => {
                    let data = match command {
                        "stackTrace" if thread => pause.stack(code, args),
                        "variables" => pause.variables(code, args),
                        _ if self.always(&req) => continue,
                        _ => None,
                    };
                    match data {
                        Some(data) => self.wire.reply(&req, data),
                        None => self.wire.fail(&req, UNSUPPORTED, None),
                    }
                }
            }
        }
        false
    }

    fn evaluate<'a>(&mut self, code: &'a Code, pause: &mut Pause<'a>, req: &Request) {
        let args = &req.args;
        let frame = match args.get("frameId") {
            None | Some(Value::Null) => Some(0),
            Some(_) => pause.frame(args),
        };
        let (Some(frame), Some(text)) = (frame, args["expression"].as_str()) else {
            return self.wire.fail(req, UNSUPPORTED, None);
        };
        if args["context"] == "hover" && !ask::names(text) {
            return self.wire.fail(req, UNSUPPORTED, None);
        }
        // Only what a person types calls a function value.
        let typed = args["context"] == "repl";
        let mut ask = |frame: usize| {
            let (at, pc) = pause.frames[frame];
            let place = Place {
                body: at.body,
                pc,
                values: pause.values(frame),
            };
            self.asker.ask(code, place, &[text], Wants::Value, typed)
        };
        let mut answer = ask(frame);
        // A function sees no variable of its script. Whoever asks does: they
        // are among the names that a pause shows. A name that both have is the
        // one of the function, so a question with one is not asked again.
        let locals = pause.named(code, frame, false);
        let mut words = text.split(|c: char| !c.is_alphanumeric() && c != '_');
        let own = words.any(|word| locals.iter().any(|(name, _)| *name == word));
        let script = pause.frames.len() - 1;
        let of = |frame: usize| code.bodies[pause.frames[frame].0.body].module;
        if frame != script
            && !own
            && of(frame) == of(script)
            && answer.as_ref().is_err_and(|e| e["code"] == "KS_NAME")
        {
            answer = match ask(script) {
                Err(error) if error["code"] == "KS_NAME" => answer,
                other => other,
            };
        }
        match answer {
            Ok(value) => {
                let mut shown = pause.variable("", &value);
                if let Some(fields) = shown.as_object_mut() {
                    fields.remove("name");
                    let text = fields.remove("value").unwrap_or_default();
                    fields.insert("result".into(), text);
                }
                self.wire.answer(req, Value::Null, shown);
            }
            Err(error) => {
                let code = error["code"].as_str().unwrap_or("KS_SYNTAX");
                self.wire.fail(req, code, Some(&said(&error)));
            }
        }
    }

    /// The line that ends a program which failed.
    fn ended(&self, fault: Fault) {
        let body = &self.code.bodies[fault.body];
        let source = &self.code.sources[body.module];
        let line = source.line(self.code.statement(fault.body, fault.pc));
        let path = crate::terminal::clean(&source.path);
        let mut text = format!("{path}:{line}: {}", fault.code);
        if let Some(message) = fault.message {
            text += &format!(" {message}");
        }
        for problem in crate::problems::lines(&fault.problems) {
            text += &format!("\n  = {problem}");
        }
        self.wire.output("stderr", &(text + "\n"), &Value::Null);
    }
}

fn failed(code: String, text: String, caught: bool) -> Stop {
    Stop {
        description: Some(if caught {
            "Paused on a thrown error"
        } else {
            "Paused on an uncaught error"
        }),
        text: Some(format!("{code}  {text}")),
        failure: Some(Failure { code, text, caught }),
        ..Stop::at("exception")
    }
}

/// The code, what happened and what `kscript explain` says to do.
fn information(failure: &Failure) -> Value {
    let help = codes::lookup(&failure.code).map_or("", |entry| entry.help);
    json!({
        "exceptionId":failure.code,
        "description":format!("{}\n{help}", preview(&failure.text)).trim_end(),
        "breakMode":if failure.caught { "always" } else { "unhandled" },
        "details":{"message":preview(&failure.text),"typeName":failure.code}
    })
}

/// Runs the program to its end, and stays until the editor leaves.
fn run(session: Session, program: Program, flags: &[String], env: Env) -> io::Result<()> {
    let mut session = session;
    if !session.configure()? {
        return Ok(());
    }
    let (heard, wire) = (Arc::clone(&session.heard), session.wire.clone());
    session.points.rights(&program, right);
    let session = Rc::new(RefCell::new(session));
    let execute = || {
        session.borrow_mut().begin();
        let mut output = Output::live();
        let result = program.run_to(
            &mut output,
            Some(&mut |live| session.borrow_mut().observe(live)),
        );
        let _ = output.send();
        result
    };
    heard.running(true);
    #[cfg(feature = "host")]
    let result = {
        // Its clock starts here, not when the editor was still at work.
        let serve = listens(flags) && crate::receives(&program);
        crate::system::configure_debug(flags, serve, env).map_err(io::Error::other)?;
        let waiting = Rc::clone(&session);
        crate::system::waiting(Box::new(move || {
            let mut session = waiting.borrow_mut();
            if session.heard.news() {
                session.hear();
            }
        }));
        crate::system::debugged(execute, |fault| &fault.code)
    };
    #[cfg(not(feature = "host"))]
    let result = {
        let _ = (flags, env);
        execute()
    };
    let mut over = !heard.ending();
    if over {
        let code = match result {
            Ok(()) => runtime::exit_code(),
            Err(fault) => {
                session.borrow().ended(fault);
                3
            }
        };
        wire.event("exited", json!(code), Value::Null);
        wire.event("terminated", Value::Null, Value::Null);
    }
    heard.running(false);
    while let Some(req) = heard.wait()? {
        match req.command.as_str() {
            "disconnect" => {
                wire.reply(&req, Value::Null);
                break;
            }
            "terminate" => {
                wire.reply(&req, Value::Null);
                if !std::mem::replace(&mut over, true) {
                    wire.event("terminated", Value::Null, Value::Null);
                }
            }
            _ => wire.fail(&req, "Program exited", None),
        }
    }
    Ok(())
}

/// What an editor may show in its menus, beside what the library says.
fn abilities() -> Value {
    json!({
        "supportsEvaluateForHovers":true,
        "supportsConditionalBreakpoints":true,
        "supportsHitConditionalBreakpoints":true,
        "supportsLogPoints":true,
        "supportsExceptionInfoRequest":true,
        "supportsTerminateRequest":true,
        "exceptionBreakpointFilters":[
            {"filter":"uncaught","label":"Uncaught errors","default":true},
            {"filter":"thrown","label":"Every thrown error","default":false}
        ]
    })
}

pub(crate) fn serve(
    given: Given<'_>,
    input: impl BufRead + Send + 'static,
    output: impl Write + Send + 'static,
) -> io::Result<()> {
    let wire = Wire::open(output)?;
    let told = wire.clone();
    runtime::listen(Box::new(move |kind, text| {
        told.output(kind, text, &Value::Null);
    }));
    let heard = wire::listen(input, wire.clone())?;
    let result = converse(&given, &wire, &heard);
    wire.flush();
    result
}

fn converse(given: &Given<'_>, wire: &Wire, heard: &Arc<Heard>) -> io::Result<()> {
    let mut initialized = false;
    while let Some(req) = heard.wait()? {
        let args = &req.args;
        match req.command.as_str() {
            "initialize" if !initialized => {
                if args["linesStartAt1"] == false
                    || args["columnsStartAt1"] == false
                    || !(args["pathFormat"].is_null() || args["pathFormat"] == "path")
                {
                    let reason = "Expected file paths and one-based lines and columns";
                    wire.fail(&req, reason, None);
                    continue;
                }
                initialized = true;
                wire.answer(&req, Value::Null, abilities());
            }
            "launch" if initialized => {
                let launched = Launch::read(args, given)
                    .and_then(|launch| load(launch, given.flags, wire.clone(), Arc::clone(heard)));
                match launched {
                    Err(error) => {
                        let mut error = error;
                        codes::enrich(&mut error);
                        let code = error["code"].as_str().unwrap_or("KS_USAGE");
                        wire.fail(&req, code, Some(&explained(&error)));
                    }
                    Ok((session, program, env)) => {
                        wire.reply(&req, Value::Null);
                        wire.event("initialized", Value::Null, Value::Null);
                        return run(session, program, given.flags, env);
                    }
                }
            }
            "disconnect" => {
                wire.reply(&req, Value::Null);
                return Ok(());
            }
            _ => wire.fail(&req, "Expected initialize followed by launch", None),
        }
    }
    Ok(())
}

/// Why a program did not start, where, and what to do.
fn explained(error: &Value) -> String {
    let mut text = said(error);
    if let (Some(file), Some(line)) = (error["file"].as_str(), error["span"]["line"].as_u64()) {
        text = format!("{file}:{line}: {text}");
    }
    if let Some(help) = error["help"]
        .as_str()
        .filter(|_| error["code"] != "KS_GRANT")
    {
        text += &format!("\n{help}");
    }
    text
}

#[cfg(all(test, feature = "host"))]
mod tests {
    /// Each host operation of a file, a folder or a program names its flag.
    #[test]
    fn a_right_without_a_value_has_a_flag_too() {
        assert_eq!(super::right("hostApp"), Some(&["--app-data"][..]));
        assert_eq!(super::right("hostRead").map(<[_]>::len), Some(2));
    }
}
