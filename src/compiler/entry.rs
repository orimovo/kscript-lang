//! What a script's `main` takes from the command line, checked while
//! compiling, and the places a built program names when it stops.
use super::*;
use crate::words;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// A rule that only carries data, so images and native builds need no other
/// form for it.
fn note(base: &'static str, name: String) -> Rule {
    Rule {
        shape: 0,
        base,
        min: None,
        max: None,
        one_of: false,
        fold: 0,
        pattern: None,
        numbers: vec![],
        text: vec![],
        variants: vec![],
        checks: vec![],
        hooks: vec![],
        fields: BTreeMap::new(),
        optional: Default::default(),
        name,
        hidden: false,
    }
}

fn refused(p: &crate::syntax::Param, message: &str, help: &str) -> Value {
    let mut error = err("KS_SIGNATURE", (p.start, p.end), message);
    error["help"] = json!(help);
    error
}

impl Compiler<'_, '_> {
    /// Reserves a local for each parameter and writes down what it takes.
    /// The words are checked against that before the program runs.
    pub(super) fn arguments(&mut self, f: &Function) -> Result<()> {
        let mut rule = note(words::MAIN, String::new());
        // The list among those that must be given, and among the optional ones.
        let mut lists = [None; 2];
        for p in &f.params {
            self.slot()?;
            let ty = self.cx.resolve(self.module, &p.ty);
            let ty = self.cx.inline_rule(self.module, "main", &p.name, ty);
            let open = ty.strip_prefix("hidden ").unwrap_or(&ty);
            let open = open.trim_end_matches('?');
            // A set is given as a list is, and made one before `main` runs.
            let set = rule_id(open).and_then(|id| self.cx.set_item(id).map(str::to_owned));
            let listed = set.is_some() || open.ends_with("[]");
            let item = set.as_deref().unwrap_or(open);
            let item = item.strip_suffix("[]").unwrap_or(item);
            let id = rule_id(item).filter(|_| item.starts_with('#') && !item.ends_with('?'));
            let kind = id.map_or(item, |id| self.cx.program.rules[id].base);
            if !(matches!(kind, "int" | "float" | "bool" | "string") || text_native(kind))
                || id.is_some_and(|id| self.cx.sealed(id))
            {
                return Err(refused(
                    p,
                    text!("The command line cannot give a value of this type"),
                    text!(
                        "Take text, a number, a bool, an enum, a type made from one of these, or a list of them."
                    ),
                ));
            }
            if words::reserved(&p.name) {
                return Err(refused(
                    p,
                    text!("KScript has an option of this name"),
                    text!("Choose another name. 'kscript help run' lists the options."),
                ));
            }
            let ordered = p.default.is_none() && p.group.is_none();
            let list = &mut lists[usize::from(p.optional || ty.ends_with('?'))];
            if let Some(first) = list.filter(|_| ordered) {
                return Err(refused(
                    first,
                    text!("A list takes all the words that are left"),
                    text!("Put the list after the other parameters, or give those a default."),
                ));
            }
            if listed && ordered {
                *list = Some(p);
            }
            let mut flags = p.group.map_or(0, |g| (g as i64 + 1) * words::GROUP);
            if let Some(default) = &p.default {
                flags |= words::DEFAULT;
                if empties::empty(default).is_none()
                    && !is_hidden(&ty)
                    && id.is_none_or(|id| !self.cx.program.rules[id].hidden)
                    && let Ok(value) = self.cx.default_value(self.module, default, open)?
                {
                    rule.fields.insert(p.name.clone(), value.text());
                }
            } else if p.optional || p.group.is_none() && ty.ends_with('?') {
                flags |= words::OPTIONAL;
            }
            rule.text.push(p.name.clone());
            let given = match &set {
                Some(item) if is_hidden(&ty) => format!("hidden {item}[]"),
                Some(item) => format!("{item}[]"),
                None => ty.trim_end_matches('?').to_owned(),
            };
            rule.variants.push(given);
            rule.numbers.push(flags);
        }
        if !rule.text.is_empty() {
            self.cx.program.rules.push(rule);
        }
        Ok(())
    }

