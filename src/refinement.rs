// A rule is data only. The same code checks constants and dynamic inputs in
// both backends. Values keep the representation of their base type.
use crate::{gc::Shared, values::Val};
use std::collections::{BTreeMap, BTreeSet};

// Source names never contain '#'. A numeric ID refers to one declaration
// in one module, even when multiple imports use the same type name.
pub fn rule_id(t: &str) -> Option<usize> {
    t.trim_end_matches('?').strip_prefix('#')?.parse().ok()
}

/// A pattern with the text it came from, so images and native builds can
/// rebuild it.
#[derive(Clone, Debug)]
pub struct Pat(pub String, pattern::Prog);

impl Pat {
    pub fn new(source: &str) -> Result<Self, ()> {
        pattern::compile(source).map(|prog| Self(source.to_owned(), prog))
    }
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub base: &'static str,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub one_of: bool,
    pub fold: u8,
    /// A compiled `pattern` rule, checked after the mapping flags.
    pub pattern: Option<Box<Pat>>,
    pub numbers: Vec<i64>,
    pub text: Vec<String>,
    pub variants: Vec<String>,
    pub fields: BTreeMap<String, String>,
    /// Fields declared `name?: T`. An absent one reads as `null`.
    pub optional: BTreeSet<String>,
    /// The declared name, reported as `expected` by a catchable boundary.
    pub name: String,
}

/// Mapping flags in fixed order: trim, then lower or upper.
pub fn fold(flags: u8, text: &str) -> String {
    let text = if flags & 1 != 0 { text.trim() } else { text };
    match flags {
        f if f & 2 != 0 => text.to_lowercase(),
        f if f & 4 != 0 => text.to_uppercase(),
        _ => text.to_owned(),
    }
}

impl Rule {
    pub fn check(
        &self,
        input: Val,
        nullable: bool,
        choice: bool,
        rules: &[Rule],
    ) -> Result<Val, String> {
        if (nullable && matches!(input, Val::Null)) || (choice && matches!(input, Val::Bool(false)))
        {
            return Ok(Val::Null);
        }
        self.validate(input, rules, 0)
    }

    fn validate(&self, input: Val, rules: &[Rule], depth: usize) -> Result<Val, String> {
        let value = input.coerce(self.base)?;
        if let Val::Map(items) = &value {
            // Recursive interfaces follow the input, never the declaration
            // graph alone. Bound the stack even for a deeply nested input.
            if depth >= 48 {
                return Err("KS_RESOURCE_LIMIT".into());
            }
            let mut copy = None;
            for (key, kind) in &self.fields {
                let Some(raw) = items.get(key) else {
                    // An absent optional field stays absent and reads as null.
                    if self.optional.contains(key) {
                        continue;
                    }
                    return Err("KS_FIELD".into());
                };
                if raw.ty() == kind.trim_end_matches('?')
                    || kind == "any"
                    || kind.ends_with('?') && matches!(raw, Val::Null)
                {
                    continue;
                }
                let checked = match rule_id(kind) {
                    Some(id) => rules[id].validate(raw.clone(), rules, depth + 1)?,
                    None => raw.clone().coerce(kind)?,
                };
                // Preserve aliases to the original map. Only allocate a new
                // map when conversion changes a field's representation.
                if checked != *raw {
                    copy.get_or_insert_with(|| (**items).clone())
                        .insert(key.clone(), checked);
                }
            }
            if let Some(fields) = copy {
                let mut checked = Shared::new(fields);
                checked.metadata = items.metadata.clone();
                let converted = Val::Map(checked);
                converted.check_text_limits()?;
                return Ok(converted);
            }
            return Ok(value);
        }
        if !self.variants.is_empty() {
            let Val::Str(name) = &value else {
                return Err("KS_TYPE".into());
            };
            return self
                .variants
                .binary_search_by(|variant| variant.as_str().cmp(name))
                .map(|_| value)
                .map_err(|_| "KS_ENUM".into());
        }
        let value = match &value {
            Val::Str(s) if self.fold != 0 => {
                let mapped = fold(self.fold, s);
                if mapped == **s {
                    value
                } else {
                    Val::Str(mapped.into())
                }
            }
            _ => value,
        };
        if let (Some(pat), Val::Str(s)) = (&self.pattern, &value)
            && !pat.1.is_match(s)
        {
            return Err("KS_REFINEMENT".into());
        }
        let (n, listed) = match &value {
            Val::Int(n) => (*n, self.numbers.binary_search(n).is_ok()),
            Val::Str(s) => (
                s.chars().count() as i64,
                self.text.binary_search_by(|t| t.as_str().cmp(s)).is_ok(),
            ),
            // A checked handle includes its leading @ and is ASCII.
            Val::Handle(s) => (
                (s.len() - 1) as i64,
                self.text.binary_search_by(|v| v.as_str().cmp(s)).is_ok(),
            ),
            _ => return Err("KS_TYPE".into()),
        };
        if listed != self.one_of
            || self.min.is_some_and(|min| n < min)
            || self.max.is_some_and(|max| n > max)
        {
            Err("KS_REFINEMENT".into())
        } else {
            Ok(value)
        }
    }
}

