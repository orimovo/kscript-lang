//! `match`: arms with several values, ranges and blocks.
use super::nullability::{Facts, exits, merge};
use super::updates::node;
use super::*;

/// The results of a match, in order.
fn results(e: &Expr) -> impl Iterator<Item = &Expr> {
    let (cases, fallback) = match &e.kind {
        E::Match(_, cases, fallback) => (cases.as_slice(), fallback.as_ref()),
        _ => (&[][..], None),
    };
    let last = fallback.map(|(_, value)| &**value);
    cases.iter().map(|(_, value)| value).chain(last)
}

/// The blocks that a match may run, also those of a match inside an arm.
pub(super) fn blocks(e: &Expr) -> Vec<&[Stmt]> {
    let mut found = vec![];
    for value in results(e) {
        match &value.kind {
            E::Block(body) => found.push(body.as_slice()),
            _ => found.extend(blocks(value)),
        }
    }
    found
}

/// Whether `e` is a match and `leaves` holds for each of its arms. One of them
/// always runs: without `any`, the arms name every case.
pub(super) fn each_arm(e: &Expr, leaves: fn(&[Stmt]) -> bool) -> bool {
    matches!(e.kind, E::Match(..))
        && results(e).all(|value| match &value.kind {
            E::Block(body) => leaves(body),
            E::Throw(_) => true,
            _ => each_arm(value, leaves),
        })
}

/// The patterns of one arm.
pub(super) fn alternatives(pattern: &Expr) -> &[Expr] {
    match &pattern.kind {
        E::Several(items) => items,
        _ => std::slice::from_ref(pattern),
    }
}

pub(super) fn patterns(cases: &[(Expr, Expr)]) -> Vec<&Expr> {
    cases
        .iter()
        .flat_map(|(pattern, _)| alternatives(pattern))
        .collect()
}

/// The first and last number of a range pattern, and whether it takes both.
fn range(pattern: &Expr) -> Option<(&Expr, &Expr, bool)> {
    match &pattern.kind {
        E::Binary(a, op, b) if matches!(op.as_str(), ".." | "..=") => Some((a, b, op == "..=")),
        _ => None,
    }
}

/// The whole numbers that a literal pattern takes.
fn numbers(pattern: &Expr) -> Option<(i128, i128)> {
    let number = |e: &Expr| match &e.kind {
        E::Int(n) => Some(i128::from(*n)),
        E::Unary(op, e) if op == "-" => match e.kind {
            E::Int(n) => Some(-i128::from(n)),
            _ => None,
        },
        _ => None,
    };
    match range(pattern) {
        Some((a, b, both)) => Some((number(a)?, number(b)? - i128::from(!both))),
        None => number(pattern).map(|n| (n, n)),
    }
}

/// The type of several results: one that all have, or `any`.
#[derive(Default)]
struct Kinds(Option<String>);

impl Kinds {
    fn push(&mut self, kind: String) {
        if self.0.get_or_insert_with(|| kind.clone()) != &kind {
            self.0 = Some("any".into());
        }
    }
}

/// What the arms of one match share.
pub(super) struct Arms {
    entry: Facts,
    /// What holds after every arm that goes on.
    after: Option<Facts>,
    kinds: Kinds,
    pub(super) done: Vec<usize>,
    alone: bool,
    direct: bool,
}

impl Compiler<'_, '_> {
    pub(super) fn arms(&self, e: &Expr, alone: bool) -> Arms {
        Arms {
            entry: self.facts.clone(),
            after: None,
            kinds: Kinds::default(),
            done: vec![],
            alone,
            direct: alone || self.direct == node(e),
        }
    }

    /// Compile one result. A match that is a statement leaves nothing on the
    /// stack.
    pub(super) fn arm(&mut self, arms: &mut Arms, value: &Expr) -> Result<()> {
        self.facts = arms.entry.clone();
        let outer = self.direct;
        let kind = if !arms.alone {
            self.direct = if arms.direct { node(value) } else { 0 };
            match &value.kind {
                E::Block(body) => self.block_value(body, span(value), arms.direct)?,
                E::Throw(_) => {
                    self.expr(value)?;
                    None
                }
                _ => Some(self.expr(value)?),
            }
        } else if let E::Block(body) = &value.kind {
            self.block(body)?;
            (!exits(body)).then(String::new)
        } else {
            self.expression_statement(value)?;
            (!matches!(value.kind, E::Throw(_)) && !each_arm(value, exits)).then(String::new)
        };
        self.direct = outer;
        if let Some(kind) = kind {
            merge(&mut arms.after, &self.facts);
            arms.kinds.push(kind);
        }
        Ok(())
    }

