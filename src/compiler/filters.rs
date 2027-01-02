//! A condition for a `Self.Filter` parameter, `Book->where(.pages > 300)`.
//! The compiler checks each field, operator and value against the model and
//! gives the library a closed tree of plain data. No text of the condition
//! reaches it: `{all: [..]}`, `{any: [..]}`, `{not: node}` and the leaf
//! `{field, op, value}`, with `fold: true` for `ignoreCase`, or
//! `{field, op, other}` where `other` names a second field. A left side that is
//! worked out is `{calc, op, value}`: a tree of `{field}`, `{value}`, `{lower}`,
//! `{trim}`, `{else}`, `{add}`, `{sub}` and `{mul}`. It has no `field`, so a
//! library that knows none of it stops and never tests another thing.
use super::*;

/// A written condition. Only a parameter takes it.
pub(super) const FILTER: &str = "Self.Filter";

/// How deep a written condition nests, and how many tests it holds.
const MAX_DEPTH: usize = 8;
const MAX_TESTS: usize = 64;

/// Any other test would tell what the field holds, bit by bit.
const HIDDEN: &str = "A hidden field is only compared with == and !=";

/// The word a comparison has in the library, and the one with its sides
/// swapped, for the fix of `300 < .pages`.
const TESTS: &[(&str, &str, &str)] = &[
    ("==", "eq", "=="),
    ("!=", "ne", "!="),
    ("<", "lt", ">"),
    ("<=", "le", ">="),
    (">", "gt", "<"),
    (">=", "ge", "<="),
    ("in", "in", "in"),
];

/// Whether a parameter of this type takes a condition.
pub(super) fn takes(ty: &str) -> bool {
    ty.trim_end_matches('?') == FILTER
}

/// Whether an argument is a condition and not a record: it starts from a
/// `.field`, a `not` or two sides, which no record does. `own` is the
/// parameter in its place, which may take the name of a field.
pub(super) fn condition(value: &Expr, own: Option<&crate::syntax::Param>) -> bool {
    match &value.kind {
        E::Fn(f) => {
            let word = |p: &crate::syntax::Param| {
                p.ty.starts_with("Self.Field") || p.ty.starts_with(queries::PATH)
            };
            f.params
                .first()
                .is_some_and(|p| p.name == crate::syntax::IMPLICIT)
                && !own.is_some_and(word)
        }
        E::Unary(op, _) => op == "not",
        E::Binary(_, op, _) => {
            matches!(op.as_str(), "and" | "or") || TESTS.iter().any(|test| test.0 == op)
        }
        _ => false,
    }
}

/// A verb that takes fields or a condition gets one of them.
pub(super) fn one_condition(fields: bool, test: bool, at: Span) -> Result<()> {
    match (fields, test) {
        (true, true) => {
            let text = text!("Name fields or write one condition, not both. Join them with and");
            Err(err("KS_ARGUMENT", at, text))
        }
        (false, false) => {
            let text = text!("Name a field or write a condition, as in .pages > 300");
            Err(err("KS_MISSING", at, text))
        }
        _ => Ok(()),
    }
}

fn unwritten(at: Span) -> Value {
    err(
        "KS_ARGUMENT",
        at,
        text!(
            "Write a condition on the model's fields, as in .pages > 300 and .title->startsWith(\"The\")"
        ),
    )
}

/// What a written `.title`, or `.title->lower()`, works on: the chain itself,
/// when it starts at a field of the row.
fn chain(value: &Expr) -> Option<&Expr> {
    let E::Fn(f) = &value.kind else {
        return None;
    };
    let ([param], [stmt]) = (f.params.as_slice(), f.body.as_slice()) else {
        return None;
    };
    let S::Return(Some(body)) = &stmt.kind else {
        return None;
    };
    (param.name == crate::syntax::IMPLICIT && rooted(body)).then_some(body)
}

