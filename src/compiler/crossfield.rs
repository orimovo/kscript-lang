// `rule <expression>` lines of a struct. Each one is checked against the
// struct's fields and lowered to the postfix terms `refinement` evaluates.
use super::*;
use crate::syntax::{StructRule, rules::RuleMatch};
use crate::values::Val;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Int,
    Float,
    Text,
    Bool,
    Null,
}

fn numeric(kind: Kind) -> bool {
    matches!(kind, Kind::Int | Kind::Float)
}

impl Context<'_> {
    /// Every struct keeps its own rules and those of the structs it composes.
    pub(super) fn finish_checks(&mut self, first: usize) -> Result<()> {
        for owner in first..self.modules.len() {
            let module = &self.modules[owner];
            for (index, stmt) in module.stmts.iter().enumerate() {
                let S::Type(decl) = &stmt.kind else { continue };
                if decl.base != "interface" || !decl.params.is_empty() {
                    continue;
                }
                let id = self.type_ids[owner][decl.name.as_str()];
                let at = (stmt.start, stmt.end);
                let traits = self
                    .traits(id, at)
                    .map_err(|e| in_declaration(module, index, e))?;
                let mut checks = vec![];
                for source in traits.into_iter().chain([id]) {
                    let declared_by = &self.modules[self.owner_of(source)];
                    for rule in &self.declarations[source].rules {
                        match rule {
                            StructRule::Check(rule, _, message) => {
                                if let Some(message) = message {
                                    checks.push(format!("${message}"));
                                }
                                self.rule_test(id, rule, &mut checks)
                            }
                            // The declaring struct reports what a line covers.
                            StructRule::Match(rule) => {
                                self.rule_match(id, rule, source == id, &mut checks)
                            }
                        }
                        .map_err(|e| in_module(declared_by, e))?;
                        checks.push(";".into());
                        if checks.len() > 1024 {
                            return Err(in_declaration(
                                module,
                                index,
                                err("KS_LIMIT", at, text!("Struct rules are too large")),
                            ));
                        }
                    }
                }
                self.program.rules[id].checks = checks;
            }
        }
        Ok(())
    }

    /// What `describe` lists: composed structs first, then declaration
    /// order. A rule that reads a `hidden` field is left out, as its literals
    /// could say what the field may hold.
    pub(super) fn cross_field_rules(&self, id: usize) -> Vec<Value> {
        let rule = &self.program.rules[id];
        let hidden = |name: &str| {
            rule.fields.get(name).is_some_and(|kind| {
                is_hidden(kind) || rule_id(kind).is_some_and(|id| self.program.rules[id].hidden)
            })
        };
        // These traits already resolved in `finish_checks`.
        let traits = self.traits(id, (0, 0)).unwrap_or_default();
        let sources = traits
            .into_iter()
            .chain([id])
            .flat_map(|source| &self.declarations[source].rules);
        rule.checks
            .split(|term| term == ";")
            .zip(sources)
            .filter_map(|(terms, source)| {
                let mut fields: Vec<&str> = vec![];
                for term in terms {
                    // Requiring a hidden field says nothing about its value.
                    let name = match term.split_at(1) {
                        (".", name) if hidden(name) => return None,
                        ("." | "*", name) => name,
                        _ => continue,
                    };
                    if !fields.contains(&name) {
                        fields.push(name);
                    }
                }
                let rule = match source {
                    StructRule::Check(_, text, message) => {
                        let mut out = json!({"fields": fields, "rule": text});
                        if let Some(message) = message {
                            out["message"] = json!(message);
                        }
                        return Some(out);
                    }
                    StructRule::Match(rule) => rule,
                };
                let names = |list: &[(String, Span)]| -> Vec<String> {
                    list.iter().map(|(name, _)| name.clone()).collect()
                };
                let lines: Vec<Value> = rule
                    .lines
                    .iter()
                    .map(|line| {
                        let mut out = match &line.test {
                            Some((_, text)) => json!({"where": text}),
                            None => json!({"any": true}),
                        };
                        match &line.requires {
                            Some(list) => out["requires"] = json!(names(list)),
                            None => out["refuse"] = json!(true),
                        }
                        out
                    })
                    .collect();
                Some(json!({"fields": fields, "match": names(&rule.fields), "lines": lines}))
            })
            .collect()
    }

    fn rule_test(&self, id: usize, rule: &Expr, out: &mut Vec<String>) -> Result<()> {
        match self.rule_term(id, rule, out)? {
            Kind::Bool => Ok(()),
            _ => Err(err("KS_TYPE", span(rule), text!("A rule is true or false"))),
        }
    }

    /// Lower a `rule match` line by line, then check that its lines cover
    /// every combination of the tested fields and that each can apply.
    fn rule_match(
        &self,
        id: usize,
        rule: &RuleMatch,
        cover: bool,
        out: &mut Vec<String>,
    ) -> Result<()> {
        let mut domains = vec![];
        for (name, at) in &rule.fields {
            let kind = self.rule_field(id, name, *at)?;
            if kind == Kind::Float {
                return Err(err(
                    "KS_TYPE",
                    *at,
                    text!("A rule match cannot test a float"),
                ));
            }
            domains.push(Domain::new(self, id, name, kind));
        }
        for (index, line) in rule.lines.iter().enumerate() {
            if index > 0 {
                out.push(",".into());
            }
            if let Some((test, _)) = &line.test {
                self.line_tests(id, test, index, &mut domains)?;
                self.rule_test(id, test, out)?;
                out.push("?".into());
            }
            let Some(requires) = &line.requires else {
                out.push("-".into());
                continue;
            };
            out.push("+".into());
            for (name, at) in requires {
                self.may_be_absent(id, name, *at)?;
                out.push(format!("*{name}"));
            }
        }
        // The caller refuses an oversized rule.
        if !cover || out.len() > 1024 {
            return Ok(());
        }
        coverage(rule, &domains)
    }

    /// The tests of one line, joined by `and`, each on a listed field.
    fn line_tests(&self, id: usize, e: &Expr, line: usize, domains: &mut [Domain]) -> Result<()> {
        let shape = || {
            err(
                "KS_SYNTAX",
                span(e),
                text!("A line joins ==, !=, in and not in tests on listed fields with and"),
            )
        };
        let (field, op, value, positive) = match &e.kind {
            E::Binary(a, op, b) if op == "and" => {
                self.line_tests(id, a, line, domains)?;
                return self.line_tests(id, b, line, domains);
            }
            E::Binary(field, op, value) => (field, op.as_str(), value, op != "!="),
            E::Unary(not, inner) if not == "not" => match &inner.kind {
                E::Binary(field, op, value) if op == "in" => (field, "in", value, false),
                _ => return Err(shape()),
            },
            _ => return Err(shape()),
        };
        let E::Name(name) = &field.kind else {
            return Err(shape());
        };
        let constants = match (&value.kind, op) {
            (E::List(items), "in") => items.iter().collect(),
            (_, "==" | "!=") => vec![&**value],
            _ => return Err(shape()),
        };
        let Some(domain) = domains.iter_mut().find(|d| d.name == *name) else {
            return Err(err(
                "KS_FIELD",
                span(field),
                text!("List this field after rule match to test it"),
            ));
        };
        let mut values = vec![];
        for item in constants {
            let Some(value) = constant(item) else {
                return Err(shape());
            };
            values.push(self.can_hold(id, name, item, value)?);
        }
        domain.tests.push((line, positive, values));
        Ok(())
    }

    fn may_be_absent(&self, id: usize, name: &str, at: Span) -> Result<()> {
        let kind = self.public_field(id, name, at)?;
        let optional = &self.program.rules[id].optional;
        if kind.ends_with('?') || optional.contains(name) || kind == "any" {
            return Ok(());
        }
        Err(err(
            "KS_TYPE",
            at,
            text!("This field is always given. Declare it optional to require it here"),
        ))
    }

    fn rule_term(&self, id: usize, e: &Expr, out: &mut Vec<String>) -> Result<Kind> {
        let at = span(e);
        let mismatch = || err("KS_TYPE", at, text!("A rule compares values of one type"));
        let (term, kind) = match &e.kind {
            E::Name(name) => (format!(".{name}"), self.rule_field(id, name, at)?),
            E::Int(n) => (format!("#{n}"), Kind::Int),
            E::Float(n) => (format!("%{n}"), Kind::Float),
            E::Str(text) => (format!("'{text}"), Kind::Text),
            E::Handle(text) => (format!("'{text}"), Kind::Text),
            E::Bool(true) => ("+".into(), Kind::Bool),
            E::Bool(false) => ("-".into(), Kind::Bool),
            E::Null => ("0".into(), Kind::Null),
            E::Unary(op, value) if op == "-" => match value.kind {
                E::Int(n) => (format!("#-{n}"), Kind::Int),
                E::Float(n) => (format!("%-{n}"), Kind::Float),
                _ => return Err(err("KS_SYNTAX", at, text!("Only a number can be negated"))),
            },
            E::Unary(op, value) if op == "not" => {
                if self.rule_term(id, value, out)? != Kind::Bool {
                    return Err(mismatch());
                }
                ("!".into(), Kind::Bool)
            }
            E::Binary(left, op, right) if op == "in" => {
                let (E::Name(_), E::List(items)) = (&left.kind, &right.kind) else {
                    return Err(err(
                        "KS_SYNTAX",
                        at,
                        text!("A rule tests a field in a written list"),
                    ));
                };
                if items.is_empty() {
                    return Err(err(
                        "KS_SYNTAX",
                        span(right),
                        text!("List at least one value"),
                    ));
                }
                for (index, item) in items.iter().enumerate() {
                    if constant(item).is_none() {
                        return Err(err("KS_SYNTAX", span(item), text!("A rule lists literals")));
                    }
                    self.equality(id, left, item)?;
                    let left = self.rule_term(id, left, out)?;
                    let item = self.rule_term(id, item, out)?;
                    if left != item && !(numeric(left) && numeric(item)) && item != Kind::Null {
                        return Err(mismatch());
                    }
                    out.push("==".into());
                    if index > 0 {
                        out.push("|".into());
                    }
                }
                return Ok(Kind::Bool);
            }
            E::Binary(first, op, second) => {
                let left = self.rule_term(id, first, out)?;
                let right = self.rule_term(id, second, out)?;
                let alike = left == right || numeric(left) && numeric(right);
                let (term, fits) = match op.as_str() {
                    "and" => ("&", left == Kind::Bool && right == Kind::Bool),
                    "or" => ("|", left == Kind::Bool && right == Kind::Bool),
                    "==" | "!=" => (
                        op.as_str(),
                        alike || left == Kind::Null || right == Kind::Null,
                    ),
                    "<" | ">" | "<=" | ">=" => (op.as_str(), alike && left != Kind::Bool),
                    _ => {
                        return Err(err(
                            "KS_SYNTAX",
                            at,
                            text!("A rule takes comparisons, in, and, or and not"),
                        ));
                    }
                };
                if !fits {
                    return Err(mismatch());
                }
                if matches!(op.as_str(), "==" | "!=") {
                    self.equality(id, first, second)?;
                    self.equality(id, second, first)?;
                }
                (term.into(), Kind::Bool)
            }
            E::Call(..) | E::Method(..) | E::Scope(..) => {
                return Err(err("KS_SYNTAX", at, text!("A rule cannot call a function")));
            }
            _ => {
                return Err(err(
                    "KS_SYNTAX",
                    at,
                    text!("A rule takes fields, literals, comparisons, and, or and not"),
                ));
            }
        };
        out.push(term);
        Ok(kind)
    }

    /// `field == literal`: refuse a literal the field can never hold.
    fn equality(&self, id: usize, field: &Expr, literal: &Expr) -> Result<()> {
        if let E::Name(name) = &field.kind
            && let Some(value) = constant(literal)
        {
            self.can_hold(id, name, literal, value)?;
        }
        Ok(())
    }

    /// `value` as the field would hold it. A test against anything the field's
    /// own check changes or refuses never succeeds, so a `refuse` would be
    /// silently lost. A literal of another type is `rule_term`'s to report.
    fn can_hold(&self, id: usize, name: &str, at: &Expr, value: Val) -> Result<Val> {
        let ty = self.public_field(id, name, span(at))?;
        let ty = ty.strip_prefix("hidden ").unwrap_or(ty);
        match (self.rule_field(id, name, span(at))?, &value) {
            (Kind::Int, Val::Float(_)) => {
                return Err(err(
                    "KS_TYPE",
                    span(at),
                    text!("An int field is compared with a whole number"),
                ));
            }
            (Kind::Int, Val::Int(_)) | (Kind::Text, Val::Str(_)) => {}
            _ => return Ok(value),
        }
        // What a check decides is not known while building.
        if self.kind_runs_code(ty) {
            return Ok(value);
        }
        let held = crate::refinement::Rule::kind(ty, value.clone(), &self.program.rules, 0, false);
        match held.map(Val::reveal) {
            // A handle compares normalised, so keep it that way.
            Ok(held) if held.clone().binary("==", value) == Ok(Val::Bool(true)) => Ok(held),
            Err(code) if code == "KS_ENUM" => {
                Err(err("KS_ENUM", span(at), text!("Unknown enum member")))
            }
            _ => Err(err(
                "KS_REFINEMENT",
                span(at),
                text!("This field never holds this value, so the test cannot succeed"),
            )),
        }
    }

    fn public_field(&self, id: usize, name: &str, at: Span) -> Result<&str> {
        let rule = &self.program.rules[id];
        let Some(kind) = rule.fields.get(name) else {
            return Err(err(
                "KS_FIELD",
                at,
                text!("A rule names the struct's own fields"),
            ));
        };
        // Passing or failing would tell another file what a private value is.
        if rule.private(name) == Some(true) {
            return Err(err(
                "KS_PRIVATE",
                at,
                text!("A rule cannot read a private field"),
            ));
        }
        Ok(kind)
    }

    fn rule_field(&self, id: usize, name: &str, at: Span) -> Result<Kind> {
        let kind = self.public_field(id, name, at)?;
        let kind = kind.strip_prefix("hidden ").unwrap_or(kind);
        let kind = kind.trim_end_matches('?');
        let base = match rule_id(kind) {
            Some(id) if self.declarations.get(id).is_some_and(|d| d.sealed) => "",
            Some(id) => self.program.rules[id].base,
            None => kind,
        };
        match base {
            "int" => Ok(Kind::Int),
            "float" => Ok(Kind::Float),
            "string" | "handle" => Ok(Kind::Text),
            "bool" => Ok(Kind::Bool),
            _ => Err(err(
                "KS_TYPE",
                at,
                text!("A rule reads int, float, string, handle, bool and string enum fields"),
            )),
        }
    }
}

