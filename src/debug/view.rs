//! What a paused program shows: its calls, their names and what they hold.
use super::{Code, HOLDS_MOST};
use crate::json::json;
use crate::{
    compiler::Local,
    values::Val,
    vm::{Frame, Live},
};
use serde_json::Value;

pub(super) struct Pause<'a> {
    // Suspended callers point at the instruction after Call.
    pub frames: Vec<(&'a Frame, usize)>,
    pub locals: &'a [Val],
    /// The IDs of frames, scopes and values are of one pause only.
    pub first: usize,
    // Handles of what was shown, until the program goes on.
    children: Vec<Val>,
    /// What an exception says, with its code.
    pub failure: Option<Failure>,
}

pub(super) struct Failure {
    pub code: String,
    pub text: String,
    pub caught: bool,
}

/// The text of a value in a log line. Bytes have none of their own, and a
/// value that holds some still says what else it has.
pub(super) fn text(value: &Val) -> String {
    fn plain(value: &Val) -> Val {
        match value {
            Val::Bytes(bytes) => Val::Str(format!("bytes ({})", bytes.len()).as_str().into()),
            Val::List(items) => {
                Val::List(crate::gc::Shared::new(items.iter().map(plain).collect()))
            }
            Val::Map(items) => {
                let items = items.iter().map(|(key, v)| (key.clone(), plain(v)));
                Val::Map(crate::gc::Shared::new(items.collect()))
            }
            _ => value.clone(),
        }
    }
    let own = value.masked_text();
    own.unwrap_or_else(|_| plain(value).text())
}

pub(super) fn preview(text: &str) -> String {
    clipped(text, 512)
}

pub(super) fn clipped(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.into();
    }
    let end = text.floor_char_boundary(most - '…'.len_utf8());
    format!("{}…", &text[..end])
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

impl<'a> Pause<'a> {
    /// `back` is one after a failure, where the instruction has already begun.
    pub fn new(live: &Live<'a>, back: usize, first: usize) -> Self {
        Self {
            frames: std::iter::once((live.frame, live.frame.pc.saturating_sub(back)))
                .chain(
                    live.callers
                        .iter()
                        .rev()
                        .map(|f| (f, f.pc.saturating_sub(1))),
                )
                .collect(),
            locals: live.locals,
            first,
            children: vec![],
            failure: None,
        }
    }

    /// The first ID of the next pause.
    pub fn after(&self) -> usize {
        self.first + 3 * self.frames.len() + self.children.len()
    }

    pub fn frame(&self, args: &Value) -> Option<usize> {
        let id = usize::try_from(args["frameId"].as_u64()?).ok()?;
        id.checked_sub(self.first)
            .filter(|index| *index < self.frames.len())
    }

    pub fn values(&self, index: usize) -> &'a [Val] {
        self.locals
            .get(self.frames[index].0.base..)
            .unwrap_or_default()
    }

    /// A value under a name, with a reference to what it holds.
    pub fn variable(&mut self, name: &str, value: &Val) -> Value {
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
            let known = self.children.iter().position(|v| v.same_object(value));
            let idx = known.unwrap_or(self.children.len());
            if idx < HOLDS_MOST {
                if known.is_none() {
                    self.children.push(value.clone());
                }
                data["variablesReference"] = json!(self.first + 3 * self.frames.len() + idx);
            }
        }
        data
    }

    pub fn stack(&self, code: &Code, args: &Value) -> Option<Value> {
        let (start, count) = page(args, "startFrame", "levels", 32)?;
        let mut frames = Vec::new();
        for (i, &(frame, pc)) in self.frames.iter().enumerate().skip(start).take(count) {
            let source = &code.sources[code.bodies[frame.body].module];
            let byte = code.statement(frame.body, pc);
            let (line, column) = source.position(byte)?;
            frames.push(
                json!({"id":self.first+i, "name":code.names[frame.body], "line":line,
                "column":column, "source":{"path":source.path}}),
            );
        }
        Some(json!({"frames":frames, "total":self.frames.len()}))
    }

    /// The names that a frame sees, by whether they are the file's own.
    pub fn named(&self, code: &'a Code, index: usize, globals: bool) -> Vec<(&'a str, &'a Val)> {
        let (frame, pc) = self.frames[index];
        let body = &code.bodies[frame.body];
        let mut found: Vec<(&str, &Val)> = vec![];
        let mut visible = |index: usize, pc: usize, wanted: &dyn Fn(&Local) -> bool| {
            let values = self.values(index);
            for local in &code.bodies[self.frames[index].0.body].locals {
                // Inner scopes come first and shadow outer names.
                if local.shown()
                    && local.range.contains(&pc)
                    && !found.iter().any(|(name, _)| *name == local.name)
                    && let Some(value) = values.get(local.slot)
                    && wanted(local)
                {
                    found.push((&local.name, value));
                }
            }
        };
        if !globals {
            visible(index, pc, &|local| frame.body > 0 || !local.outer);
        } else {
            // The first call of all is the script itself.
            let last = self.frames.len() - 1;
            if code.bodies[self.frames[last].0.body].module == body.module {
                visible(last, self.frames[last].1, &|local| local.outer);
            }
            for (name, value) in &code.constants[body.module] {
                if !found.iter().any(|(known, _)| known == name) {
                    found.push((name, value));
                }
            }
        }
        found.sort_by(|a, b| a.0.cmp(b.0));
        found
    }

    pub fn scopes(&self, code: &'a Code, args: &Value) -> Option<Value> {
        let index = self.frame(args)?;
        let reference = self.first + self.frames.len() + 2 * index;
        let script = self.frames[index].0.body == 0;
        let mut scopes = vec![];
        let (locals, globals) = (
            self.named(code, index, false).len(),
            self.named(code, index, true).len(),
        );
        if !script || locals > 0 {
            scopes.push(
                json!({"name":"Locals","presentationHint":"locals","variablesReference":reference,
                "namedVariables":locals,"expensive":false}),
            );
        }
        if script || globals > 0 {
            scopes.push(json!({"name":"Globals","presentationHint":"globals",
                "variablesReference":reference + 1,"namedVariables":globals,"expensive":false}));
        }
        Some(json!({"scopes":scopes}))
    }

    pub fn variables(&mut self, code: &'a Code, args: &Value) -> Option<Value> {
        let id = usize::try_from(args["variablesReference"].as_u64()?).ok()?;
        let index = id.checked_sub(self.first + self.frames.len())?;
        let (start, count) = page(args, "start", "count", 128)?;
        let filter = match args.get("filter") {
            None => None,
            Some(v) => Some(v.as_str().filter(|f| matches!(*f, "named" | "indexed"))?),
        };
        let mut variables = Vec::new();
        if let Some(child) = index.checked_sub(2 * self.frames.len()) {
            match self.children.get(child)?.clone() {
                Val::List(values) if filter != Some("named") => {
                    for (i, v) in values.iter().enumerate().skip(start).take(count) {
                        variables.push(self.variable(&format!("[{i}]"), v));
                    }
                }
                Val::Map(values) if filter != Some("indexed") => {
                    for (key, v) in values.iter().skip(start).take(count) {
                        variables.push(self.variable(key, v));
                    }
                }
                _ => {}
            }
        } else if filter != Some("indexed") {
            let named = self.named(code, index / 2, index % 2 == 1);
            for (name, value) in named.into_iter().skip(start).take(count) {
                variables.push(self.variable(name, value));
            }
        }
        Some(Value::Array(variables))
    }
}