/// Whether a chain of methods ends in one field of the row.
fn rooted(body: &Expr) -> bool {
    match &body.kind {
        E::Property(base, _, false, _) => {
            matches!(&base.kind, E::Name(n) if n == crate::syntax::IMPLICIT)
        }
        E::Method(target, ..) => rooted(target),
        _ => false,
    }
}

/// Whether a side of a test is worked out from a field: a method on it, or
/// `??`, `+`, `-`, `*` or `/` of it.
fn computed(value: &Expr) -> bool {
    match &value.kind {
        E::Binary(left, op, _) if matches!(op.as_str(), "??" | "+" | "-" | "*" | "/") => {
            queries::dotted(left).is_some() || computed(left)
        }
        _ => chain(value).is_some_and(|body| matches!(body.kind, E::Method(..))),
    }
}

/// `.title->startsWith("The")`: what it asks, the method and its arguments.
fn text_test(value: &Expr) -> Option<(&Expr, &str, usize, &[Arg])> {
    let body = chain(value)?;
    let E::Method(target, method, args, at) = &body.kind else {
        return None;
    };
    Some((target, method, *at, args))
}

impl Compiler<'_, '_> {
    /// Emit the tree of a written condition. `Ok(None)` leaves a null, or the
    /// library's own call, to the type check.
    #[inline(never)]
    pub(super) fn filter(
        &mut self,
        value: &Expr,
        model: Option<queries::Model>,
    ) -> Result<Option<String>> {
        let Some((record, _)) = model.filter(|_| !matches!(value.kind, E::Null)) else {
            return Ok(None);
        };
        self.filter_node(value, record, 0, &mut 0)?;
        Ok(Some("map".into()))
    }