/// The value of a literal a rule may compare with.
fn constant(e: &Expr) -> Option<Val> {
    Some(match &e.kind {
        E::Int(n) => Val::Int(*n),
        E::Float(n) => Val::Float(*n),
        E::Str(text) | E::Handle(text) => Val::Str(text.as_str().into()),
        E::Bool(value) => Val::Bool(*value),
        E::Null => Val::Null,
        E::Unary(op, value) if op == "-" => match value.kind {
            E::Int(n) => Val::Int(n.checked_neg()?),
            E::Float(n) => Val::Float(-n),
            _ => return None,
        },
        _ => return None,
    })
}

/// What one field of a `rule match` can hold and what each line asks of it.
struct Domain {
    name: String,
    /// The members of an enum.
    members: Option<Vec<String>>,
    flag: bool,
    nullable: bool,
    /// The line, whether the value must be listed, and the listed values.
    tests: Vec<(usize, bool, Vec<Val>)>,
}

impl Domain {
    fn new(cx: &Context<'_>, id: usize, name: &str, kind: Kind) -> Self {
        let rule = &cx.program.rules[id];
        let ty = rule.fields.get(name).map_or("", String::as_str);
        let base = ty.strip_prefix("hidden ").unwrap_or(ty);
        let members = rule_id(base.trim_end_matches('?'))
            .map(|id| cx.program.rules[id].variants.clone())
            .filter(|members| !members.is_empty());
        Self {
            name: name.to_owned(),
            members,
            flag: kind == Kind::Bool,
            nullable: ty.ends_with('?') || rule.optional.contains(name),
            tests: vec![],
        }
    }

