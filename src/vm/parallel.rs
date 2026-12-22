//! The bounded join for `parallel { .. }`, built only with `parallel-exec`.
//! Entries are pure, so running them on other threads is speculation: any
//! failure, limit or value that cannot be copied discards the attempt and the
//! interpreter runs the entries one after another. Failures, their positions
//! and the step budget are therefore those of the sequential order. An entry
//! that can read through the host is never joined: a discarded attempt would
//! read twice, and a child thread holds no grant.
use super::{Body, Frame, Join, Op, Program};
use crate::gc::Shared;
use crate::values::Val;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// Threads in one join, the caller included.
const WORKERS: usize = 4;
/// Every entry costs its own copy of the frame it reads and of its body, none
/// of it charged as steps.
const MAX_ENTRIES: usize = 64;
/// A block whose entries together take fewer steps is not worth a thread.
const MIN_STEPS: usize = 20_000;
/// Bounds on what one side of a join copies.
const MAX_NODES: usize = 100_000;
const MAX_COPIED: usize = 4 << 20;
const MAX_DEPTH: usize = 32;

/// Helper threads alive in the whole process, across requests and nesting.
static HELPERS: AtomicUsize = AtomicUsize::new(0);

#[cfg(test)]
thread_local! {
    static JOINED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What every thread of one execution shares: once an attempt is discarded,
/// none is made again, and sites not worth a thread stay known.
#[derive(Default)]
struct Tree {
    off: AtomicBool,
    small: Mutex<Vec<(usize, usize)>>,
    /// Attempts thrown away, for the tests.
    discarded: AtomicUsize,
}

/// A join's stop signal. A nested join's also stops when its parent's does.
struct Cancel {
    flag: AtomicBool,
    parent: Option<Arc<Cancel>>,
}

impl Cancel {
    fn set(&self) -> bool {
        self.flag.load(Relaxed) || self.parent.as_ref().is_some_and(|parent| parent.set())
    }
}

/// What one execution knows about joining.
#[derive(Default)]
pub(crate) struct State {
    tree: Arc<Tree>,
    /// A child's step budget and the steps left at its end.
    pub budget: Option<usize>,
    pub left: usize,
    cancel: Option<Arc<Cancel>>,
    /// Captured values already live when a child starts.
    pub live: usize,
    /// A child runs in a temporary body that copies this one: its id and the
    /// real body's.
    temp: Option<(usize, usize)>,
}

impl State {
    /// Sites are named by the real body, never by a child's temporary copy.
    fn site(&self, body: usize, index: usize) -> (usize, usize) {
        let home = self.temp.filter(|&(temp, _)| temp == body);
        (home.map_or(body, |(_, home)| home), index)
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(|cancel| cancel.set())
    }
}

impl Program {
    /// Mark each recorded block: the instruction that pushes its first key
    /// becomes `Fork`. No instruction moves, and a `Fork` that does not join
    /// does exactly what it replaced.
    pub(crate) fn arm(&mut self) {
        // What an index assignment costs depends on which values share
        // storage, and a copy between threads does not keep that.
        let writes = |body: &Body| body.ops.iter().any(|op| matches!(op, Op::SetPath(..)));
        if self.bodies.iter().any(writes) {
            return;
        }
        #[cfg(feature = "host")]
        let hosts = self.hosts();
        for body in &mut self.bodies {
            for (index, join) in body.joins.iter().enumerate() {
                #[cfg(feature = "host")]
                if join
                    .entries
                    .iter()
                    .any(|&(start, end)| uses_host(&body.ops[start..end], &hosts))
                {
                    continue;
                }
                let Some(&(first, _)) = join.entries.first() else {
                    continue;
                };
                if first > 0
                    && join.entries.len() <= MAX_ENTRIES
                    && matches!(body.ops.get(first - 1), Some(&Op::String(k)) if k == join.key)
                    && matches!(body.ops.get(join.end), Some(&Op::Map(n)) if n == join.entries.len())
                    // Threads cost more than entries without calls or loops.
                    && join.entries.iter().filter(|&&(start, end)| {
                        body.ops[start..end].iter().any(|op| {
                            matches!(op, Op::Call(..) | Op::Jump(_) | Op::Method(..))
                        })
                    }).count() > 1
                {
                    body.ops[first - 1] = Op::Fork(index);
                }
            }
        }
    }
}

#[cfg(feature = "host")]
fn uses_host(ops: &[Op], hosts: &[bool]) -> bool {
    ops.iter().any(|op| match *op {
        // The compiler refuses a target it cannot follow, so none is here.
        Op::Host(_) | Op::Apply(_) | Op::Invoke(..) => true,
        Op::Call(next, _) | Op::Closure(next, _, _) | Op::Attach(_, next, _) => {
            hosts.get(next).copied().unwrap_or(true)
        }
        _ => false,
    })
}

#[cfg(feature = "host")]
impl Program {
    // The bodies that hold a host operation or can reach one.
    fn hosts(&self) -> Vec<bool> {
        let mut hosts = vec![false; self.bodies.len()];
        loop {
            let next: Vec<bool> = self
                .bodies
                .iter()
                .map(|body| uses_host(&body.ops, &hosts))
                .collect();
            if next == hosts {
                return hosts;
            }
            hosts = next;
        }
    }
}

// A value on its way between two threads' heaps.
enum Packed {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Duration(i64),
    Str(String),
    Handle(String),
    Email(String),
    Uuid(String),
    Path(String),
    Money(String, i64),
    Bytes(Vec<u8>),
    List(Vec<Packed>),
    Map(Vec<(String, Packed)>, u32, Option<String>),
    Hidden(Box<Packed>),
}

struct Room {
    nodes: usize,
    bytes: usize,
}

impl Room {
    fn new(share: usize) -> Self {
        Room {
            nodes: MAX_NODES / share,
            bytes: MAX_COPIED / share,
        }
    }

    fn text(&mut self, text: &str) -> Option<String> {
        self.bytes = self.bytes.checked_sub(text.len())?;
        Some(text.to_owned())
    }

    // Functions, attached methods and domain values stay on their thread.
    fn pack(&mut self, value: &Val, depth: usize) -> Option<Packed> {
        self.nodes = self.nodes.checked_sub(1)?;
        if depth > MAX_DEPTH {
            return None;
        }
        Some(match value {
            Val::Null => Packed::Null,
            Val::Bool(v) => Packed::Bool(*v),
            Val::Int(v) => Packed::Int(*v),
            Val::Float(v) => Packed::Float(*v),
            Val::Duration(v) => Packed::Duration(*v),
            Val::Str(v) => Packed::Str(self.text(v)?),
            Val::Handle(v) => Packed::Handle(self.text(v)?),
            Val::Email(v) => Packed::Email(self.text(v)?),
            Val::Uuid(v) => Packed::Uuid(self.text(v)?),
            Val::Path(v) => Packed::Path(self.text(v)?),
            Val::Money(code, units) => Packed::Money(self.text(code)?, *units),
            Val::Bytes(v) => {
                self.bytes = self.bytes.checked_sub(v.len())?;
                Packed::Bytes(v.to_vec())
            }
            Val::List(items) => Packed::List(
                items
                    .iter()
                    .map(|item| self.pack(item, depth + 1))
                    .collect::<Option<_>>()?,
            ),
            Val::Map(items) if items.metadata.is_empty() => Packed::Map(
                items
                    .iter()
                    .map(|(key, item)| Some((self.text(key)?, self.pack(item, depth + 1)?)))
                    .collect::<Option<_>>()?,
                items.mark(),
                match items.written() {
                    Some(written) => Some(self.text(written)?),
                    None => None,
                },
            ),
            Val::Hidden(inner) => Packed::Hidden(Box::new(self.pack(inner, depth + 1)?)),
            Val::Map(_) | Val::Native(_) | Val::Function(_) => return None,
        })
    }
}

fn unpack(value: &Packed) -> Val {
    let text = |v: &String| v.as_str().into();
    match value {
        Packed::Null => Val::Null,
        Packed::Bool(v) => Val::Bool(*v),
        Packed::Int(v) => Val::Int(*v),
        Packed::Float(v) => Val::Float(*v),
        Packed::Duration(v) => Val::Duration(*v),
        Packed::Str(v) => Val::Str(text(v)),
        Packed::Handle(v) => Val::Handle(text(v)),
        Packed::Email(v) => Val::Email(text(v)),
        Packed::Uuid(v) => Val::Uuid(text(v)),
        Packed::Path(v) => Val::Path(text(v)),
        Packed::Money(code, units) => Val::Money(text(code), *units),
        Packed::Bytes(v) => Val::Bytes(v.as_slice().into()),
        Packed::List(items) => Val::List(Shared::new(items.iter().map(unpack).collect())),
        Packed::Map(items, mark, written) => {
            let map: std::collections::BTreeMap<_, _> =
                items.iter().map(|(k, v)| (k.clone(), unpack(v))).collect();
            let written = written.as_deref().map(Into::into);
            Val::Map(Shared::new(map).with_mark(*mark).with_written(written))
        }
        Packed::Hidden(inner) => Val::Hidden(Rc::new(unpack(inner))),
    }
}

// The slots of the enclosing frame that the entries read.
fn inputs(program: &Program, body: &Body, join: &Join) -> Vec<usize> {
    let mut slots = std::collections::BTreeSet::new();
    for &(start, end) in &join.entries {
        for &op in &body.ops[start..end] {
            match op {
                Op::Load(slot) | Op::LocalField(slot, _, _) => {
                    slots.insert(slot);
                }
                Op::RangeEnd(a, b, _) | Op::Advance(a, b, _) => slots.extend([a, b]),
                Op::Group(layout, _) => slots.extend(&program.slots[layout]),
                Op::Attach(_, _, layout) | Op::Closure(_, layout, _) => {
                    slots.extend(program.slots[layout].iter().step_by(2));
                }
                _ => {}
            }
        }
    }
    slots.into_iter().collect()
}

impl Program {
    // One entry, with its caller's depth, locals and stack height, so the
    // same limits apply as in order.
    fn entry(
        &self,
        mut frame: Frame,
        entry: usize,
        at: &At,
        snapshot: &[(usize, Packed)],
        state: &mut State,
    ) -> Option<Val> {
        let mut locals = vec![Val::Null; at.base + self.bodies[frame.body].slots];
        for (slot, value) in snapshot {
            *locals.get_mut(at.base + slot)? = unpack(value);
        }
        // Earlier keys and values, then this entry's key.
        let stack = vec![Val::Null; at.height + 2 * entry + 1];
        let mut frames = Vec::new();
        frames.resize_with(at.depth, Frame::default);
        let mut output = String::new();
        self.execute_with(
            &mut frame,
            locals,
            &mut output,
            &mut frames,
            stack,
            state,
            #[cfg(feature = "debug")]
            None,
        )
        .ok()?
    }
}

struct Permits(usize);

impl Permits {
    fn take(want: usize) -> Self {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let limit = cores.clamp(2, WORKERS) - 1;
        let mut got = 0;
        let _ = HELPERS.fetch_update(Relaxed, Relaxed, |used| {
            got = want.min(limit.saturating_sub(used));
            Some(used + got)
        });
        Permits(got)
    }
}

impl Drop for Permits {
    fn drop(&mut self) {
        HELPERS.fetch_sub(self.0, Relaxed);
    }
}

/// Where the block is being entered.
#[derive(Clone, Copy)]
pub(crate) struct At {
    pub body: usize,
    pub base: usize,
    pub depth: usize,
    /// The caller's value stack height before the first key.
    pub height: usize,
    pub live: usize,
    pub remaining: usize,
}

/// The entries' values and the steps they and the later keys cost, or `None`
/// to run them in order. Every thread has ended when this returns.
pub(crate) fn join(
    program: &Program,
    index: usize,
    at: At,
    locals: &[Val],
    state: &mut State,
) -> Option<(Vec<Val>, usize)> {
    let site = state.site(at.body, index);
    let tree = state.tree.clone();
    let small = |site| tree.small.lock().is_ok_and(|small| small.contains(&site));
    if tree.off.load(Relaxed) || small(site) || crate::gc::measuring() || state.cancelled() {
        return None;
    }
    let body = &program.bodies[at.body];
    let join = body.joins.get(index)?;
    let count = join.entries.len();
    let permits = Permits::take(count - 1);
    if permits.0 == 0 {
        return None;
    }
    let mut room = Room::new(1);
    let mut snapshot = Vec::new();
    for slot in inputs(program, body, join) {
        let Some(value) = room.pack(locals.get(at.base + slot)?, 0) else {
            tree.small.lock().ok()?.push(site);
            return None;
        };
        snapshot.push((slot, value));
    }
    let strings: Vec<&str> = program.strings.iter().map(|s| &**s).collect();
    let (bodies, slots, rules) = (&program.bodies, &program.slots, &program.rules);
    #[cfg(feature = "host")]
    let deadline = crate::system::deadline();
    let next = AtomicUsize::new(0);
    let spent = AtomicUsize::new(0);
    let cancel = Arc::new(Cancel {
        flag: AtomicBool::new(false),
        parent: state.cancel.clone(),
    });
    let results: Vec<Mutex<Option<(Packed, usize)>>> =
        (0..count).map(|_| Mutex::new(None)).collect();
    let work = || {
        let mut local = Program {
            bodies: bodies.clone(),
            slots: slots.clone(),
            rules: rules.clone(),
            strings: strings.iter().map(|s| (*s).into()).collect(),
        };
        while !cancel.set() {
            let entry = next.fetch_add(1, Relaxed);
            // Once the entries done so far have used the budget, the rest
            // cannot succeed. This bounds the work thrown away.
            if entry >= count {
                break;
            }
            let value = (spent.load(Relaxed) <= at.remaining)
                .then(|| {
                    // The entry's body ends where the block would go on.
                    // Instructions keep their positions, so jumps still hold.
                    let body = &bodies[at.body];
                    let mut ops = body.ops[..join.entries[entry].1].to_vec();
                    ops.push(Op::Halt);
                    local.bodies.truncate(bodies.len());
                    local.bodies.push(Body {
                        slots: body.slots,
                        ops,
                        joins: body.joins.clone(),
                    });
                    let mut child = State {
                        live: at.live,
                        temp: Some((bodies.len(), site.0)),
                        budget: Some(at.remaining),
                        cancel: Some(cancel.clone()),
                        tree: tree.clone(),
                        ..State::default()
                    };
                    let value = local.entry(
                        Frame {
                            body: bodies.len(),
                            pc: join.entries[entry].0,
                            base: at.base,
                        },
                        entry,
                        &at,
                        &snapshot,
                        &mut child,
                    )?;
                    let used = at.remaining - child.left;
                    spent.fetch_add(used, Relaxed);
                    Some((Room::new(count).pack(&value, 0)?, used))
                })
                .flatten();
            let Some(value) = value else {
                cancel.flag.store(true, Relaxed);
                break;
            };
            *results[entry].lock().ok()? = Some(value);
        }
        Some(())
    };
    let joined = std::thread::scope(|scope| {
        let helpers: Vec<_> = (0..permits.0)
            .filter_map(|_| {
                std::thread::Builder::new()
                    .spawn_scoped(scope, || {
                        #[cfg(feature = "host")]
                        crate::system::inherit(deadline);
                        work()
                    })
                    .ok()
            })
            .collect();
        let own = work();
        // Join them all, whatever the first one says.
        let ends: Vec<bool> = helpers
            .into_iter()
            .map(|helper| helper.join().is_ok_and(|end| end.is_some()))
            .collect();
        own.is_some() && ends.into_iter().all(|ended| ended)
    });
    drop(permits);
    let mut total = count - 1;
    let mut values = Vec::with_capacity(count);
    for result in results {
        let Some((value, used)) = result.into_inner().ok().flatten() else {
            break;
        };
        total = total.saturating_add(used);
        values.push(unpack(&value));
    }
    if !joined || values.len() != count || total > at.remaining {
        tree.off.store(true, Relaxed);
        tree.discarded.fetch_add(1, Relaxed);
        return None;
    }
    if total < MIN_STEPS
        && let Ok(mut small) = tree.small.lock()
    {
        small.push(site);
    }
    #[cfg(test)]
    JOINED.set(JOINED.get() + 1);
    Some((values, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(source: &str) -> Program {
        let dir = std::env::temp_dir().join(format!(
            "ks-fork-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("main.kscript");
        std::fs::write(&path, source).unwrap();
        let modules = crate::modules::load(&path, false).unwrap();
        let compiled = crate::compiler::compile(&modules).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        compiled.program
    }

    type End = Result<String, (String, usize, usize)>;

    // The same outcome armed and not, and how many blocks joined.
    fn both(source: &str) -> (End, usize) {
        let end = |p: &Program| p.run().map_err(|f| (f.code, f.body, f.pc));
        let mut program = program(source);
        let sequential = end(&program);
        program.arm();
        let armed = program
            .bodies
            .iter()
            .flat_map(|b| &b.ops)
            .any(|op| matches!(op, Op::Fork(_)));
        assert!(armed, "{source}");
        let before = JOINED.get();
        assert_eq!(end(&program), sequential, "{source}");
        (sequential, JOINED.get() - before)
    }

    const WORK: &str = "fn work(n: int): int {\n var total = 0\n for i in 0..n { if i > total { total += 1 } }\n return total\n}\n\
        fn outside(n: int): int => [work(n)][n]\n\
        fn down(n: int): int => n == 0 ? 0 : down(n - 1)\n";

    #[test]
    fn a_value_keeps_its_json_shape_across_threads() {
        for written in [Some("a"), Some(""), None] {
            let items = std::collections::BTreeMap::from([("a".to_owned(), Val::Int(1))]);
            let value = Val::Map(Shared::new(items).with_written(written.map(Into::into)));
            let back = unpack(&Room::new(1).pack(&value, 0).unwrap());
            assert_eq!(back.json_view(), value.json_view(), "{written:?}");
        }
    }

    #[test]
    fn joins_agree_with_the_sequential_order() {
        let ok = |block: &str, joins: usize| {
            let (end, joined) = both(&format!("{WORK}{block}"));
            assert!(end.is_ok(), "{block}: {end:?}");
            assert!(joined >= joins, "{block}: {joined}");
        };
        ok(
            "let text = \"café and a string too long to be held inline\"\n\
             let price: money = \"GBP3.50\"\nlet all = [{ a: 1.5, b: null }]\n\
             let r = parallel { a: work(20000), b: \"{text} {work(20000)}\", c: [price, all, work(2)] }\n\
             echo r->toJson()",
            1,
        );
        // A local function is followed into the entry, not copied as a value.
        ok(
            "let f = fn(v: int) => v + 1\nlet r = parallel { a: f(work(20000)), b: work(20000) }\necho r.a",
            1,
        );
        // Function values cannot cross, so the block runs in order.
        let (end, joined) = both(&format!(
            "{WORK}let all = [fn(v: int) => v]\n\
             let r = parallel {{ a: work(20000) + all->count(fn(x) => true), b: work(20000) }}\necho r.a"
        ));
        assert!(end.is_ok() && joined == 0, "{end:?} {joined}");
    }

    #[test]
    fn a_failure_is_the_one_the_sequential_order_reports() {
        for (block, code) in [
            // The later entry fails first in time.
            (
                "let r = parallel { a: outside(200000), b: down(300) }",
                "KS_INDEX",
            ),
            (
                "let r = parallel { a: down(300), b: outside(200000) }",
                "KS_RESOURCE_LIMIT",
            ),
            (
                "let r = parallel { a: work(20000), b: down(300), c: work(20000) }",
                "KS_RESOURCE_LIMIT",
            ),
            // Each entry fits the step budget alone.
            (
                "let r = parallel { a: work(2500000), b: work(2500000) }",
                "KS_STEP_LIMIT",
            ),
        ] {
            let (end, joined) = both(&format!("{WORK}{block}\necho r.a"));
            assert_eq!(end.unwrap_err().0, code, "{block}");
            assert_eq!(joined, 0, "{block}");
        }
    }

    // Runs an armed program and returns what its joins discarded.
    fn discards(source: &str) -> usize {
        let mut program = program(source);
        program.arm();
        let mut state = State::default();
        let mut frame = Frame::default();
        let locals = vec![Val::Null; program.bodies[0].slots];
        let mut output = String::new();
        let end = program.execute_with(
            &mut frame,
            locals,
            &mut output,
            &mut Vec::new(),
            Vec::new(),
            &mut state,
            #[cfg(feature = "debug")]
            None,
        );
        assert!(end.is_ok(), "{end:?}");
        state.tree.discarded.load(Relaxed)
    }

    // An inner block whose values cannot cross discards its attempt once for
    // the whole execution, not once in every entry of every outer join.
    #[test]
    fn a_discarded_attempt_stops_every_thread_of_the_execution() {
        let source = format!(
            "{WORK}fn mk(n: int): ip {{ work(n)\n return \"10.0.0.1\" }}\n\
             fn inner(n: int): int {{ let r = parallel {{ a: mk(n), b: work(n) }}\n return r.b }}\n\
             var total = 0\nfor i in 0..8 {{\n let o = parallel {{ a: inner(30000), b: inner(30000) }}\n total += o.a + o.b\n}}\n"
        );
        let discarded = discards(&source);
        // Zero when no helper thread was free, as on a two-core machine.
        assert!(discarded <= 3, "{discarded}");
    }

    #[test]
    fn a_child_names_its_sites_by_the_real_body() {
        let child = State {
            temp: Some((9, 2)),
            ..State::default()
        };
        assert_eq!(child.site(9, 1), (2, 1));
        assert_eq!(child.site(3, 1), (3, 1));
        assert_eq!(State::default().site(9, 1), (9, 1));
    }

    #[test]
    fn a_nested_join_stops_with_its_parent() {
        let parent = Arc::new(Cancel {
            flag: AtomicBool::new(false),
            parent: None,
        });
        let child = State {
            cancel: Some(Arc::new(Cancel {
                flag: AtomicBool::new(false),
                parent: Some(parent.clone()),
            })),
            ..State::default()
        };
        assert!(!child.cancelled());
        parent.flag.store(true, Relaxed);
        assert!(child.cancelled());
    }

    #[test]
    fn live_captures_count_against_one_limit() {
        // The caller holds most of the limit, so an entry cannot make more.
        let (end, _) = both(&format!(
            "{WORK}fn make(n: int): int {{\n var all = [fn(v: int) => v + n]\n for i in 0..9000 {{ all = all->push(fn(v: int) => v + i + n) }}\n return work(30000)\n }}\n\
             var held = [fn(v: int) => v]\nfor i in 0..30000 {{ held = held->push(fn(v: int) => v + i) }}\n\
             let r = parallel {{ a: make(1), b: make(2) }}\necho r.a + held->count(fn(x) => true)"
        ));
        assert!(end.is_err(), "{end:?}");
    }

    // What an index assignment costs depends on shared storage.
    #[test]
    fn a_program_with_an_index_assignment_is_not_armed() {
        let mut program = program(&format!(
            "{WORK}var all = [1]\nall[0] = 2\nlet r = parallel {{ a: work(1), b: work(2) }}"
        ));
        program.arm();
        assert!(
            program
                .bodies
                .iter()
                .flat_map(|b| &b.ops)
                .all(|op| !matches!(op, Op::Fork(_)))
        );
    }

    // Neither an entry that reads nor a block around one is joined. A block
    // that only computes still is.
    #[cfg(feature = "host")]
    #[test]
    fn a_block_that_can_reach_the_host_is_not_armed() {
        let forks = |p: &Program| {
            let ops = p.bodies.iter().flat_map(|b| &b.ops);
            ops.filter(|op| matches!(op, Op::Fork(_))).count()
        };
        let source = format!(
            "{WORK}fn load(n: int): int => work(n)\n\
             fn inner(n: int): int {{ let r = parallel {{ a: load(n), b: work(n) }}\n return r.b }}\n\
             let q = parallel {{ a: work(1), b: work(2) }}\n\
             let r = parallel {{ a: inner(1), b: work(2) }}\necho r.a + q.a"
        );
        let mut plain = program(&source);
        plain.arm();
        assert_eq!(forks(&plain), 3);
        // An application file cannot name a host operation, so put one, never
        // run, at the end of the body that only `load` stands for.
        let mut reads = program(&source);
        let calls = |ops: &[Op]| ops.iter().filter(|op| matches!(op, Op::Call(..))).count();
        let load = reads
            .bodies
            .iter()
            .position(|b| b.joins.is_empty() && calls(&b.ops) == 1 && b.ops.len() < 6)
            .unwrap();
        reads.bodies[load].ops.push(Op::Host(0));
        reads.arm();
        assert_eq!(forks(&reads), 1);
    }

    #[test]
    fn nested_blocks_share_the_helper_limit() {
        let (end, joined) = both(&format!(
            "{WORK}fn two(): int {{ let r = parallel {{ a: work(30000), b: work(30000) }}\n return r.a + r.b }}\n\
             let r = parallel {{ a: two(), b: two(), c: two(), d: two() }}\necho r.a + r.d"
        ));
        assert!(end.is_ok() && joined >= 1, "{end:?} {joined}");
        assert!(HELPERS.load(Relaxed) < WORKERS);
    }
}