    fn filter_node(
        &mut self,
        value: &Expr,
        record: usize,
        depth: usize,
        tests: &mut usize,
    ) -> Result<()> {
        let at = span(value);
        if depth > MAX_DEPTH {
            let text = format!("A condition nests at most {MAX_DEPTH} deep");
            return Err(err("KS_LIMIT", at, &text));
        }
        let word = |c: &mut Self, text: &str| {
            let key = c.key(text);
            c.emit(Op::String(key));
        };
        match &value.kind {
            E::Unary(op, inner) if op == "not" => {
                word(self, "not");
                self.filter_node(inner, record, depth + 1, tests)?;
                self.emit(Op::Map(1));
                return Ok(());
            }
            E::Binary(_, op, _) if matches!(op.as_str(), "and" | "or") => {
                // `a and b and c` is one level.
                let (mut parts, mut rest) = (vec![], value);
                while let E::Binary(left, same, right) = &rest.kind
                    && same == op
                {
                    parts.push(&**right);
                    rest = left;
                }
                parts.push(rest);
                word(self, if op == "and" { "all" } else { "any" });
                for part in parts.iter().rev() {
                    self.filter_node(part, record, depth + 1, tests)?;
                }
                self.emit(Op::List(parts.len()));
                self.emit(Op::Map(1));
                return Ok(());
            }
            _ => {}
        }
        *tests += 1;
        if *tests > MAX_TESTS {
            let text = format!("A condition holds at most {MAX_TESTS} tests");
            return Err(err("KS_LIMIT", at, &text));
        }
        if let E::Binary(left, op, right) = &value.kind {
            let Some(&(_, name, swapped)) = TESTS.iter().find(|test| test.0 == op) else {
                return Err(unwritten(at));
            };
            if computed(left) {
                word(self, "calc");
                let kind = self.filter_calc(record, left, None, depth)?;
                word(self, "op");
                word(self, name);
                word(self, "value");
                self.filter_value(&kind, name, right, span(left))?;
                self.emit(Op::Map(3));
                return Ok(());
            }
            let Some((field, start)) = queries::dotted(left) else {
                if queries::dotted(right).is_some() && op != "in" {
                    let text = format!("Write the field on the left, as in .field {swapped} value");
                    return Err(err("KS_ARGUMENT", at, &text));
                }
                return Err(unwritten(span(left)));
            };
            let kind = self.filter_field(record, field, start)?;
            if let Some((other, place)) = queries::dotted(right) {
                let plain = kind.strip_prefix("hidden ").unwrap_or(&kind);
                let id = rule_id(plain.trim_end_matches('?'));
                if id.is_some_and(|id| {
                    self.cx.program.rules[id]
                        .variants
                        .iter()
                        .any(|v| v == other)
                }) {
                    let text = format!("Write {other} without the dot");
                    return Err(err("KS_ARGUMENT", span(right), &text));
                }
                if op == "in" {
                    let text = text!("`in` takes a list of values, not another field");
                    return Err(err("KS_ARGUMENT", span(right), text));
                }
                word(self, "op");
                word(self, name);
                word(self, "other");
                self.filter_pair(record, (field, &kind), name, (other, place))?;
                self.emit(Op::Map(3));
                return Ok(());
            }
            word(self, "op");
            word(self, name);
            word(self, "value");
            self.filter_value(&kind, name, right, (start, start + field.len()))?;
            self.emit(Op::Map(3));
            return Ok(());
        }
        // A bare bool field is its own test.
        if let Some((field, start)) = queries::dotted(value) {
            let kind = self.filter_field(record, field, start)?;
            if self.filter_base(&kind) != "bool" {
                let text =
                    text!("Only a bool field is a condition by itself. Compare it with a value");
                return Err(err("KS_TYPE", (start, start + field.len()), text));
            }
            word(self, "op");
            word(self, "eq");
            word(self, "value");
            self.emit(Op::Bool(true));
            self.emit(Op::Map(3));
            return Ok(());
        }
        let Some((target, method, place, args)) = text_test(value) else {
            return Err(unwritten(at));
        };
        let place = (place, place + method.len());
        if !matches!(method, "startsWith" | "endsWith" | "contains") {
            let text = text!("A condition takes startsWith, endsWith and contains");
            return Err(err("KS_METHOD", place, text));
        }
        if let E::Property(_, field, false, start) = &target.kind {
            let kind = self.filter_field(record, field, *start)?;
            if is_hidden(&kind) {
                return Err(err("KS_TYPE", place, HIDDEN));
            }
            if !matches!(self.filter_base(&kind), "string" | "email" | "slug") {
                let text = format!("{field} is no text, so it has no {method}");
                return Err(err("KS_TYPE", place, &text));
            }
        } else {
            word(self, "calc");
            let kind = self.filter_chain(record, target, depth)?;
            if self.filter_base(&kind) != "string" {
                let text = format!("This is no text, so it has no {method}");
                return Err(err("KS_TYPE", place, &text));
            }
        }
        word(self, "op");
        word(self, method);
        word(self, "value");
        let folds = self.filter_text(args, place)?;
        self.emit(Op::Map(3 + usize::from(folds)));
        Ok(())
    }