// Cold path after a failed check: one pass to the first failing declared
// field, so the cost stays linear in the input. Names come from declarations.
pub fn locate(input: Val, ty: &str, rules: &[Rule]) -> (String, String) {
    let mut keys = vec![];
    let expected = fault(input, ty, rules, 0, &mut keys).unwrap_or_else(|| name(ty, rules));
    keys.reverse();
    (keys.join("."), expected)
}

fn name(ty: &str, rules: &[Rule]) -> String {
    match rule_id(ty) {
        Some(id) if ty.ends_with('?') => format!("{}?", rules[id].name),
        Some(id) => rules[id].name.clone(),
        None => ty.to_owned(),
    }
}

fn fault(
    input: Val,
    ty: &str,
    rules: &[Rule],
    depth: usize,
    keys: &mut Vec<String>,
) -> Option<String> {
    if ty.ends_with('?') && matches!(input, Val::Null) {
        return None;
    }
    let Some(rule) = rule_id(ty).map(|id| &rules[id]) else {
        return input.coerce(ty).err().map(|_| ty.to_owned());
    };
    if rule.fields.is_empty() || depth >= 48 {
        return rule
            .validate(input, rules, depth)
            .err()
            .map(|_| name(ty, rules));
    }
    let Ok(Val::Map(items)) = input.coerce(rule.base) else {
        return Some(name(ty, rules));
    };
    for (key, kind) in &rule.fields {
        let found = match items.get(key) {
            None if rule.optional.contains(key) => None,
            None => Some(name(kind, rules)),
            Some(raw) if raw.ty() == kind.trim_end_matches('?') || kind == "any" => None,
            // Report an optional field's declared type, not its nullable read.
            Some(raw) if rule.optional.contains(key) => fault(
                raw.clone(),
                kind.trim_end_matches('?'),
                rules,
                depth + 1,
                keys,
            ),
            Some(raw) => fault(raw.clone(), kind, rules, depth + 1, keys),
        };
        if found.is_some() {
            keys.push(key.clone());
            return found;
        }
    }
    None
}

/// A bounded full-match regex subset (ASCII pattern, linear time, no
/// backtracking). Literals, `.`, `[...]`, `[^...]`, `\d \w \s`, groups, `|`,
/// `* + ?` and `{m,n}`. Limits: 256 pattern bytes, 512 instructions,
/// repeat counts up to 100, nesting 16, input 64K bytes.
pub mod pattern {
    type R<T> = Result<T, ()>;
    const MAX: usize = 512;
    /// Longer input fails the rule, which bounds work to 64K chars x 512 steps.
    const MAX_INPUT: usize = 1 << 16;

    #[derive(Clone, Debug)]
    pub struct Prog {
        ops: Vec<(u8, u16, u16)>,
        set: Vec<(u8, u8)>,
    }

