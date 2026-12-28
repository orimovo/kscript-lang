//! `kscript run FILE --timings`: where a run spent its time, a line for each
//! function. It watches the VM as the debugger does, so it is in developer
//! builds only and a timed run is slower than a plain one.
use crate::runtime::Output;
use crate::vm::{Fault, Live, Moment, Program};
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The most lines of the report.
const SHOWN: usize = 20;

#[derive(Default)]
struct Spent {
    calls: u64,
    own: Duration,
    total: Duration,
}

struct Watch {
    /// The bodies that are running, the script first.
    stack: Vec<usize>,
    since: Instant,
    spent: HashMap<usize, Spent>,
}

impl Watch {
    /// Gives the time since the last change to what was running.
    fn settle(&mut self) {
        let now = Instant::now();
        let time = now - std::mem::replace(&mut self.since, now);
        if let Some(&top) = self.stack.last() {
            self.spent.entry(top).or_default().own += time;
        }
        for (at, body) in self.stack.iter().enumerate() {
            // A function that calls itself is running once.
            if !self.stack[..at].contains(body) {
                self.spent.entry(*body).or_default().total += time;
            }
        }
    }

    fn observe(&mut self, live: &Live<'_>) {
        if !matches!(live.moment, Moment::Step(_)) {
            return;
        }
        let depth = live.callers.len() + 1;
        if depth == self.stack.len() && self.stack.last() == Some(&live.frame.body) {
            return;
        }
        self.settle();
        if depth > self.stack.len() {
            self.spent.entry(live.frame.body).or_default().calls += 1;
        }
        self.stack.truncate(depth - 1);
        let have = self.stack.len();
        let below = live.callers.get(have..).unwrap_or_default();
        self.stack.extend(below.iter().map(|frame| frame.body));
        self.stack.push(live.frame.body);
    }
}

/// Runs `program` and writes the report to standard error, also when it fails.
pub fn run(program: &Program, symbols: &Value) -> Result<(String, usize), Fault> {
    let mut watch = Watch {
        stack: Vec::new(),
        since: Instant::now(),
        spent: HashMap::new(),
    };
    let mut output = Output::new();
    let mut observer = |live: Live<'_>| {
        watch.observe(&live);
        true
    };
    let mut result = program.run_to(&mut output, Some(&mut observer));
    if let Err(code) = output.send()
        && result.is_ok()
    {
        result = Err(Fault {
            code,
            body: 0,
            pc: 0,
            callers: Vec::new(),
            message: None,
            problems: Default::default(),
        });
    }
    watch.settle();
    crate::runtime::report(format_args!("{}", report(watch.spent, symbols)));
    result.map(|()| output.end())
}

fn report(spent: HashMap<usize, Spent>, symbols: &Value) -> String {
    let mut lines: Vec<(usize, Spent)> = spent.into_iter().collect();
    lines.sort_by(|a, b| b.1.own.cmp(&a.1.own).then(a.0.cmp(&b.0)));
    let ms = |time: Duration| format!("{:.1}", time.as_secs_f64() * 1000.0);
    let mut out = format!(
        "{:>10}  {:>10}  {:>8}  function",
        "own ms", "total ms", "calls"
    );
    for (body, spent) in lines.iter().take(SHOWN) {
        let name = match body.checked_sub(1) {
            None => "(script)",
            Some(at) => symbols[at]["name"].as_str().unwrap_or("(unnamed)"),
        };
        out += &format!(
            "\n{:>10}  {:>10}  {:>8}  {}",
            ms(spent.own),
            ms(spent.total),
            spent.calls,
            crate::terminal::clean(name)
        );
    }
    out
}
