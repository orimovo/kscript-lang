//! `kscript run --jobs now`: the application calls the handler of a job in
//! the line that dispatches it. The library still checks the data first, and
//! the handler has the rights of the application, as with `Resize->handle(..)`.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use syntax::{Arg, E, Expr};

static NOW: AtomicBool = AtomicBool::new(false);
/// Before the name of the function that runs one job. No source can write it.
const RUNS: &str = "#now:";
/// What the queue library asks before it stores a job.
const ASKED: &str = "atOnce";

pub(crate) fn at_once() -> bool {
    NOW.load(Ordering::Relaxed)
}

/// Takes `--jobs now` out of the words of a command.
pub(crate) fn take_at_once(args: &mut Vec<String>) {
    let end = args
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(args.len());
    let at = args[..end].windows(2).position(|w| w == ["--jobs", "now"]);
    if let Some(at) = at {
        args.drain(at..at + 2);
        NOW.store(true, Ordering::Relaxed);
    }
}

/// The jobs one file can name, each with the function that runs it.
pub(super) type Jobs = BTreeMap<String, E>;

fn name(text: &str, at: (usize, usize)) -> Expr {
    expr(E::Name(text.into()), at)
}

fn expr(kind: E, at: (usize, usize)) -> Expr {
    Expr {
        kind,
        start: at.0,
        end: at.1,
    }
}

fn args(values: impl IntoIterator<Item = Expr>) -> Vec<Arg> {
    let arg = |value: Expr| Arg {
        label: None,
        start: value.start,
        end: value.end,
        value,
    };
    values.into_iter().map(arg).collect()
}

fn member(alias: &str, text: &str, at: (usize, usize)) -> Expr {
    let alias = Box::new(name(alias, at));
    expr(E::Property(alias, text.into(), false, at.0), at)
}

/// Replaces `Resize->dispatch(..)` by a call of the function made for `Resize`,
/// with what `Resize->prepare(..)` checked.
pub(super) fn call(e: &mut Expr, jobs: &Jobs) {
    let at = (e.start, e.end);
    let E::Method(receiver, method, _, place) = &mut e.kind else {
        return;
    };
    if method != "dispatch" {
        return;
    }
    let runs = match &receiver.kind {
        E::Name(job) => jobs.get(job),
        E::Property(alias, job, false, _) => match &alias.kind {
            E::Name(alias) => jobs.get(&format!("{alias}.{job}")),
            _ => None,
        },
        _ => None,
    };
    let Some(runs) = runs else { return };
    let place = *place;
    *method = "prepare".into();
    let ready = std::mem::replace(e, name("", at));
    let payload = expr(
        E::Property(Box::new(ready), "payload".into(), false, place),
        at,
    );
    e.kind = E::Call(Box::new(expr(runs.clone(), at)), args([payload]));
}

/// `fn #now:Resize(payload: string): int => job.ran(Resize->handle(job.fieldsOf(Resize, payload)))`
fn runs(alias: &str, job: &str, at: (usize, usize)) -> Stmt {
    let call = |to: Expr, with: Vec<Expr>| expr(E::Call(Box::new(to), args(with)), at);
    let fields = call(
        member(alias, "fieldsOf", at),
        vec![name(job, at), name("payload", at)],
    );
    let handled = E::Method(
        Box::new(name(job, at)),
        "handle".into(),
        args([fields]),
        at.0,
    );
    let ran = call(member(alias, "ran", at), vec![expr(handled, at)]);
    Stmt {
        start: at.0,
        end: at.1,
        kind: S::Fn(syntax::Function {
            builder: None,
            generic: None,
            name: format!("{RUNS}{job}"),
            export: true,
            params: vec![syntax::Param {
                name: "payload".into(),
                ty: "string".into(),
                optional: false,
                default: None,
                group: None,
                written: false,
                start: at.0,
                end: at.1,
            }],
            result: Some("int".into()),
            body: vec![Stmt {
                start: at.0,
                end: at.1,
                kind: S::Return(Some(ran)),
            }],
        }),
    }
}

/// Runs after the blocks and the listed names of the program are linked.
pub(super) fn link(graph: &mut [Module]) {
    if !at_once() {
        return;
    }
    let named = |graph: &[Module], what: &str| {
        let is = |m: &Module| m.package && m.package() == Some(what);
        graph.iter().position(is)
    };
    if let Some(queue) = named(graph, "kscript/queue") {
        for stmt in &mut graph[queue].stmts {
            if let S::Fn(f) = &mut stmt.kind
                && f.name == ASKED
                && let [body] = f.body.as_mut_slice()
            {
                body.kind = S::Return(Some(expr(E::Bool(true), (body.start, body.end))));
            }
        }
    }
    let Some(owner) = named(graph, "kscript/job") else {
        return;
    };
    let mut found: Vec<Vec<String>> = vec![vec![]; graph.len()];
    for (id, module) in graph.iter_mut().enumerate() {
        if module.package || !module.local {
            continue;
        }
        let mut made = vec![];
        for stmt in &module.stmts {
            let Some((library, job)) = jobs::block(&module.imports, stmt) else {
                continue;
            };
            if library == owner
                && let Some((_, _, value)) = named_block(stmt)
                && let E::Scope(target, ..) = &value.kind
                && let E::Name(alias) = &target.kind
            {
                made.push(runs(alias, job, (value.start, value.end)));
                found[id].push(job.clone());
            }
        }
        let end = module
            .part_starts
            .first()
            .map_or(module.stmts.len(), |p| p.0);
        for (first, _) in &mut module.part_starts {
            *first += made.len();
        }
        module.stmts.splice(end..end, made);
    }
    for (id, module) in graph.iter_mut().enumerate() {
        if module.package || !module.local {
            continue;
        }
        let own = found[id].iter().map(|job| {
            let runs = E::Name(format!("{RUNS}{job}"));
            (job.clone(), runs)
        });
        let others = module.imports.iter().flat_map(|(alias, &id)| {
            found[id].iter().map(move |job| {
                let runs = member(alias, &format!("{RUNS}{job}"), (0, 0)).kind;
                (format!("{alias}.{job}"), runs)
            })
        });
        let jobs: Jobs = own.chain(others).collect();
        let none = BTreeMap::new();
        let mut walk = named::Walk {
            named: &none,
            members: None,
            clash: None,
            views: None,
            jobs: Some(&jobs),
            mask: None,
        };
        for stmt in &mut module.stmts {
            walk.stmt(stmt);
        }
    }
}