    /// The values that matter, grouped by the lines that take them (a bit per
    /// line). `None` stands for every value of an open type no line lists.
    fn classes(&self, lines: usize) -> Vec<(Option<Val>, u64)> {
        let mut values: Vec<Option<Val>> = match &self.members {
            Some(members) => members
                .iter()
                .map(|m| Some(Val::Str(m.as_str().into())))
                .collect(),
            None if self.flag => vec![Some(Val::Bool(true)), Some(Val::Bool(false))],
            None => {
                let listed = self.tests.iter().flat_map(|(_, _, values)| values);
                [None]
                    .into_iter()
                    .chain(listed.filter(|v| **v != Val::Null).cloned().map(Some))
                    .collect()
            }
        };
        if self.nullable {
            values.push(Some(Val::Null));
        }
        let mut classes: Vec<(Option<Val>, u64)> = vec![];
        for value in values {
            let mut mask = (1u64 << lines) - 1;
            for (line, positive, listed) in &self.tests {
                // The comparison the check itself makes at run time.
                let found = value.as_ref().is_some_and(|value| {
                    listed
                        .iter()
                        .any(|v| value.clone().binary("==", v.clone()) == Ok(Val::Bool(true)))
                });
                if found != *positive {
                    mask &= !(1 << line);
                }
            }
            if !classes.iter().any(|(_, seen)| *seen == mask) {
                classes.push((value, mask));
            }
        }
        classes
    }

