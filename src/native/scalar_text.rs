// Lower a bounded, straight-line range body to borrowed string slices and
// checked integers. No slice can escape an iteration. A failed guard abandons
// the iteration so the ordinary instructions keep the exact error location.
use crate::vm::{Op, Program};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Int,
    Text,
    Bool,
    Null,
    List,
    Handle,
}

pub(super) fn emit(
    p: &Program,
    id: usize,
    pc: usize,
    blocks: &BTreeSet<usize>,
    pure: bool,
) -> Option<String> {
    use Op::*;
    let ops = &p.bodies[id].ops;
    let RangeEnd(counter, bound, exit) = ops[pc] else {
        return None;
    };
    if exit <= pc + 3 || exit - pc > 64 || blocks.range(pc + 1..exit).next().is_some() {
        return None;
    }
    let [body @ .., Clear(start, end), Advance(c, b, d), Jump(back)] = &ops[pc + 1..exit] else {
        return None;
    };
    if (*c, *b, *d, *back) != (counter, bound, exit, pc) || *start != bound + 1 || end - start > 64
    {
        return None;
    }
    let mut inputs = BTreeMap::from([(counter, Kind::Int), (bound, Kind::Int)]);
    let mut writes = BTreeSet::new();
    let mut temps = BTreeMap::new();
    let mut stack = Vec::new();
    let mut code = std::string::String::new();
    let mut caches = 0;
    let mut skip = 0;
    let mut steps = exit - pc;
    let mut peak = 0;
    let mut text = false;
    let name = |k: usize| &*p.strings[k];
    for (pos, &op) in body.iter().enumerate() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let mut input = |i: usize, kind: Kind| {
            if i >= *start {
                return (temps.get(&i) == Some(&kind)).then_some(());
            }
            if *inputs.entry(i).or_insert(kind) != kind {
                return None;
            }
            Some(())
        };
        let d = stack.len();
        peak = peak.max(d);
        let (kind, rhs) = match op {
            Int(n) => (Kind::Int, format!("{n}i64")),
            String(k) => {
                if name(k).len() > 256 {
                    return None;
                }
                (Kind::Text, format!("{:?}", name(k)))
            }
            Load(i) => {
                let kind = if let Some(&k) = temps.get(&i) {
                    k
                } else if matches!(body.get(pos + 1..pos + 3), Some([Load(_) | Int(_), Index])) {
                    Kind::List
                } else {
                    Kind::Int
                };
                input(i, kind)?;
                (kind, format!("v{i}"))
            }
            Index if stack.ends_with(&[Kind::List, Kind::Int]) => {
                stack.truncate(d - 2);
                text = true;
                let mut select = format!(
                    "match t{}.get(idx) {{Some(Val::Str(x))=>&**x,_=>break}}",
                    d - 2
                );
                // A direct list operand is immutable for this batch. Reuse
                // its projections only for literal delimiters. Look up each
                // index on demand so unvisited elements cannot raise errors.
                while let [String(delim), Method(method, 1), ..] = &body[pos + 1 + skip..] {
                    if !matches!(name(*method), "before" | "after") || name(*delim).len() > 256 {
                        break;
                    }
                    select = format!(
                        "values::Text::segment({select},{:?},{},false)",
                        name(*delim),
                        name(*method) == "before"
                    );
                    skip += 2;
                }
                if skip > 0
                    && caches < 2
                    && matches!(pos.checked_sub(2).map(|a|body[a]),Some(Load(i)) if i<counter)
                {
                    select = format!(
                        "if let Some(Some(value))=cache{caches}.get(idx) {{*value}}else{{let value={select}; if let Some(slot)=cache{caches}.get_mut(idx){{*slot=Some(value);}} value}}"
                    );
                    caches += 1;
                }
                (
                    Kind::Text,
                    format!(
                        "{{let Ok(idx)=usize::try_from(t{}) else{{break}};{select}}}",
                        d - 1
                    ),
                )
            }
            Method(k, 1)
                if stack.ends_with(&[Kind::Text, Kind::Text])
                    && matches!(name(k), "before" | "after") =>
            {
                stack.truncate(d - 2);
                (
                    Kind::Text,
                    format!(
                        "values::Text::segment(t{},t{},{},false)",
                        d - 2,
                        d - 1,
                        name(k) == "before"
                    ),
                )
            }
            LocalField(i, k, false) if name(k) == "length" => {
                input(i, Kind::Text)?;
                peak = peak.max(d + 1);
                steps += 1;
                (Kind::Int, format!("v{i}.chars().count() as i64"))
            }
            LocalField(i, k, false) if name(k) == "name" => {
                input(i, Kind::Handle)?;
                peak = peak.max(d + 1);
                steps += 1;
                text = true;
                (Kind::Text, format!("v{i}.trim_start_matches('@')"))
            }
            Binary(k)
                if matches!(name(k), "==" | "!=" | "===" | "!==")
                    && stack.ends_with(&[Kind::Text, Kind::Text]) =>
            {
                stack.truncate(d - 2);
                (
                    Kind::Bool,
                    format!(
                        "t{} {} t{}",
                        d - 2,
                        if name(k).starts_with('!') { "!=" } else { "==" },
                        d - 1
                    ),
                )
            }
            Assert if stack.last() == Some(&Kind::Bool) => {
                stack.pop();
                writeln!(code, "if !t{} {{break;}}", d - 1).unwrap();
                (Kind::Null, "()".into())
            }
            Pop => {
                stack.pop()?;
                continue;
            }
            AddInt | SubInt | MulInt | Binary(_) if stack.ends_with(&[Kind::Int, Kind::Int]) => {
                let method = match op {
                    Binary(k) => match name(k) {
                        "%" => "checked_rem",
                        "+" => "checked_add",
                        "-" => "checked_sub",
                        "*" => "checked_mul",
                        _ => return None,
                    },
                    _ => super::checked_method(op),
                };
                stack.truncate(d - 2);
                (
                    Kind::Int,
                    format!(
                        "match t{}.{method}(t{}) {{Some(x)=>x,None=>break}}",
                        d - 2,
                        d - 1
                    ),
                )
            }
            Cast(k) if name(k) == "int" && stack.last() == Some(&Kind::Int) => continue,
            Store(i) if d == 1 => {
                let k = stack.pop()?;
                if (*start..*end).contains(&i) {
                    temps.insert(i, k);
                } else if i < counter && k == Kind::Int {
                    input(i, Kind::Int)?;
                    writes.insert(i);
                } else {
                    return None;
                }
                writeln!(code, "let v{i}=t0;").unwrap();
                continue;
            }
            _ => return None,
        };
        writeln!(code, "let t{}={rhs};", stack.len()).unwrap();
        stack.push(kind);
    }
    if !text || !stack.is_empty() || writes.is_empty() {
        return None;
    }
    let mut out = format!(
        "if s.stack.len()+{peak}<=65536 && s.locals[base+{start}..base+{end}].iter().all(|v|matches!(v,Val::Null))"
    );
    for (&i, &kind) in &inputs {
        let pat = match kind {
            Kind::Int => format!("&Val::Int(mut r{i})"),
            Kind::List => format!("Val::List(v{i})"),
            Kind::Handle => format!("Val::Handle(v{i})"),
            _ => return None,
        };
        write!(out, " && let {pat}=&s.locals[base+{i}]").unwrap();
    }
    let fuel = if pure {
        "s.remaining"
    } else {
        "s.batch_steps()"
    };
    out.push_str("{\n");
    for i in 0..caches {
        writeln!(out, "let mut cache{i}:[Option<&str>;4]=[None;4];").unwrap();
    }
    writeln!(out,"let count=r{counter}.abs_diff(r{bound}).min(({fuel}/{steps}) as u64);let delta=if r{counter}<r{bound}{{1}}else{{-1}};let mut done=0;while done<count {{").unwrap();
    for (&i, &kind) in &inputs {
        if kind == Kind::Int {
            writeln!(out, "let v{i}=r{i};").unwrap();
        }
    }
    out.push_str(&code);
    for slot in &writes {
        writeln!(out, "r{slot}=v{slot};").unwrap();
    }
    writeln!(
        out,
        "r{counter}+=delta;done+=1;}}s.remaining-=done as usize*{steps};"
    )
    .unwrap();
    for slot in writes.iter().chain([&counter]) {
        writeln!(out, "s.store_int(base+{slot},r{slot});").unwrap();
    }
    out.push_str("}\n");
    Some(out)
}