    /// Calls `main` with the words, or a default where none were given.
    pub(super) fn call_main(&mut self, id: usize) -> Result<()> {
        let f = self.cx.functions[id - 1].1;
        let read = self.read_by_defaults(self.module, f);
        let mut kept = HashMap::new();
        for (slot, p) in f.params.iter().enumerate() {
            self.emit(Op::Load(slot));
            if let Some(default) = &p.default {
                let given = self.emit(Op::KeepValue(0));
                self.load_kept(self.module, default, &kept);
                self.default_argument(self.module, &p.ty, default)?;
                self.patch(given);
            }
            let ty = self.cx.resolve(self.module, &p.ty);
            let open = ty.strip_prefix("hidden ").unwrap_or(&ty);
            let set =
                rule_id(open.trim_end_matches('?')).filter(|&id| self.cx.set_item(id).is_some());
            if set.is_some() {
                // As for any value of the type, so that a cover stays on.
                let empty = p.optional && !ty.ends_with('?');
                let mark = if empty { "?" } else { "" };
                self.cast("any", &format!("{ty}{mark}"), None)?;
            }
            if read.contains(&p.name) {
                self.keep(&p.name, &mut kept)?;
            }
        }
        let layout = self.layout((0..f.params.len()).collect());
        self.emit(Op::Call(id as u32, layout as u32));
        // An `int` stays, as the exit code.
        let result = f.result.as_ref().map(|t| self.cx.resolve(self.module, t));
        let result = result.map(|t| self.cx.underlying(&t).into_owned());
        if !matches!(result.as_deref(), Some("int" | "int?")) {
            self.emit(Op::Pop);
        }
        Ok(())
    }
}

/// One problem of the failure that ended a program. Only the texts that it has.
fn told(problem: &crate::problems::Problem) -> Value {
    let mut entry = json!({"path": problem.path, "code": problem.code});
    for (name, text) in [
        ("expected", &problem.expected),
        ("message", &problem.message),
    ] {
        if !text.is_empty() {
            entry[name] = json!(text);
        }
    }
    if !problem.fields.is_empty() {
        entry["fields"] = json!(problem.fields);
    }
    entry
}

impl Compiled {
    /// The name a person knows a function by, or nothing for the script
    /// itself and for functions without one.
    fn called(&self, body: usize) -> &str {
        let name = body
            .checked_sub(1)
            .and_then(|id| self.symbols[id]["name"].as_str());
        let name = name.unwrap_or_default().trim_start_matches('#');
        if name.contains('#') { "" } else { name }
    }

    /// Whether KScript itself made this call, of `main`.
    fn implicit(&self, (body, pc): (usize, usize)) -> bool {
        let call = |op: &Op| matches!(op, Op::Call(id, _) if Some(*id as usize) == self.entry);
        body == 0 && self.program.bodies[0].ops.iter().rposition(call) == Some(pc)
    }

    /// The diagnostic for whoever ran the program, which also has what an
    /// uncaught exception says and what called the function that failed.
    pub fn report(&self, mut fault: Fault) -> Value {
        let message = fault.message.take();
        let message = message.or_else(|| crate::memory::said(&fault.code));
        let (found, all) = std::mem::take(&mut fault.problems);
        let calls = fault.callers.iter().rev().copied();
        let calls: Vec<_> = calls.filter(|&at| !self.implicit(at)).collect();
        let mut error = self.diagnostic(fault);
        if message.is_some() || !calls.is_empty() {
            // A function that calls itself again and again is one entry.
            let same = calls.chunk_by(|a, b| a == b);
            let calls = same.map(|run| {
                let (body, pc) = run[0];
                let (file, spans) = &self.sources[body];
                let mut call = json!({"function":self.called(body),"file":file,"start":spans[pc].0,"end":spans[pc].1});
                if run.len() > 1 {
                    call["times"] = json!(run.len());
                }
                call
            });
            error["calls"] = calls.collect();
        }
        if let Some(message) = message {
            error["message"] = json!(message);
        }
        if all > 0 {
            error["problems"] = found.iter().map(told).collect();
            if all > found.len() {
                error["problemsLeftOut"] = json!(all - found.len());
            }
        }
        error
    }