    /// The type of the whole match. Plain values stay untyped unless `typed`.
    pub(super) fn arms_end(&mut self, arms: Arms, slot: usize, typed: bool) -> String {
        for jump in arms.done {
            self.patch(jump);
        }
        self.facts = arms.after.unwrap_or(arms.entry);
        self.clear_from(slot);
        self.live = slot;
        let kind = arms.kinds.0.filter(|_| typed);
        kind.unwrap_or_else(|| "any".into())
    }

    /// Statements whose last line is the value. Null when no path reaches
    /// that line. `direct`: nothing else waits on the stack.
    pub(super) fn block_value(
        &mut self,
        body: &[Stmt],
        at: Span,
        direct: bool,
    ) -> Result<Option<String>> {
        // Operands on the stack belong to the expression around this block, so
        // no jump may leave it.
        let outer = (!direct && !self.held).then(|| {
            self.held = true;
            std::mem::take(&mut self.loops)
        });
        let kind = self.last_value(body, at, direct)?;
        if let Some(loops) = outer {
            self.held = false;
            self.loops = loops;
        }
        Ok(kind)
    }

    fn last_value(&mut self, body: &[Stmt], at: Span, direct: bool) -> Result<Option<String>> {
        let missing = |at| {
            let message = "The last line of this block has to be a value";
            Err(err("KS_TYPE", at, message))
        };
        let Some((last, front)) = body.split_last() else {
            return missing(at);
        };
        let first = self.live;
        self.scopes.push(HashMap::new());
        self.statements(front)?;
        self.at = (last.start, last.end);
        #[cfg(feature = "debug")]
        if let Some(info) = &mut self.debug
            && !matches!(last.kind, S::Return(_) | S::Break | S::Continue)
        {
            info.statements.push((self.body.ops.len(), last.start));
        }
        let kind = match &last.kind {
            S::Expr(e) => {
                self.direct = if direct { node(e) } else { 0 };
                let kind = self.expr(e)?;
                let leaves = matches!(e.kind, E::Throw(_)) || each_arm(e, exits);
                (!leaves).then_some(kind)
            }
            S::If(branches, no) if !no.is_empty() => {
                let mut ends = vec![];
                let mut kinds = Kinds::default();
                let mut after = None;
                for (test, yes) in branches {
                    let mark = self.assigned.len();
                    self.condition(test)?;
                    let jump = self.emit(Op::BranchFalse(0));
                    let entry = self.facts.clone();
                    let otherwise = self.proves(test, false, mark);
                    self.learn(self.proves(test, true, mark));
                    if let Some(kind) = self.last_value(yes, self.at, direct)? {
                        merge(&mut after, &self.facts);
                        kinds.push(kind);
                    }
                    ends.push(self.emit(Op::Jump(0)));
                    self.patch(jump);
                    self.facts = entry;
                    self.learn(otherwise);
                }
                if let Some(kind) = self.last_value(no, self.at, direct)? {
                    merge(&mut after, &self.facts);
                    kinds.push(kind);
                }
                for end in ends {
                    self.patch(end);
                }
                if let Some(after) = after {
                    self.facts = after;
                }
                kinds.0
            }
            _ if exits(body) => {
                self.statements(std::slice::from_ref(last))?;
                // Never reached. It keeps the stack as high as after a value.
                self.emit(Op::Null);
                None
            }
            _ => return missing((last.start, last.end)),
        };
        self.clear_from(first);
        self.live = first;
        self.pop_scope();
        Ok(kind)
    }

