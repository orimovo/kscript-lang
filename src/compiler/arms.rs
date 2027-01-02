//! The arms of a `match`: several patterns, ranges and statements.
use super::*;
use std::slice::from_ref;

/// The patterns of one arm.
pub(super) fn patterns(pattern: &Expr) -> &[Expr] {
    match &pattern.kind {
        E::Either(all) => all,
        _ => from_ref(pattern),
    }
}

/// `low..high` as an arm, with whether `high` is taken.
fn range(pattern: &Expr) -> Option<(&Expr, &Expr, bool)> {
    match &pattern.kind {
        E::Binary(low, op, high) if matches!(op.as_str(), ".." | "..=") => {
            Some((low, high, op == "..="))
        }
        _ => None,
    }
}

/// The values that a block can give: its last line, or the last line of each
/// branch of an `if` with an `else` that ends it.
pub(super) fn results(stmts: &[Stmt]) -> Vec<&Expr> {
    let mut found = vec![];
    let mut pending = vec![stmts];
    while let Some(stmts) = pending.pop() {
        match stmts.last().map(|s| &s.kind) {
            Some(S::Expr(value)) => found.push(value),
            Some(S::If(branches, no)) if !no.is_empty() => {
                pending.push(no);
                pending.extend(branches.iter().rev().map(|(_, yes)| yes.as_slice()));
            }
            _ => {}
        }
    }
    found
}

fn number(kind: &str) -> bool {
    matches!(kind, "int" | "float")
}

/// Whether no value of one type is ever equal to a value of the other. A type
/// that this does not know gives no, and so do two optional types, as null
/// equals null.
pub(super) fn never_equal(left: &str, right: &str) -> bool {
    let family = |kind: &str| match kind.trim_end_matches('?') {
        "int" | "float" => Some(0),
        "string" => Some(1),
        "bool" => Some(2),
        "money" => Some(3),
        "duration" => Some(4),
        "map" => Some(5),
        "list" => Some(6),
        kind if kind.ends_with("[]") && !kind.contains('|') => Some(6),
        _ => None,
    };
    let both_null = left.ends_with('?') && right.ends_with('?');
    !both_null && matches!((family(left), family(right)), (Some(a), Some(b)) if a != b)
}

/// A value of an arm that is known while compiling.
#[derive(PartialEq, PartialOrd)]
enum Known {
    Int(i64),
    Float(f64),
    Text(String),
    Bool(bool),
}

impl Known {
    fn order(&self, other: &Self) -> Option<std::cmp::Ordering> {
        match (self, other) {
            (Self::Int(a), Self::Float(b)) => (*a as f64).partial_cmp(b),
            (Self::Float(a), Self::Int(b)) => a.partial_cmp(&(*b as f64)),
            (Self::Int(_), Self::Int(_))
            | (Self::Float(_), Self::Float(_))
            | (Self::Text(_), Self::Text(_))
            | (Self::Bool(_), Self::Bool(_)) => self.partial_cmp(other),
            _ => None,
        }
    }
}

/// From `low` to `high`, which is taken when `closed`.
struct Interval {
    low: Known,
    high: Known,
    closed: bool,
}

impl Interval {
    fn overlaps(&self, other: &Self) -> bool {
        // Whether `low` is still inside the end of `of`.
        let before = |low: &Known, of: &Self| match low.order(&of.high) {
            Some(std::cmp::Ordering::Less) => true,
            Some(std::cmp::Ordering::Equal) => of.closed,
            _ => false,
        };
        before(&self.low, other) && before(&other.low, self)
    }
}

impl Compiler<'_, '_> {
    fn known_value(&self, e: &Expr) -> Option<Known> {
        Some(match &e.kind {
            E::Int(n) => Known::Int(*n),
            E::Float(n) => Known::Float(*n),
            E::Str(text) => Known::Text(text.clone()),
            E::Bool(b) => Known::Bool(*b),
            E::Unary(op, inner) if op == "-" => match self.known_value(inner)? {
                Known::Int(n) => Known::Int(n.checked_neg()?),
                Known::Float(n) => Known::Float(-n),
                _ => return None,
            },
            _ => match &self.cx.constant_values[self.inline_constant(e)?].value {
                Val::Int(n) => Known::Int(*n),
                Val::Float(n) => Known::Float(*n),
                Val::Str(text) => Known::Text(text.to_string()),
                Val::Bool(b) => Known::Bool(*b),
                _ => return None,
            },
        })
    }

    /// Refuses a value or a range that takes what an earlier arm takes, and a
    /// range that takes nothing. Only what is known while compiling.
    pub(super) fn overlapping_arms(&self, cases: &[(Expr, Expr)]) -> Result<()> {
        let mut seen: Vec<Interval> = vec![];
        for pattern in cases.iter().flat_map(|(pattern, _)| patterns(pattern)) {
            let found = match range(pattern) {
                Some((low, high, closed)) => self
                    .known_value(low)
                    .zip(self.known_value(high))
                    .map(|(low, high)| Interval { low, high, closed }),
                None => self
                    .known_value(pattern)
                    .zip(self.known_value(pattern))
                    .map(|(low, high)| Interval {
                        low,
                        high,
                        closed: true,
                    }),
            };
            // Bounds of two types are refused where the arm is compiled.
            let found = found.filter(|found| found.low.order(&found.high).is_some());
            let Some(found) = found else { continue };
            let refused = |message| Err(err("KS_UNREACHABLE", span(pattern), message));
            if !found.overlaps(&found) {
                return refused(text!("This range holds no value"));
            }
            if seen.iter().any(|earlier| earlier.overlaps(&found)) {
                return refused(text!("An earlier arm already takes this"));
            }
            seen.push(found);
        }
        Ok(())
    }