    /// `value` as the test a line would write for it.
    fn test(&self, value: &Option<Val>) -> String {
        let Some(value) = value else {
            let mut listed: Vec<String> = vec![];
            for value in self.tests.iter().flat_map(|(_, _, values)| values) {
                let text = literal(value);
                if *value != Val::Null && !listed.contains(&text) {
                    listed.push(text);
                }
            }
            return format!("{} not in [{}]", self.name, listed.join(", "));
        };
        format!("{} == {}", self.name, literal(value))
    }
}

fn literal(value: &Val) -> String {
    match value {
        Val::Str(text) | Val::Handle(text) => json!(&**text)
            .to_string()
            .replace('{', "\\{")
            .replace('}', "\\}"),
        Val::Int(n) => n.to_string(),
        Val::Bool(value) => value.to_string(),
        _ => "null".into(),
    }
}

/// Work allowed for one rule. Coverage can take exponential time, and a
/// source file is not trusted.
const STEPS: usize = 20_000;

/// A combination that reaches past every line in `live`, as the class index
/// chosen for each field so far, or `None` when the lines take them all.
fn uncovered(
    fields: &[Vec<(Option<Val>, u64)>],
    live: u64,
    only: u64,
    seen: &mut HashSet<(usize, u64)>,
    steps: &mut usize,
) -> std::result::Result<Option<Vec<usize>>, ()> {
    // `only` limits the search to the values one line takes.
    if live == 0
        && fields
            .iter()
            .all(|classes| classes.iter().any(|(_, mask)| mask & only == only))
    {
        return Ok(Some(vec![]));
    }
    let Some((classes, rest)) = fields.split_first() else {
        return Ok(None);
    };
    if !seen.insert((fields.len(), live)) {
        return Ok(None);
    }
    for (index, (_, mask)) in classes.iter().enumerate() {
        *steps += 1;
        if *steps > STEPS {
            return Err(());
        }
        if mask & only != only {
            continue;
        }
        if let Some(mut found) = uncovered(rest, live & mask, only, seen, steps)? {
            found.insert(0, index);
            return Ok(Some(found));
        }
    }
    Ok(None)
}

