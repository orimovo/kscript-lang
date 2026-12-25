//! Breakpoints: where they stop, when, and what they write instead.
use super::{Code, ask, ask::Asker, ask::said};
use crate::json::json;
use crate::{
    compiler::inspect::Wants,
    vm::{Live, Op, Program},
};
use serde_json::Value;
use std::{collections::HashMap, path::Path};

/// Breakpoints of one file.
const MOST: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Hit {
    From(usize),
    Only(usize),
    After(usize),
    Every(usize),
}

impl Hit {
    fn read(text: &str) -> Option<Self> {
        let text = text.trim();
        let digits = text.trim_start_matches(['>', '=', '%']);
        let count: usize = digits.trim().parse().ok().filter(|n| *n > 0)?;
        Some(match text[..text.len() - digits.len()].trim() {
            "" | ">=" => Hit::From(count),
            "==" => Hit::Only(count),
            ">" => Hit::After(count),
            "%" => Hit::Every(count),
            _ => return None,
        })
    }

    fn fits(self, count: usize) -> bool {
        match self {
            Hit::From(n) => count >= n,
            Hit::Only(n) => count == n,
            Hit::After(n) => count > n,
            Hit::Every(n) => count.is_multiple_of(n),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Rule {
    module: usize,
    byte: usize,
    condition: Option<String>,
    hits: Option<Hit>,
    log: Option<String>,
}

#[derive(Clone)]
pub(super) struct Point {
    pub id: usize,
    pub condition: Option<String>,
    pub log: Option<String>,
    rule: Rule,
}

#[derive(Default)]
pub(super) struct Points {
    /// By file and the byte of a statement.
    set: HashMap<(usize, usize), Vec<Point>>,
    // An editor sends all of a file again for each change of one, so what
    // was counted and named belongs to what the breakpoint says.
    counts: HashMap<Rule, usize>,
    ids: HashMap<Rule, usize>,
    /// The flag that allows each host operation of the program.
    rights: HashMap<(usize, usize), &'static [&'static str]>,
}

impl Points {
    pub fn any(&self, module: usize, byte: usize) -> bool {
        !self.set.is_empty() && self.set.contains_key(&(module, byte))
    }

    pub fn at(&self, module: usize, byte: usize) -> &[Point] {
        self.set
            .get(&(module, byte))
            .map_or(&[], |points| points.as_slice())
    }

    /// Counts this time, and says whether it is one that was meant.
    pub fn counted(&mut self, point: &Point) -> bool {
        let Some(hits) = point.rule.hits else {
            return true;
        };
        let count = self.counts.entry(point.rule.clone()).or_default();
        *count += 1;
        hits.fits(*count)
    }

    // Match only already loaded source files. A breakpoint request cannot
    // open another path. Replace the old set atomically after validation.
    pub fn set(&mut self, code: &Code, asker: &mut Asker, args: &Value) -> Option<Value> {
        let path = args["source"]["path"].as_str()?;
        let points = match args.get("breakpoints") {
            None | Some(Value::Null) => &vec![],
            Some(points) => points.as_array().filter(|v| v.len() <= MOST)?,
        };
        let module = code
            .sources
            .iter()
            .position(|s| Path::new(&s.path) == Path::new(path));
        let mut asked = vec![];
        for point in points {
            let line = usize::try_from(point["line"].as_u64()?).ok()?;
            let text = |key: &str| match &point[key] {
                Value::Null => Some(None),
                Value::String(text) if text.trim().is_empty() => Some(None),
                Value::String(text) => Some(Some(text.clone())),
                _ => None,
            };
            asked.push((
                line,
                text("condition")?,
                text("hitCondition")?,
                text("logMessage")?,
            ));
        }
        let mut fresh: Vec<Point> = vec![];
        let mut result = vec![];
        for (line, condition, hits, log) in asked {
            let rule = module
                .ok_or_else(|| "The program does not load this file".to_owned())
                .and_then(|module| rule(code, asker, module, line, condition, hits, log));
            result.push(match rule {
                Err(reason) => json!({"line":line,"verified":false,"message":reason}),
                Ok(rule) => {
                    let next = self.ids.len() + 1;
                    let id = *self.ids.entry(rule.clone()).or_insert(next);
                    let line = code.sources[rule.module].line(rule.byte);
                    if !fresh.iter().any(|point| point.id == id) {
                        fresh.push(Point {
                            id,
                            condition: rule.condition.clone(),
                            log: rule.log.clone(),
                            rule,
                        });
                    }
                    json!({"id":id,"line":line,"verified":true})
                }
            });
        }
        if let Some(module) = module {
            self.set.retain(|(owner, _), _| *owner != module);
            for point in fresh {
                let at = (module, point.rule.byte);
                self.set.entry(at).or_default().push(point);
            }
        }
        Some(Value::Array(result))
    }

    pub fn rights(
        &mut self,
        program: &Program,
        right: fn(&str) -> Option<&'static [&'static str]>,
    ) {
        #[cfg(feature = "host")]
        for (id, body) in program.bodies.iter().enumerate() {
            for (pc, op) in body.ops.iter().enumerate() {
                if let Op::Host(name) = op
                    && let Some(right) = right(&program.strings[*name])
                {
                    self.rights.insert((id, pc), right);
                }
            }
        }
        #[cfg(not(feature = "host"))]
        let _ = (program, right, Op::Halt);
    }

    /// The right that the operation which just failed needs.
    pub fn right(&self, live: &Live<'_>) -> Option<&'static [&'static str]> {
        let at = (live.frame.body, live.frame.pc.checked_sub(1)?);
        self.rights.get(&at).copied()
    }
}

/// What a breakpoint means, or why it stays grey.
fn rule(
    code: &Code,
    asker: &mut Asker,
    module: usize,
    line: usize,
    condition: Option<String>,
    hits: Option<String>,
    log: Option<String>,
) -> Result<Rule, String> {
    let source = &code.sources[module];
    // An empty line, a comment or an import stops at what comes next.
    let (_, &byte) = source
        .starts
        .range(line..)
        .next()
        .ok_or("No statement on this line or after it")?;
    let place = source.places[&byte];
    let hits = match hits {
        None => None,
        Some(text) => Some(Hit::read(&text).ok_or(
            "A hit count is 5 or >= 5 (from the fifth time), == 5 (only then), > 5 (after it) or % 5 (every fifth)",
        )?),
    };
    if let Some(text) = &condition {
        asker
            .check(code, place, &[text], Wants::Truth)
            .map_err(|error| said(&error))?;
    }
    if let Some(text) = &log {
        ask::message(text)
            .and_then(|(_, asked)| asker.check(code, place, &asked, Wants::All))
            .map_err(|error| said(&error))?;
    }
    Ok(Rule {
        module,
        byte,
        condition,
        hits,
        log,
    })
}