    /// Emit the tree of a side that is worked out, and return what it holds:
    /// `string`, `int`, `float` or the kind of the field it starts from.
    /// `wanted` is the kind that the other operand of `+` or `??` holds.
    fn filter_calc(
        &mut self,
        record: usize,
        value: &Expr,
        wanted: Option<&str>,
        depth: usize,
    ) -> Result<String> {
        let at = span(value);
        if depth > MAX_DEPTH {
            let text = format!("A condition nests at most {MAX_DEPTH} deep");
            return Err(err("KS_LIMIT", at, &text));
        }
        if let Some(body) = chain(value) {
            return self.filter_chain(record, body, depth);
        }
        let E::Binary(left, op, right) = &value.kind else {
            // A value of the program, of the kind that stands beside it.
            let Some(kind) = wanted else {
                return Err(unwritten(at));
            };
            let key = self.key("value");
            self.emit(Op::String(key));
            self.filter_operand(value, kind)?;
            self.emit(Op::Map(1));
            return Ok(kind.into());
        };
        let word = match op.as_str() {
            "??" => "else",
            "+" => "add",
            "-" => "sub",
            "*" => "mul",
            "/" => "div",
            _ => return Err(unwritten(at)),
        };
        // The side with a field says what the other one has to be.
        if !computed(left) && queries::dotted(left).is_none() {
            let text = text!("Start with the field, as in .price ?? 0 or .pages + 1");
            return Err(err("KS_ARGUMENT", at, text));
        }
        let key = self.key(word);
        self.emit(Op::String(key));
        let kind = self.filter_calc(record, left, None, depth + 1)?;
        let base = self.filter_base(&kind);
        let fits = match word {
            "else" => matches!(base, "string" | "email" | "slug" | "int" | "float" | "bool"),
            _ => matches!(base, "int" | "float"),
        };
        if !fits || self.is_enum(&kind) {
            let text = match word {
                "else" => text!("?? takes a number, a text or a bool here"),
                _ => text!("Only two numbers are added, taken away, multiplied or divided"),
            };
            return Err(err("KS_TYPE", at, text));
        }
        let plain = match base {
            "email" | "slug" => "string",
            base => base,
        };
        // A divisor of the program may have decimals, also beside a whole number.
        let wanted = match (word, plain) {
            ("div", "int") => "float",
            _ => plain,
        };
        let other = self.filter_calc(record, right, Some(wanted), depth + 1)?;
        let second = match self.filter_base(&other) {
            "email" | "slug" => "string",
            base => base,
        };
        // `/` makes a float of both sides, so a whole number may divide one
        // with decimals, and the other way round.
        let numbers = word == "div" && matches!(second, "int" | "float");
        if (second != plain && !numbers) || self.is_enum(&other) {
            let text = text!("Both sides have to hold the same kind of value");
            return Err(err("KS_TYPE", span(right), text));
        }
        self.emit(Op::List(2));
        self.emit(Op::Map(1));
        // `/` of two whole numbers is a float, as in the language.
        Ok(if word == "div" { "float" } else { plain }.into())
    }

    /// `.title`, or `->lower()` and `->trim()` on it.
    fn filter_chain(&mut self, record: usize, body: &Expr, depth: usize) -> Result<String> {
        match &body.kind {
            E::Property(_, field, false, start) => {
                let key = self.key("field");
                self.emit(Op::String(key));
                let kind = self.filter_named(record, field, *start)?;
                let at = (*start, *start + field.len());
                if is_hidden(&kind) {
                    return Err(err("KS_TYPE", at, HIDDEN));
                }
                let key = self.key(field);
                self.emit(Op::String(key));
                self.emit(Op::Map(1));
                Ok(kind)
            }
            E::Method(target, method, args, start)
                if matches!(method.as_str(), "lower" | "trim") && args.is_empty() =>
            {
                if depth > MAX_DEPTH {
                    let text = format!("A condition nests at most {MAX_DEPTH} deep");
                    return Err(err("KS_LIMIT", span(body), &text));
                }
                let key = self.key(method);
                self.emit(Op::String(key));
                let kind = self.filter_chain(record, target, depth + 1)?;
                if !matches!(self.filter_base(&kind), "string" | "email" | "slug")
                    || self.is_enum(&kind)
                {
                    let text = format!("Only a text has {method}");
                    return Err(err("KS_TYPE", (*start, *start + method.len()), &text));
                }
                self.emit(Op::Map(1));
                Ok("string".into())
            }
            _ => Err(unwritten(span(body))),
        }
    }

    /// Whether a kind is one of an enum's words.
    fn is_enum(&self, kind: &str) -> bool {
        rule_id(kind.trim_end_matches('?'))
            .is_some_and(|id| !self.cx.program.rules[id].variants.is_empty())
    }