    /// `match` as a value or, `alone`, as a statement.
    pub(super) fn matched(&mut self, e: &Expr, alone: bool) -> Result<String> {
        let E::Match(input, cases, fallback) = &e.kind else {
            unreachable!()
        };
        let mut arms = self.arms(e, alone);
        let mut subject = self.expr(input)?;
        let patterns = patterns(cases);
        // An untyped subject matched against variants is checked as
        // that enum once, before any arm reads its payload.
        if subject == "any"
            && let Some(pattern) = patterns.first()
        {
            let callee = match &pattern.kind {
                E::Call(callee, _) => callee,
                _ => *pattern,
            };
            if let E::Property(target, member, false, _) = &callee.kind
                && let Some((id, _)) = self.tagged_variant(target, member, span(callee))?
            {
                self.emit(Op::Refine(id, false, false));
                subject = format!("#{id}");
            }
        }
        let slot = self.slot()?;
        self.emit(Op::Store(slot));
        arms.entry = self.facts.clone();
        if let Some(id) = rule_id(&subject).filter(|&id| self.cx.program.rules[id].base == UNION) {
            return self.union_match(id, &subject, slot, e, arms);
        }
        if let Some(id) = rule_id(&subject).filter(|&id| self.cx.program.rules[id].base == "tagged")
        {
            return self.tagged_match(id, &subject, slot, e, arms);
        }
        let mut last_open = false;
        match rule_id(&subject).filter(|&id| !self.cx.program.rules[id].variants.is_empty()) {
            Some(id) => {
                let members: Vec<_> = patterns
                    .iter()
                    .map(|pattern| (self.arm_member(pattern, id), span(pattern)))
                    .collect();
                let nullable = subject.ends_with('?');
                self.match_coverage(id, nullable, &members, &patterns, fallback, e)?;
                last_open = fallback.is_none();
            }
            None => {
                if fallback.is_none() {
                    return Err(self.missing_wildcard(e));
                }
                self.refuse_struct_arms(&patterns)?;
                repeats(&patterns)?;
            }
        }
        for (i, (pattern, value)) in cases.iter().enumerate() {
            if last_open && i + 1 == cases.len() {
                self.arm(&mut arms, value)?;
                continue;
            }
            let mut found = vec![];
            for (i, pattern) in alternatives(pattern).iter().enumerate() {
                if i > 0 {
                    found.push(self.emit(Op::KeepTrue(0)));
                }
                self.pattern_test(pattern, &subject, slot)?;
            }
            for jump in found {
                self.patch(jump);
            }
            let next = self.emit(Op::BranchFalse(0));
            self.arm(&mut arms, value)?;
            arms.done.push(self.emit(Op::Jump(0)));
            self.patch(next);
        }
        if let Some((_, fallback)) = fallback {
            self.arm(&mut arms, fallback)?;
        }
        Ok(self.arms_end(arms, slot, false))
    }

    /// Leaves on the stack whether the value in `slot` is what `pattern` says.
    fn pattern_test(&mut self, pattern: &Expr, subject: &str, slot: usize) -> Result<()> {
        if patterns::pattern_text(pattern).is_some() {
            return Err(err(
                "KS_TYPE",
                span(pattern),
                "An arm compares values. Use if with ->matches() for a pattern",
            ));
        }
        let Some((from, to, both)) = range(pattern) else {
            self.emit(Op::Load(slot));
            self.expr_for(pattern, subject)?;
            let equal = self.key("==");
            self.emit(Op::Binary(equal));
            return Ok(());
        };
        let kind = self.cx.underlying(subject);
        let number = matches!(&*kind, "int" | "float");
        if !number && !matches!(&*kind, "any" | "int?" | "float?") {
            return Err(err("KS_TYPE", span(pattern), "Only a number is in a range"));
        }
        let test = |c: &mut Self, bound: &Expr, op: &str| -> Result<()> {
            c.emit(Op::Load(slot));
            if c.expr(bound)? != "int" {
                return Err(err("KS_TYPE", span(bound), "Expected a whole number"));
            }
            let op = c.key(op);
            c.emit(Op::Binary(op));
            Ok(())
        };
        // The marked operators are false for anything but a number.
        let skip = usize::from(number);
        test(self, from, &"#>="[skip..])?;
        let outside = self.emit(Op::KeepFalse(0));
        test(self, to, &(if both { "#<=" } else { "#<" })[skip..])?;
        self.patch(outside);
        Ok(())
    }