    /// `x?->upper()`: `null` when `x` is, else the call on it.
    pub(super) fn safe_call(&mut self, receiver: &Expr, call: &Expr) -> Result<String> {
        let kind = self.expr(receiver)?;
        let start = self.live;
        let slot = self.slot()?;
        self.emit(Op::Store(slot));
        self.emit(Op::Load(slot));
        self.emit(Op::Null);
        let unequal = self.key("!=");
        self.emit(Op::Binary(unequal));
        let absent = self.emit(Op::BranchFalse(0));
        self.scopes.push(HashMap::new());
        let kind = nullability::non_null(&kind);
        self.scopes.last_mut().unwrap().insert(
            crate::syntax::IMPLICIT.into(),
            Binding {
                listed: None,
                task: false,
                written: false,
                slot,
                kind,
                mutable: false,
                model: self.model.take(),
                #[cfg(feature = "debug")]
                start_pc: self.body.ops.len(),
            },
        );
        let result = self.expr(call)?;
        self.pop_scope();
        let done = self.emit(Op::Jump(0));
        self.patch(absent);
        self.emit(Op::Null);
        self.patch(done);
        self.clear_from(start);
        self.live = start;
        Ok(match nullability::accepts_null(&result) {
            true => result,
            false => format!("{result}?"),
        })
    }

    /// Leaves whether the value in `slot` is one of the arm's patterns.
    pub(super) fn arm_test(&mut self, pattern: &Expr, slot: usize, subject: &str) -> Result<()> {
        let equal = self.key("==");
        let mut matched = vec![];
        for (i, pattern) in patterns(pattern).iter().enumerate() {
            if i > 0 {
                matched.push(self.emit(Op::KeepTrue(0)));
            }
            if patterns::pattern_text(pattern).is_some() {
                return Err(err(
                    "KS_TYPE",
                    span(pattern),
                    text!("An arm compares values. Use if with ->matches() for a pattern"),
                ));
            }
            match range(pattern) {
                Some((low, high, taken)) => {
                    self.range_test(pattern, slot, subject, low, high, taken)?
                }
                None => {
                    self.emit(Op::Load(slot));
                    let kind = self.expr_for(pattern, subject)?;
                    let (held, kind) = (
                        self.cx.underlying(subject.trim_end_matches('?')),
                        self.cx.underlying(&kind),
                    );
                    if never_equal(&held, &kind) {
                        let message = format!("A {held} is never equal to a {kind}");
                        return Err(err("KS_UNREACHABLE", span(pattern), &message));
                    }
                    self.emit(Op::Binary(equal));
                }
            }
        }
        for jump in matched {
            self.patch(jump);
        }
        Ok(())
    }

    fn range_test(
        &mut self,
        pattern: &Expr,
        slot: usize,
        subject: &str,
        low: &Expr,
        high: &Expr,
        taken: bool,
    ) -> Result<()> {
        let held = self
            .cx
            .underlying(subject.trim_end_matches('?'))
            .into_owned();
        // A value of no known type compares as `>=` compares it.
        let any = held == "any";
        if !any
            && !matches!(
                held.as_str(),
                "int" | "float" | "money" | "duration" | "string"
            )
        {
            return Err(err(
                "KS_TYPE",
                span(pattern),
                text!("A range arm needs a number. Give the matched value a number type"),
            ));
        }
        // `null` is in no range.
        let absent = subject.ends_with('?').then(|| {
            self.emit(Op::Load(slot));
            self.emit(Op::Null);
            let unequal = self.key("!=");
            self.emit(Op::Binary(unequal));
            self.emit(Op::KeepFalse(0))
        });
        let below = if taken { "<=" } else { "<" };
        let mut under = None;
        for (end, op) in [(low, ">="), (high, below)] {
            self.emit(Op::Load(slot));
            let kind = self.expr(end)?;
            let bound = self.cx.underlying(&kind).into_owned();
            if !any && bound != held && !(number(&bound) && number(&held)) {
                return Err(err(
                    "KS_TYPE",
                    span(end),
                    &format!("A range of {held} values ends in {held}, not {bound}"),
                ));
            }
            let op = self.key(op);
            self.emit(Op::Binary(op));
            if under.is_none() {
                under = Some(self.emit(Op::KeepFalse(0)));
            }
        }
        for jump in under.into_iter().chain(absent) {
            self.patch(jump);
        }
        Ok(())
    }