    struct P<'a> {
        s: &'a [u8],
        i: usize,
        g: Prog,
    }

    impl P<'_> {
        fn peek(&self) -> u8 {
            self.s.get(self.i).copied().unwrap_or(0)
        }
        fn emit(&mut self, op: u8, a: usize, b: usize) -> R<usize> {
            if self.g.ops.len() >= MAX {
                return Err(());
            }
            self.g.ops.push((op, a as u16, b as u16));
            Ok(self.g.ops.len() - 1)
        }
        fn alt(&mut self, depth: u8) -> R<()> {
            if depth > 16 {
                return Err(());
            }
            let start = self.g.ops.len();
            self.seq(depth)?;
            if self.peek() == b'|' {
                self.i += 1;
                self.g.ops.insert(start, (2, 0, 0));
                shift(&mut self.g.ops[start + 1..], start, 1);
                let jmp = self.emit(3, 0, 0)?;
                self.g.ops[start] = (2, start as u16 + 1, jmp as u16 + 1);
                self.alt(depth)?;
                self.g.ops[jmp].1 = self.g.ops.len() as u16;
            }
            Ok(())
        }
        fn seq(&mut self, depth: u8) -> R<()> {
            while !matches!(self.peek(), 0 | b'|' | b')') {
                let start = self.g.ops.len();
                self.atom(depth)?;
                self.repeat(start)?;
            }
            Ok(())
        }
        fn class(&mut self, c: u8) -> R<bool> {
            let set: &[(u8, u8)] = match c {
                b'd' => &[(b'0', b'9')],
                b'w' => &[(b'0', b'9'), (b'A', b'Z'), (b'_', b'_'), (b'a', b'z')],
                b's' => &[(b' ', b' '), (9, 13)],
                c if c.is_ascii_punctuation() => return Ok(false),
                _ => return Err(()),
            };
            self.g.set.extend_from_slice(set);
            Ok(true)
        }
        fn atom(&mut self, depth: u8) -> R<()> {
            let c = self.peek();
            self.i += 1;
            let first = self.g.set.len();
            match c {
                b'(' => {
                    self.alt(depth + 1)?;
                    if self.peek() != b')' {
                        return Err(());
                    }
                    self.i += 1;
                    return Ok(());
                }
                b'.' => self.g.set.push((0, 255)),
                b'[' => {
                    let neg = self.peek() == b'^';
                    self.i += neg as usize;
                    while self.peek() != b']' || self.g.set.len() == first {
                        let c = self.peek();
                        self.i += 1;
                        if c == 0 {
                            return Err(());
                        }
                        if c == b'\\' {
                            let e = self.peek();
                            self.i += 1;
                            if self.class(e)? {
                                continue;
                            }
                        }
                        let mut hi = c;
                        if self.peek() == b'-'
                            && !matches!(self.s.get(self.i + 1), None | Some(b']'))
                        {
                            hi = self.s[self.i + 1];
                            self.i += 2;
                        }
                        if hi < c {
                            return Err(());
                        }
                        self.g.set.push((c, hi));
                    }
                    self.i += 1;
                    self.emit(1 + 4 * !neg as u8, first, self.g.set.len() - first)?;
                    return Ok(());
                }
                b'\\' => {
                    let e = self.peek();
                    self.i += 1;
                    if !self.class(e)? {
                        self.g.set.push((e, e));
                    }
                }
                0 | b'*' | b'+' | b'?' | b'{' => return Err(()),
                c => self.g.set.push((c, c)),
            }
            self.emit(5, first, self.g.set.len() - first)?;
            Ok(())
        }
        fn number(&mut self) -> R<usize> {
            let start = self.i;
            while self.peek().is_ascii_digit() {
                self.i += 1;
            }
            std::str::from_utf8(&self.s[start..self.i])
                .ok()
                .and_then(|n| n.parse().ok())
                .filter(|&n| n <= 100)
                .ok_or(())
        }
        fn repeat(&mut self, start: usize) -> R<()> {
            let (min, max) = match self.peek() {
                b'*' => (0, None),
                b'+' => (1, None),
                b'?' => (0, Some(1)),
                b'{' => {
                    self.i += 1;
                    let min = self.number()?;
                    let max = if self.peek() == b',' {
                        self.i += 1;
                        if self.peek() == b'}' {
                            None
                        } else {
                            Some(self.number()?)
                        }
                    } else {
                        Some(min)
                    };
                    if self.peek() != b'}' || max.is_some_and(|m| m < min) {
                        return Err(());
                    }
                    (min, max)
                }
                _ => return Ok(()),
            };
            self.i += 1;
            let atom: Vec<_> = self.g.ops.drain(start..).collect();
            let n = atom.len();
            let put = |g: &mut Prog| -> R<()> {
                let at = g.ops.len();
                if at + n >= MAX {
                    return Err(());
                }
                g.ops.extend(atom.iter().map(|&(op, a, b)| {
                    if op == 2 || op == 3 {
                        (op, a + (at - start) as u16, b + (at - start) as u16)
                    } else {
                        (op, a, b)
                    }
                }));
                Ok(())
            };
            for _ in 0..min {
                put(&mut self.g)?;
            }
            match max {
                None => {
                    let top = self.emit(2, 0, 0)?;
                    put(&mut self.g)?;
                    self.emit(3, top, 0)?;
                    self.g.ops[top] = (2, top as u16 + 1, self.g.ops.len() as u16);
                }
                Some(max) => {
                    for _ in min..max {
                        let top = self.emit(2, 0, 0)?;
                        put(&mut self.g)?;
                        self.g.ops[top] = (2, top as u16 + 1, self.g.ops.len() as u16);
                    }
                }
            }
            Ok(())
        }
    }

    fn shift(ops: &mut [(u8, u16, u16)], from: usize, by: u16) {
        for op in ops {
            if op.0 == 2 || op.0 == 3 {
                if op.1 as usize >= from {
                    op.1 += by
                }
                if op.2 as usize >= from {
                    op.2 += by
                }
            }
        }
    }

    pub fn compile(pattern: &str) -> Result<Prog, ()> {
        let s = pattern.as_bytes();
        if s.len() > 256 || !pattern.is_ascii() {
            return Err(());
        }
        let mut p = P {
            s,
            i: 0,
            g: Prog {
                ops: vec![],
                set: vec![],
            },
        };
        p.alt(0)?;
        if p.i != s.len() {
            return Err(());
        }
        p.emit(4, 0, 0)?;
        Ok(p.g)
    }

    impl Prog {
        fn add(&self, list: &mut Vec<usize>, seen: &mut [bool], pc: usize) {
            let mut stack = vec![pc];
            while let Some(pc) = stack.pop() {
                if std::mem::replace(&mut seen[pc], true) {
                    continue;
                }
                match self.ops[pc] {
                    (3, a, _) => stack.push(a as usize),
                    (2, a, b) => stack.extend([b as usize, a as usize]),
                    _ => list.push(pc),
                }
            }
        }
        #[inline(never)]
        pub fn is_match(&self, text: &str) -> bool {
            if text.len() > MAX_INPUT {
                return false;
            }
            let n = self.ops.len();
            let (mut cur, mut next) = (vec![], vec![]);
            let mut seen = vec![false; n];
            self.add(&mut cur, &mut seen, 0);
            for c in text.chars() {
                seen.fill(false);
                next.clear();
                for &pc in &cur {
                    let (op, a, b) = self.ops[pc];
                    let hit = op != 4 && {
                        let c = if c.is_ascii() { c as u8 } else { 128 };
                        let any = self.set[a as usize..(a + b) as usize]
                            .iter()
                            .any(|&(lo, hi)| lo <= c && c <= hi);
                        any == (op == 5)
                    };
                    if hit {
                        self.add(&mut next, &mut seen, pc + 1);
                    }
                }
                std::mem::swap(&mut cur, &mut next);
            }
            cur.iter().any(|&pc| self.ops[pc].0 == 4)
        }
    }
}