    /// Emit the name of the second field of a comparison, checked to hold
    /// what the first one holds.
    fn filter_pair(
        &mut self,
        record: usize,
        (field, kind): (&str, &str),
        op: &str,
        (other, start): (&str, usize),
    ) -> Result<()> {
        let at = (start, start + other.len());
        if field == other {
            let text = text!("A field compared with itself says nothing. Name another field");
            return Err(err("KS_ARGUMENT", at, text));
        }
        let second = self.filter_named(record, other, start)?;
        if is_hidden(kind) || is_hidden(&second) {
            return Err(err("KS_TYPE", at, HIDDEN));
        }
        let (one, two) = (kind.trim_end_matches('?'), second.trim_end_matches('?'));
        let (base, held) = (self.filter_base(one), self.filter_base(two));
        if base.is_empty() || base == "money" || base != held {
            let text = format!("{other} cannot be compared with {field}");
            return Err(err("KS_TYPE", at, &text));
        }
        let listed =
            |id: Option<usize>| id.is_some_and(|id| !self.cx.program.rules[id].variants.is_empty());
        let (first, last) = (rule_id(one), rule_id(two));
        if listed(first) || listed(last) {
            // Two enums are equal only when they are the same one.
            if !matches!(op, "eq" | "ne") || one != two {
                let text = format!("{other} cannot be compared with {field}");
                return Err(err("KS_TYPE", at, &text));
            }
        } else if !matches!(op, "eq" | "ne")
            && !matches!(base, "int" | "float" | "string" | "date" | "datetime")
        {
            let text = text!("Only a number or a text has an order. Use == or !=");
            return Err(err("KS_TYPE", at, text));
        }
        // A number that happens to equal an ID says nothing about the row.
        let model = |id: Option<usize>| id.is_some_and(|id| self.cx.model_id(id).is_some());
        if model(first) != model(last) {
            let text = format!("{other} cannot be compared with {field}");
            return Err(err("KS_TYPE", at, &text));
        }
        if let Some(id) = first {
            self.same_model_id(id, last, at)?;
        }
        let key = self.key(other);
        self.emit(Op::String(key));
        Ok(())
    }

    /// The text to look for, then `fold` when the call says `ignoreCase`.
    fn filter_text(&mut self, args: &[Arg], at: Span) -> Result<bool> {
        let (text, flag) = match args {
            [text] if text.label.is_none() => (text, None),
            [text, flag] if text.label.is_none() => (text, Some(flag)),
            _ => return Err(err("KS_ARGUMENT", at, text!("Give the text to look for"))),
        };
        let actual = self.expr_for(&text.value, "string")?;
        self.cast(&actual, "string", Some(&text.value))?;
        let Some(flag) = flag else {
            return Ok(false);
        };
        let place = (flag.start, flag.end);
        let key = self.key("fold");
        self.emit(Op::String(key));
        match (&flag.label, &flag.value.kind) {
            (None, E::Name(name)) if name == "ignoreCase" && !self.bound_word(name) => {
                self.emit(Op::Bool(true));
            }
            (Some(label), _) if label == "ignoreCase" => {
                let actual = self.expr_for(&flag.value, "bool")?;
                self.cast(&actual, "bool", Some(&flag.value))?;
            }
            _ => {
                let text = text!("The only option is ignoreCase");
                return Err(err("KS_ARGUMENT", place, text));
            }
        }
        Ok(true)
    }

    /// Emit `field` and its name, and return the field's type.
    fn filter_field(&mut self, record: usize, field: &str, start: usize) -> Result<String> {
        let kind = self.filter_named(record, field, start)?;
        for text in ["field", field] {
            let key = self.key(text);
            self.emit(Op::String(key));
        }
        Ok(kind)
    }