fn coverage(rule: &RuleMatch, domains: &[Domain]) -> Result<()> {
    let count = rule.lines.len();
    let classes: Vec<_> = domains.iter().map(|d| d.classes(count)).collect();
    let mut steps = 0;
    let mut search = |live, only| {
        uncovered(&classes, live, only, &mut HashSet::new(), &mut steps).map_err(|()| {
            err(
                "KS_LIMIT",
                (rule.start, rule.end),
                text!("This rule match has too many combinations to check"),
            )
        })
    };
    for (index, line) in rule.lines.iter().enumerate() {
        let own = 1u64 << index;
        if search(own - 1, own)?.is_none() {
            return Err(err(
                "KS_UNREACHABLE",
                (line.start, line.end),
                text!("Earlier lines take every value of this one"),
            ));
        }
    }
    let Some(case) = search((1 << count) - 1, 0)? else {
        return Ok(());
    };
    let mut case: Vec<_> = domains
        .iter()
        .zip(&classes)
        .zip(case)
        .map(|((domain, classes), index)| (domain, &classes[index]))
        .collect();
    // Leave out each field the others already keep from every line.
    let mut at = 0;
    while at < case.len() {
        let others = case.iter().enumerate().filter(|(i, _)| *i != at);
        if others.fold((1u64 << count) - 1, |all, (_, (_, class))| all & class.1) == 0 {
            case.remove(at);
        } else {
            at += 1;
        }
    }
    let open = case.iter().any(|(_, class)| class.0.is_none());
    let tests: Vec<_> = case.iter().map(|(d, class)| d.test(&class.0)).collect();
    let case = tests.join(" and ");
    let arm = match open {
        true => "any".to_owned(),
        false => format!("where {case}"),
    };
    let mut error = err(
        "KS_MATCH",
        (rule.end.saturating_sub(1), rule.end),
        text!("Add a line for every combination, or an `any` line"),
    );
    error["missing"] = json!([case]);
    error["arms"] = json!([arm]);
    error["result"] = json!("refuse");
    Err(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Terms a compiler never writes, as a forged image could hold them.
    #[test]
    fn forged_rule_match_terms_fail_the_check() {
        let passes = |terms: &[&str]| {
            let mut rule = super::super::instances::placeholder();
            rule.fields = BTreeMap::from([("a".into(), "int".into()), ("b".into(), "int?".into())]);
            rule.checks = terms.iter().map(|t| t.to_string()).collect();
            let items =
                crate::values::Entries::from([("a".into(), Val::Int(1)), ("b".into(), Val::Null)]);
            let input = Val::Map(crate::gc::Shared::new(items));
            crate::refinement::refine(&[rule], 0, input, false, false).is_ok()
        };
        assert!(passes(&[".a", "#1", "==", "?", "+", ",", "-", ";"]));
        for terms in [
            &["?", ";"][..],
            &[",", ";"],
            &["*a", ";"],
            &["?", "+", ";"],
            &["+", "*b", ";"],
            &["+", "*gone", ";"],
            // No line applies.
            &["-", "?", "+", ";"],
            &["-", "?", "+", ",", "-", "?", "+", ";"],
            // A test that is not a bool chooses nothing.
            &[".a", "?", "+", ";"],
            &["?", "?", ",", ",", "+", ";"],
        ] {
            assert!(!passes(terms), "{terms:?}");
        }
    }
}