    /// `match event { Event.Paid(amount) => ... }` over the value in `slot`.
    fn tagged_match(
        &mut self,
        enum_id: usize,
        subject: &str,
        slot: usize,
        e: &Expr,
        mut arms: Arms,
    ) -> Result<String> {
        let E::Match(_, cases, fallback) = &e.kind else {
            unreachable!()
        };
        let tag = self.key("#tag");
        let equal = self.key("==");
        let unequal = self.key("!=");
        let nullable = subject.ends_with('?');
        let patterns = patterns(cases);
        let mut members = vec![];
        for pattern in &patterns {
            let (member, ..) = self.variant_pattern(pattern, enum_id)?;
            members.push((Some(member), span(pattern)));
        }
        self.match_coverage(enum_id, nullable, &members, &patterns, fallback, e)?;
        for (i, (pattern, value)) in cases.iter().enumerate() {
            let several = alternatives(pattern);
            // Covered variants leave the last arm nothing to test.
            let last = fallback.is_none() && i + 1 == cases.len();
            // A null subject selects no variant.
            let absent = (nullable && !last).then(|| {
                self.emit(Op::Load(slot));
                self.emit(Op::Null);
                self.emit(Op::Binary(unequal));
                self.emit(Op::BranchFalse(0))
            });
            let mut bound = None;
            let mut found = vec![];
            for (i, pattern) in several.iter().enumerate() {
                let (member, record, names) = self.variant_pattern(pattern, enum_id)?;
                if several.len() > 1 && names.iter().any(|(name, _)| name != "_") {
                    return Err(err(
                        "KS_ARGUMENT",
                        span(pattern),
                        "An arm for several variants reads no fields. Write _ for each",
                    ));
                }
                bound = Some((record, names));
                if last {
                    continue;
                }
                if i > 0 {
                    found.push(self.emit(Op::KeepTrue(0)));
                }
                self.emit(Op::Load(slot));
                self.emit(Op::String(tag));
                self.emit(Op::Index);
                let member = self.key(&member);
                self.emit(Op::String(member));
                self.emit(Op::Binary(equal));
            }
            for jump in found {
                self.patch(jump);
            }
            let next = (!last).then(|| self.emit(Op::BranchFalse(0)));
            let start = self.live;
            self.scopes.push(HashMap::new());
            let (record, names) = bound.expect("an arm has a pattern");
            for (name, field) in names {
                if name == "_" {
                    continue;
                }
                // Hide an outer `any`, which this arm would
                // otherwise read in place of the skipped field.
                if name == "any" {
                    self.skip_any()?;
                    continue;
                }
                self.emit(Op::Load(slot));
                let key = self.key(&field);
                self.emit(Op::String(key));
                self.emit(Op::Index);
                let kind = self.cx.program.rules[record].fields[&field].clone();
                let local = self.declare(&name, kind, false)?;
                self.emit(Op::Store(local));
            }
            self.arm(&mut arms, value)?;
            self.pop_scope();
            self.clear_from(start);
            self.live = start;
            if let Some(next) = next {
                arms.done.push(self.emit(Op::Jump(0)));
                self.patch(next);
            }
            if let Some(absent) = absent {
                self.patch(absent);
            }
        }
        if let Some((_, fallback)) = fallback {
            self.arm(&mut arms, fallback)?;
        }
        Ok(self.arms_end(arms, slot, true))
    }
}

/// A literal that earlier arms already take can never be chosen, and neither
/// can a range without a number.
fn repeats(patterns: &[&Expr]) -> Result<()> {
    let refuse = |pattern: &Expr, message| Err(err("KS_UNREACHABLE", span(pattern), message));
    for (i, pattern) in patterns.iter().enumerate() {
        let earlier = &patterns[..i];
        let repeated = match numbers(pattern) {
            Some((from, to)) if from > to => {
                return refuse(pattern, "This range holds no number");
            }
            Some((from, to)) => earlier
                .iter()
                .filter_map(|e| numbers(e))
                .any(|(a, b)| a <= from && to <= b),
            None => earlier.iter().any(|e| same_literal(&e.kind, &pattern.kind)),
        };
        if repeated {
            return refuse(pattern, "Arm repeats an earlier one");
        }
    }
    Ok(())
}