    /// The type of a field that a condition may name.
    fn filter_named(&mut self, record: usize, field: &str, start: usize) -> Result<String> {
        let at = (start, start + field.len());
        let Some(kind) = self.cx.program.rules[record].fields.get(field).cloned() else {
            return Err(err("KS_ENUM", at, text!("Unknown field of this model")));
        };
        if self.cx.is_relation(record, &kind) {
            let text =
                text!("A relation has no value to compare. Compare the field that holds the ID");
            return Err(err("KS_RELATION", at, text));
        }
        // Asking which rows match would tell what the field holds.
        let private = self.cx.private_field(record, field);
        if private.is_some_and(|(module, set)| !set && module != self.module) {
            return Err(private_error(at));
        }
        #[cfg(feature = "lsp")]
        if let Some(types) = &mut self.expression_types {
            let owner = self.cx.declarations[record].name.clone();
            let owner = (self.cx.owner_of(record) == 0).then_some(owner);
            let text = format!("{field}: {}", self.cx.written_kind(&kind));
            types.paths.insert(at, (owner, text));
        }
        Ok(kind)
    }

    fn filter_base(&self, kind: &str) -> &'static str {
        let kind = kind.strip_prefix("hidden ").unwrap_or(kind);
        let base = self.cx.underlying(kind.trim_end_matches('?')).into_owned();
        // Any other base has no operator here.
        let known = [
            "int", "float", "bool", "string", "email", "uuid", "slug", "handle", "ip", "money",
            "duration", "date", "datetime",
        ];
        known
            .iter()
            .find(|name| **name == base)
            .copied()
            .unwrap_or("")
    }

    /// Emit the value on the right, checked against what the field holds.
    fn filter_value(&mut self, kind: &str, op: &str, value: &Expr, at: Span) -> Result<()> {
        let plain = kind.strip_prefix("hidden ").unwrap_or(kind);
        let plain = plain.trim_end_matches('?').to_owned();
        let id = rule_id(&plain);
        let base = self.filter_base(kind);
        let equal = matches!(op, "eq" | "ne");
        if is_hidden(kind) && !equal {
            return Err(err("KS_TYPE", at, HIDDEN));
        }
        // The ID of one of several models is compared whole.
        if base.is_empty() && !(equal && id.is_some_and(|id| self.cx.id_union(id))) {
            let text = text!("A field of this type has no such comparison");
            return Err(err("KS_TYPE", at, text));
        }
        if equal {
            return self.filter_operand(value, &format!("{plain}?"));
        }
        if op == "in" {
            let E::List(items) = &value.kind else {
                return self.filter_operand(value, &format!("{plain}[]"));
            };
            if items.len() > 10000 {
                return Err(err("KS_LIMIT", span(value), "Too many values"));
            }
            for item in items {
                self.filter_operand(item, &plain)?;
            }
            self.emit(Op::List(items.len()));
            return Ok(());
        }
        let listed = id.is_some_and(|id| !self.cx.program.rules[id].variants.is_empty());
        if !matches!(base, "int" | "float" | "string" | "date" | "datetime") || listed {
            let text = text!("Only a number or a text has an order. Use == or in");
            return Err(err("KS_TYPE", at, text));
        }
        // A bound may lie outside what the field's own type allows, as in
        // `.id > 0`, so only the base type counts. An ID keeps its model.
        let actual = self.expr_for(value, base)?;
        if let Some(id) = id {
            self.same_model_id(id, rule_id(&actual), span(value))?;
        }
        self.filter_cast(&actual, base, value)
    }

    fn filter_operand(&mut self, value: &Expr, expected: &str) -> Result<()> {
        let actual = self.expr_for(value, expected)?;
        self.filter_cast(&actual, expected, value)
    }

    /// The check of one value. A `catch` after the call takes its failure.
    fn filter_cast(&mut self, actual: &str, expected: &str, value: &Expr) -> Result<()> {
        let before = self.body.ops.len();
        self.cast(actual, expected, Some(value))?;
        if self.catching && self.body.ops.len() == before + 1 {
            self.catchable(before, expected);
        }
        Ok(())
    }
}
