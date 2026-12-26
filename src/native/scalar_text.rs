// Lower a bounded, straight-line range body to borrowed string slices and
// checked integers. No slice can escape an iteration. A failed guard abandons
// the iteration so the ordinary instructions keep the exact error location.
use crate::maps::{BTreeMap, BTreeSet};
use crate::vm::{Op, Program};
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
    operands: &mut super::Operands,
) -> Option<String> {
    use Op::*;
    let ops = &p.bodies[id].ops;
    let RangeEnd(counter, bound, exit) = ops[pc] else {
        return None;
    };
    if exit <= (pc + 3) as u32 || exit - pc as u32 > 64 {
        return None;
    }
    let [body @ .., Clear(start, end), Advance(c, b, d), Jump(back)] = &ops[pc + 1..exit as usize]
    else {
        return None;
    };
    if (*c, *b, *d, *back) != (counter, bound, exit, pc) || *start != bound + 1 || end - start > 64
    {
        return None;
    }
    let mut steps = exit - pc as u32;
    let mut expanded = Vec::new();
    let mut extra_guard = std::string::String::new();
    let mut commit = std::string::String::new();
    let mut temp_end = *end;
    let mut charged_fields = 0;
    let body = if let Some(&inner) = blocks.range(pc + 1..exit as usize).next() {
        // Only unroll a final, straight-line, constant range. Preserve its
        // header exit, virtual steps, temporaries and post-loop slots.
        if inner > (exit - 3) as usize {
            return None;
        }
        let [prefix @ .., Int(lo), Store(a), Int(hi), Store(b)] = &ops[pc + 1..inner] else {
            return None;
        };
        let [
            RangeEnd(c, d, e),
            inner_ops @ ..,
            Clear(t, u),
            Advance(i, j, f),
            Jump(k),
        ] = &ops[inner..(exit - 3) as usize]
        else {
            return None;
        };
        let (a32, b32) = (*a as u32, *b as u32);
        if (a32, b32, *c, *d, *e, *i, *j, *f, *k)
            != (*end, *end + 1, a32, b32, exit - 3, a32, b32, *e, inner)
            || *t != (*b + 1) as u32
            || *u < *t
            || *u - *t > 64
            || blocks.range(inner + 1..*e as usize).next().is_some()
        {
            return None;
        }
        let count = usize::try_from(lo.abs_diff(*hi)).ok()?;
        if !(1..=16).contains(&count) || count * inner_ops.len() > 256 {
            return None;
        }
        // Keep inner control slots intact on every guarded failure.
        write!(extra_guard," && s.locals[base+{a}..base+{t}].iter().all(|v|matches!(v,Val::Null|Val::Int(_))) && s.locals[base+{t}..base+{u}].iter().all(|v|matches!(v,Val::Null))").unwrap();
        write!(
            commit,
            "if done>0 {{s.store_int(base+{a},{hi}); s.store_int(base+{b},{hi});}}"
        )
        .unwrap();
        temp_end = *u;
        steps += ((count - 1) * (*e - inner as u32) as usize + 1) as u32;
        expanded.extend_from_slice(prefix);
        // Hoist only complete local bindings whose reads and outputs stay
        // unchanged through the loop. Preserve the original step cost.
        let mut cut = 0;
        let mut fields = 0;
        let mut assigned = BTreeSet::new();
        let mut changed = BTreeSet::new();
        // Prove every inner temporary read is dominated by a store in
        // this iteration. An unrolled copy may never borrow a stale value.
        for &op in inner_ops {
            let read = match op {
                Load(slot) => Some(slot),
                LocalField(slot, _, _) => Some(slot as usize),
                _ => None,
            };
            if let Some(slot) = read
                && slot >= *t as usize
                && !assigned.contains(&slot)
            {
                return None;
            }
            if let Store(slot) = op
                && (!assigned.insert(slot) || slot < *t as usize)
            {
                changed.insert(slot);
            }
        }
        for (pos, &op) in inner_ops.iter().enumerate() {
            match op {
                Load(i) if i == *a || changed.contains(&i) => break,
                LocalField(i, _, _) if i as usize == *a || changed.contains(&(i as usize)) => break,
                LocalField(..) => fields += 1,
                Refine(..) | Assert | Pop => break,
                Store(i) if changed.contains(&i) => break,
                Store(_) => {
                    cut = pos + 1;
                    charged_fields = (count - 1) * fields;
                }
                _ => {}
            }
        }
        expanded.extend_from_slice(&inner_ops[..cut]);
        let inner_ops = &inner_ops[cut..];
        for n in 0..count as i64 {
            let index = if lo < hi { *lo + n } else { *lo - n };
            for &op in inner_ops {
                expanded.push(match op {
                    Load(slot) if slot == *a => Int(index),
                    Store(slot) if (*start..*t).contains(&(slot as u32)) => return None,
                    _ => op,
                });
            }
        }
        expanded.as_slice()
    } else {
        body
    };
    steps += charged_fields as u32;
    let mut inputs = BTreeMap::from([(counter, Kind::Int), (bound, Kind::Int)]);
    let mut writes = BTreeSet::new();
    let mut temps = BTreeMap::new();
    let mut stack = Vec::new();
    let mut code = std::string::String::new();
    let mut caches = 0;
    let mut skip = 0;
    let mut peak = 1;
    let mut text = false;
    let mut ascii = BTreeSet::new();
    let name = |k: usize| &*p.strings[k];
    for (pos, &op) in body.iter().enumerate() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let mut input = |i: usize, kind: Kind| {
            if i >= *start as usize {
                return (temps.get(&i) == Some(&kind)).then_some(());
            }
            if *inputs.entry(i as u32).or_insert(kind) != kind {
                return None;
            }
            Some(())
        };
        let d = stack.len();
        peak = peak.max(d);
        let (kind, rhs) = match op {
            Int(n) => (Kind::Int, operands.int(n)),
            String(k) => {
                if name(k).len() > 256 {
                    return None;
                }
                (Kind::Text, operands.text(p, k))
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
                if kind == Kind::Handle {
                    return None;
                }
                (kind, format!("v{i}"))
            }
            // A `check:` runs once for each value, as written.
            Refine(k, false, false) if d > 0 && p.rules[k].hooks.is_empty() => {
                let (kind, source, variant) = match (p.rules[k].base, stack.pop()?) {
                    ("int", Kind::Int) => (Kind::Int, format!("Val::Int(t{})", d - 1), "Int"),
                    ("handle", Kind::Text) => (
                        Kind::Handle,
                        format!("Val::Str(t{}.into())", d - 1),
                        "Handle",
                    ),
                    _ => return None,
                };
                (
                    kind,
                    format!(
                        "match s.rules[{k}].check({source},false,false,&s.rules) {{ Ok(Val::{variant}(v))=>v, _=>break }}"
                    ),
                )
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
                    if !matches!(name(*method as usize), "before" | "after")
                        || name(*delim).len() > 256
                    {
                        break;
                    }
                    select = format!(
                        "values::Text::segment({select},{:?},{},false)",
                        name(*delim),
                        name(*method as usize) == "before"
                    );
                    skip += 2;
                }
                if skip > 0
                    && caches < 2
                    && matches!(pos.checked_sub(2).map(|a|body[a]),Some(Load(i)) if i<counter as usize)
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
                    && matches!(name(k as usize), "before" | "after") =>
            {
                stack.truncate(d - 2);
                (
                    Kind::Text,
                    format!(
                        "values::Text::segment(t{},t{},{},false)",
                        d - 2,
                        d - 1,
                        name(k as usize) == "before"
                    ),
                )
            }
            LocalField(i, k, false) if name(k as usize) == "length" => {
                input(i as usize, Kind::Text)?;
                peak = peak.max(d + 1);
                steps += 1;
                (
                    Kind::Int,
                    if ascii.contains(&(i as usize)) {
                        format!("v{i}.len() as i64")
                    } else {
                        format!("v{i}.chars().count() as i64")
                    },
                )
            }
            LocalField(i, k, false) if name(k as usize) == "name" => {
                input(i as usize, Kind::Handle)?;
                peak = peak.max(d + 1);
                steps += 1;
                text = true;
                (Kind::Text, format!("v{i}.trim_start_matches('@')"))
            }
            Binary(k) | Compare(k)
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
            Cast(k) if name(k) == "string" && stack.last() == Some(&Kind::Text) => continue,
            Cast(k) if name(k) == "int" && stack.last() == Some(&Kind::Int) => continue,
            Store(i) if d == 1 => {
                let k = stack.pop()?;
                ascii.remove(&i);
                // Only a validated handle produces an ASCII name. An
                // assignment from arbitrary text must count Unicode scalars.
                if let Some(LocalField(receiver, field, false)) =
                    pos.checked_sub(1).map(|prev| body[prev])
                    && name(field as usize) == "name"
                    && temps.get(&(receiver as usize)) == Some(&Kind::Handle)
                {
                    ascii.insert(i);
                }
                if (*start..temp_end).contains(&(i as u32)) {
                    temps.insert(i, k);
                } else if i < counter as usize && k == Kind::Int {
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
    out.push_str(&extra_guard);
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
    out.push_str(&commit);
    for slot in writes.iter().chain([&(counter as usize)]) {
        writeln!(out, "s.store_int(base+{slot},r{slot});").unwrap();
    }
    out.push_str("}\n");
    Some(out)
}
