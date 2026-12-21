// `rule <expression>` lines of a struct. Each one is checked against the
// struct's fields and lowered to the postfix terms `refinement` evaluates.
use super::*;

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
                    for (rule, _) in &self.declarations[source].rules {
                        let kind =
                            self.rule_term(id, rule, &mut checks)
                                .and_then(|kind| match kind {
                                    Kind::Bool => Ok(()),
                                    _ => Err(err("KS_TYPE", span(rule), "A rule is true or false")),
                                });
                        kind.map_err(|e| in_module(declared_by, e))?;
                        checks.push(";".into());
                        if checks.len() > 1024 {
                            return Err(in_declaration(
                                module,
                                index,
                                err("KS_LIMIT", at, "Struct rules are too large"),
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
            .filter_map(|(terms, (_, text))| {
                let mut fields: Vec<&str> = vec![];
                for name in terms.iter().filter_map(|term| term.strip_prefix('.')) {
                    if !fields.contains(&name) {
                        fields.push(name);
                    }
                }
                (!fields.iter().any(|name| hidden(name)))
                    .then(|| json!({"fields": fields, "rule": text}))
            })
            .collect()
    }

    fn rule_term(&self, id: usize, e: &Expr, out: &mut Vec<String>) -> Result<Kind> {
        let at = span(e);
        let mismatch = || err("KS_TYPE", at, "A rule compares values of one type");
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
                _ => return Err(err("KS_SYNTAX", at, "Only a number can be negated")),
            },
            E::Unary(op, value) if op == "not" => {
                if self.rule_term(id, value, out)? != Kind::Bool {
                    return Err(mismatch());
                }
                ("!".into(), Kind::Bool)
            }
            E::Binary(left, op, right) => {
                let left = self.rule_term(id, left, out)?;
                let right = self.rule_term(id, right, out)?;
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
                            "A rule takes comparisons, and, or and not",
                        ));
                    }
                };
                if !fits {
                    return Err(mismatch());
                }
                (term.into(), Kind::Bool)
            }
            E::Call(..) | E::Method(..) | E::Scope(..) => {
                return Err(err("KS_SYNTAX", at, "A rule cannot call a function"));
            }
            _ => {
                return Err(err(
                    "KS_SYNTAX",
                    at,
                    "A rule takes fields, literals, comparisons, and, or and not",
                ));
            }
        };
        out.push(term);
        Ok(kind)
    }

    fn rule_field(&self, id: usize, name: &str, at: Span) -> Result<Kind> {
        let rule = &self.program.rules[id];
        let Some(kind) = rule.fields.get(name) else {
            return Err(err("KS_FIELD", at, "A rule names the struct's own fields"));
        };
        // Passing or failing would tell another file what a private value is.
        if rule.private(name) == Some(true) {
            return Err(err("KS_PRIVATE", at, "A rule cannot read a private field"));
        }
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
                "A rule reads int, float, string, handle, bool and string enum fields",
            )),
        }
    }
}