    /// Gives a program the lines and columns to name when it stops, unless
    /// `hide_places` was called. Without a
    /// function that `prune` drops the rest have other numbers.
    pub fn trace(&mut self, root: &std::path::Path, pruned: bool) {
        if HIDDEN.load(Relaxed) {
            return;
        }
        let kept = self.program.reachable();
        let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
        let root = root.parent().unwrap_or(&root);
        let mut files: Vec<(&str, String, Vec<usize>, String)> = vec![];
        let mut table = String::new();
        let all = self.program.bodies.iter().enumerate();
        for (new, (id, body)) in all.filter(|(id, _)| kept[*id]).enumerate() {
            let (path, spans) = &self.sources[id];
            let file = files.iter().position(|(p, ..)| p == path);
            let file = file.unwrap_or_else(|| {
                let full = std::path::Path::new(path);
                let short = full.canonicalize().ok();
                let short = short.as_deref().and_then(|p| p.strip_prefix(root).ok());
                // Never a path of the machine that builds.
                let short = short.map(|p| p.to_string_lossy().into_owned());
                let short = short.or_else(|| Some(full.file_name()?.to_str()?.to_owned()));
                let text = crate::codes::read(path).unwrap_or_default();
                let starts = text.bytes().enumerate().filter(|(_, b)| *b == b'\n');
                let starts = std::iter::once(0).chain(starts.map(|(at, _)| at + 1));
                files.push((
                    path,
                    crate::runtime::shown(&short.unwrap_or_default(), 200),
                    starts.collect(),
                    text,
                ));
                files.len() - 1
            });
            let (_, _, starts, text) = &files[file];
            let mut places = String::new();
            let mut last = String::new();
            for (pc, (op, &(start, _))) in body.ops.iter().zip(spans).enumerate() {
                let at = if self.implicit((id, pc)) {
                    "-".to_owned()
                } else if fails(op) {
                    let line = starts.partition_point(|&at| at <= start);
                    let before = text.get(starts[line - 1]..start).unwrap_or_default();
                    format!("{line}:{}", before.chars().count() + 1)
                } else {
                    continue;
                };
                if at != last {
                    let space = if places.is_empty() { "" } else { " " };
                    places += &format!("{space}{pc} {at}");
                    last = at;
                }
            }
            if !places.is_empty() {
                let name = self.called(id);
                let id = if pruned { new } else { id };
                table += &format!("\n{id}\t{file}\t{name}\t{places}");
            }
        }
        let names: Vec<_> = files.into_iter().map(|(_, name, ..)| name).collect();
        self.program.places = match table.is_empty() {
            true => Default::default(),
            false => (names.join("\t") + &table).into(),
        };
    }

    /// A handler can ask where a failure came from, also without a build.
    pub(super) fn traced(mut self, entry: &crate::modules::Module) -> Self {
        let mut ops = self.program.bodies.iter().flat_map(|body| &body.ops);
        if ops.any(|op| matches!(op, Op::Where)) {
            self.trace(&entry.path, false);
        }
        if entry.path.ends_with("schedule.kscript") {
            let mark = note(words::ROUNDS, String::new());
            self.program.rules.push(mark);
        }
        #[cfg(feature = "host")]
        if let Some(listed) = entry.plain_http() {
            let mark = note(words::PLAIN_HTTP, listed);
            self.program.rules.push(mark);
        }
        #[cfg(feature = "host")]
        if entry.logs_requests() && crate::receives(&self.program) {
            let mark = note(words::LOGGED, String::new());
            self.program.rules.push(mark);
        }
        self
    }
}

static HIDDEN: AtomicBool = AtomicBool::new(false);

/// `kscript build --no-places`: the program names no file, line or function.
pub fn hide_places() {
    HIDDEN.store(true, Relaxed);
}

/// Whether an instruction can stop a program at its own place. The others end
/// one only when a limit is reached.
fn fails(op: &Op) -> bool {
    !matches!(
        op,
        Op::Int(_)
            | Op::Float(_)
            | Op::Bool(_)
            | Op::Null
            | Op::String(_)
            | Op::Handle(_)
            | Op::Load(_)
            | Op::Store(_)
            | Op::Clear(..)
            | Op::Pop
            | Op::Jump(_)
            | Op::Guard(..)
            | Op::Unguard
            | Op::Return
            | Op::Halt
    )
}