    /// The value of the arm `body` of the match at `placed`. `None` when the
    /// arm leaves and gives no value. `after` gathers what holds behind it.
    pub(super) fn arm_value(
        &mut self,
        body: &Expr,
        placed: Option<bool>,
        after: &mut Option<Facts>,
    ) -> Result<Option<String>> {
        let entry = self.facts.clone();
        let (kind, leaves) = match &body.kind {
            E::Block(stmts) => (self.arm_block(stmts, placed)?, nullability::exits(stmts)),
            // In a match that is a line of its own, a call is a line too, so a
            // bare update stores what it gives.
            E::Method(..) | E::Safe(..) if placed == Some(true) => {
                self.at = (body.start, body.end);
                self.expression_statement(body)?;
                self.emit(Op::Null);
                (None, false)
            }
            _ => {
                if let (E::Match(..), Some(statement)) = (&body.kind, placed) {
                    self.place = Some((updates::node(body), statement));
                }
                (Some(self.expr(body)?), false)
            }
        };
        if !leaves {
            nullability::merge(after, &self.facts);
        }
        self.facts = entry;
        Ok(kind.filter(|_| !leaves))
    }

    // `placed` says that nothing else is on the stack, so the statements may
    // leave. It holds whether the match is a whole statement.
    fn arm_block(&mut self, stmts: &[Stmt], placed: Option<bool>) -> Result<Option<String>> {
        let statement = placed == Some(true);
        let stacked = self.stacked;
        if placed.is_none() {
            self.stacked = stacked.or(Some(self.loops.len()));
        }
        let start = self.live;
        self.scopes.push(HashMap::new());
        let kind = match stmts.split_last() {
            Some((
                Stmt {
                    kind: S::Expr(value),
                    start,
                    end,
                },
                before,
                // The last line of a block is the arm's value, also where the
                // match is a statement and nothing reads it.
            )) if !matches!(value.kind, E::Throw(_)) && (!statement || updates::idle(value)) => {
                self.statements(before)?;
                self.at = (*start, *end);
                Some(self.expr(value)?)
            }
            Some((
                Stmt {
                    kind: S::If(branches, no),
                    start,
                    end,
                },
                before,
            )) if !no.is_empty() => {
                self.statements(before)?;
                self.at = (*start, *end);
                self.arm_if(branches, no, placed)?
            }
            last => {
                self.statements(stmts)?;
                let gives = last.is_some_and(|_| !nullability::exits(stmts));
                if !statement && (gives || stmts.is_empty()) {
                    return Err(err(
                        "KS_TYPE",
                        self.at,
                        text!(
                            "This arm gives no value. End it with one, or write the match as a statement"
                        ),
                    ));
                }
                self.emit(Op::Null);
                None
            }
        };
        self.clear_from(start);
        self.live = start;
        self.pop_scope();
        self.stacked = stacked;
        Ok(kind)
    }

    /// The `if` that ends a block is its value: each branch is a block too.
    fn arm_if(
        &mut self,
        branches: &[(Expr, Vec<Stmt>)],
        no: &[Stmt],
        placed: Option<bool>,
    ) -> Result<Option<String>> {
        let mut ends = Vec::with_capacity(branches.len());
        let mut kinds = vec![];
        let mut after = None;
        for (test, yes) in branches {
            let mark = self.assigned.len();
            self.condition(test)?;
            let jump = self.emit(Op::BranchFalse(0));
            let entry = self.facts.clone();
            let otherwise = self.proves(test, false, mark);
            self.learn(self.proves(test, true, mark));
            let dropped = self.never(test).then(|| self.mark());
            let kind = self.arm_block(yes, placed)?;
            if !nullability::exits(yes) {
                nullability::merge(&mut after, &self.facts);
            }
            match &dropped {
                Some(mark) => self.rewind(mark),
                None => {
                    kinds.extend(kind);
                    ends.push(self.emit(Op::Jump(0)));
                }
            }
            self.patch(jump);
            self.facts = entry;
            self.learn(otherwise);
        }
        kinds.extend(self.arm_block(no, placed)?);
        if !nullability::exits(no) {
            nullability::merge(&mut after, &self.facts);
        }
        if let Some(after) = after {
            self.facts = after;
        }
        for end in ends {
            self.patch(end);
        }
        Ok((!kinds.is_empty()).then(|| joined(kinds)))
    }

    /// Refuses a `return` that would leave values behind.
    pub(super) fn may_return(&self) -> Result<()> {
        match self.stacked {
            Some(_) => Err(err("KS_RETURN", self.at, STACKED)),
            None => Ok(()),
        }
    }

    /// The same for `break` and `continue` of a loop outside the arm.
    pub(super) fn may_leave_loop(&self) -> Result<()> {
        match self.stacked {
            Some(loops) if self.loops.len() <= loops => Err(err("KS_LOOP", self.at, STACKED)),
            _ => Ok(()),
        }
    }
}

const STACKED: &str =
    "An arm leaves only when its match is a whole statement or the value of let, return or echo";

/// The type that every arm gives.
pub(super) fn joined(mut kinds: Vec<String>) -> String {
    match kinds.windows(2).all(|pair| pair[0] == pair[1]) {
        true => kinds.pop().unwrap_or_else(|| "null".into()),
        false => "any".into(),
    }
}
