//! F11 query SQL on hover. A query library declares each verb's clause as a
//! string constant, `export const whereSql: string = 'WHERE {match}'`. The
//! editor fills it from the call's syntax only. It never runs library code and
//! accepts only a closed template grammar. Values print as `?`. Only
//! identifier-shaped words (column names) from the user's own call are shown.
use crate::syntax::{E, Expr, IMPLICIT, S};

/// Templates longer than this, or containing other characters, are ignored.
const MAX_TEMPLATE: usize = 256;
/// A longer chain shows no SQL rather than doing unbounded work.
pub(super) const MAX_LINKS: usize = 48;
const MAX_ITEMS: usize = 32;
/// Rendered SQL never exceeds this many bytes, so one hover stays small.
const MAX_SQL: usize = 4096;
const MAX_WORD: usize = 64;
const UNKNOWN: &str = "…";

/// What the editor knows about an argument without evaluating it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Shape {
    /// An unbound bare word or a `.field` shorthand.
    Word(String),
    /// A string literal. Shown only when it is identifier-shaped.
    Text(String),
    True,
    Null,
    List,
    /// A map literal's keys with their shapes.
    Map(Vec<(String, Shape)>),
    /// Any other value. Always shown as `?`.
    Value,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Arg {
    pub label: Option<String>,
    pub shape: Shape,
}

/// The shape of `e`. `bound` says whether a bare name is a visible binding.
pub(super) fn shape(e: &Expr, bound: &dyn Fn(&str) -> bool) -> Shape {
    match &e.kind {
        E::Name(n) if !bound(n) => Shape::Word(n.clone()),
        E::Fn(f) => match (&f.params[..], &f.body[..]) {
            ([p], [stmt]) if p.name == IMPLICIT => match &stmt.kind {
                S::Return(Some(Expr {
                    kind: E::Property(target, field, false, _),
                    ..
                })) if matches!(&target.kind, E::Name(n) if n == IMPLICIT) => {
                    Shape::Word(field.clone())
                }
                _ => Shape::Value,
            },
            _ => Shape::Value,
        },
        E::Str(s) => Shape::Text(s.clone()),
        E::Bool(true) => Shape::True,
        E::Null => Shape::Null,
        E::List(_) => Shape::List,
        E::Map(items, _) if items.len() <= MAX_ITEMS => Shape::Map(
            items
                .iter()
                .map(|(k, v)| (k.clone(), shape(v, bound)))
                .collect(),
        ),
        _ => Shape::Value,
    }
}

fn word(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_WORD
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !s.as_bytes()[0].is_ascii_digit()
}

/// Template text outside placeholders. Excludes quotes, backticks, control
/// and bidirectional characters, so a library cannot forge editor markup.
fn plain(s: &str) -> bool {
    s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b" _,.*()=<>!?".contains(&b))
}

/// The SQL clauses of one chain, filled link by link from the root.
#[derive(Default, Debug, PartialEq)]
pub(super) struct Clauses {
    select: Option<String>,
    from: Option<String>,
    filters: Vec<String>,
    order: Vec<String>,
    limit: Option<String>,
    offset: Option<String>,
}

impl Clauses {
    /// Apply one verb. `params` are its declared parameter names after
    /// `self`. A template outside the grammar changes nothing.
    pub fn apply(&mut self, template: &str, params: &[String], args: &[Arg]) {
        let Some(body) = fill(template, params, args) else {
            return;
        };
        let mut body = body.split_whitespace().collect::<Vec<_>>().join(" ");
        if body.len() > MAX_SQL {
            body.truncate(body.floor_char_boundary(MAX_SQL));
            body.push_str(UNKNOWN);
        }
        for (keyword, slot) in [
            ("SELECT ", 0),
            ("FROM ", 1),
            ("WHERE ", 2),
            ("ORDER BY ", 3),
            ("LIMIT ", 4),
            ("OFFSET ", 5),
        ] {
            if let Some(rest) = body.strip_prefix(keyword) {
                let rest = rest.to_owned();
                match slot {
                    0 => self.select = Some(rest),
                    1 => self.from = Some(rest),
                    2 if self.filters.len() < MAX_ITEMS => self.filters.push(rest),
                    3 if self.order.len() < MAX_ITEMS => self.order.push(rest),
                    4 => self.limit = Some(rest),
                    5 => self.offset = Some(rest),
                    _ => {}
                }
                return;
            }
        }
    }

    /// One line per clause, or nothing when no verb named a table.
    pub fn lines(&self) -> Option<Vec<String>> {
        let from = self.from.as_ref()?;
        let mut lines = vec![format!(
            "SELECT {} FROM {from}",
            self.select.as_deref().unwrap_or("*")
        )];
        if !self.filters.is_empty() {
            let bracket = self.filters.len() > 1;
            let parts: Vec<_> = self
                .filters
                .iter()
                .map(|f| {
                    if bracket && f.contains(" OR ") {
                        format!("({f})")
                    } else {
                        f.clone()
                    }
                })
                .collect();
            lines.push(format!("WHERE {}", parts.join(" AND ")));
        }
        if !self.order.is_empty() {
            lines.push(format!("ORDER BY {}", self.order.join(", ")));
        }
        match (&self.limit, &self.offset) {
            (Some(l), Some(o)) => lines.push(format!("LIMIT {l} OFFSET {o}")),
            (Some(l), None) => lines.push(format!("LIMIT {l}")),
            (None, Some(o)) => lines.push(format!("OFFSET {o}")),
            (None, None) => {}
        }
        let mut size = 0;
        lines.retain(|l| {
            size += l.len();
            size <= 4 * MAX_SQL
        });
        Some(lines)
    }
}

/// The literal value of `export const <name>: string = "..."` in `source`,
/// read without evaluating anything.
pub(super) fn template(source: &str) -> Option<String> {
    if source.len() > MAX_TEMPLATE * 2 {
        return None;
    }
    match &crate::syntax::parse(source).ok()?.first()?.kind {
        S::Constant {
            value: Expr {
                kind: E::Str(text), ..
            },
            ..
        } => Some(text.clone()),
        _ => None,
    }
}

fn fill(template: &str, params: &[String], args: &[Arg]) -> Option<String> {
    if template.len() > MAX_TEMPLATE {
        return None;
    }
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let text = &rest[..open];
        if !plain(text) {
            return None;
        }
        out.push_str(text);
        let close = rest[open..].find('}')? + open;
        out.push_str(&placeholder(&rest[open + 1..close], params, args));
        rest = &rest[close + 1..];
    }
    plain(rest).then(|| out + rest)
}

fn placeholder(inner: &str, params: &[String], args: &[Arg]) -> String {
    if inner == "match" {
        return matched(params, args);
    }
    if let Some((name, text)) = inner.split_once('?') {
        if !word(name) || !plain(text) {
            return UNKNOWN.into();
        }
        let set = args.iter().any(|a| match &a.label {
            Some(l) => l == name && a.shape == Shape::True,
            None => a.shape == Shape::Word(name.into()),
        });
        return if set { text.into() } else { String::new() };
    }
    if !word(inner) || !params.iter().any(|p| p == inner) {
        return UNKNOWN.into();
    }
    match argument(inner, params, args) {
        Some(Shape::Word(w) | Shape::Text(w)) if word(&w) => w,
        Some(Shape::Null) => "NULL".into(),
        Some(_) => "?".into(),
        None => UNKNOWN.into(),
    }
}

/// The argument bound to `name`: by label, else by position among the
/// unlabelled arguments that are not bare flags.
fn argument(name: &str, params: &[String], args: &[Arg]) -> Option<Shape> {
    if let Some(a) = args.iter().find(|a| a.label.as_deref() == Some(name)) {
        return Some(a.shape.clone());
    }
    let index = params.iter().position(|p| p == name)?;
    args.iter()
        .filter(|a| a.label.is_none() && !matches!(&a.shape, Shape::Word(w) if params.contains(w)))
        .nth(index)
        .map(|a| a.shape.clone())
}

/// `{match}`: named arguments that are not declared parameters, or the
/// entries of a map literal, as equality conditions.
fn matched(params: &[String], args: &[Arg]) -> String {
    let mut pairs: Vec<(&str, &Shape)> = vec![];
    for a in args {
        match (&a.label, &a.shape) {
            (Some(l), s) if !params.contains(l) => pairs.push((l, s)),
            (None, Shape::Map(items)) => pairs.extend(items.iter().map(|(k, s)| (k.as_str(), s))),
            _ => {}
        }
    }
    let parts: Vec<_> = pairs
        .iter()
        .take(MAX_ITEMS)
        .map(|(column, s)| {
            if !word(column) {
                return UNKNOWN.into();
            }
            match s {
                Shape::Null => format!("{column} IS NULL"),
                Shape::List => format!("{column} IN ({UNKNOWN})"),
                _ => format!("{column} = ?"),
            }
        })
        .collect();
    if parts.is_empty() {
        UNKNOWN.into()
    } else {
        parts.join(" AND ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arg(label: Option<&str>, shape: Shape) -> Arg {
        Arg {
            label: label.map(Into::into),
            shape,
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).into()).collect()
    }

    #[test]
    fn a_chain_fills_clauses_in_sql_order() {
        let mut q = Clauses::default();
        q.apply(
            "FROM {name}",
            &names(&["name"]),
            &[arg(None, Shape::Text("books".into()))],
        );
        q.apply(
            "WHERE {match}",
            &names(&["match"]),
            &[
                arg(Some("owner"), Shape::Value),
                arg(Some("archived"), Shape::Null),
                arg(Some("tag"), Shape::List),
            ],
        );
        q.apply(
            "ORDER BY {column} {descending?DESC}",
            &names(&["column", "descending"]),
            &[
                arg(None, Shape::Word("id".into())),
                arg(None, Shape::Word("descending".into())),
            ],
        );
        q.apply(
            "LIMIT {count}",
            &names(&["count"]),
            &[arg(None, Shape::Value)],
        );
        q.apply("SELECT COUNT(*)", &[], &[]);
        assert_eq!(
            q.lines().unwrap(),
            [
                "SELECT COUNT(*) FROM books",
                "WHERE owner = ? AND archived IS NULL AND tag IN (…)",
                "ORDER BY id DESC",
                "LIMIT ?"
            ]
        );
    }

    #[test]
    fn values_never_appear_and_a_map_literal_is_a_match() {
        let mut q = Clauses::default();
        q.apply("FROM t", &[], &[]);
        q.apply(
            "WHERE {match}",
            &names(&["match"]),
            &[arg(
                None,
                Shape::Map(vec![("owner".into(), Shape::Text("alice".into()))]),
            )],
        );
        q.apply(
            "ORDER BY {column}",
            &names(&["column"]),
            &[arg(None, Shape::Text("x; DROP TABLE t".into()))],
        );
        assert_eq!(
            q.lines().unwrap(),
            ["SELECT * FROM t", "WHERE owner = ?", "ORDER BY ?"]
        );
    }

    #[test]
    fn templates_outside_the_grammar_are_inert() {
        let long = format!("WHERE {}", "a".repeat(MAX_TEMPLATE));
        for bad in [
            "WHERE `x`",
            "WHERE 'x'",
            "WHERE \u{202e}x",
            "WHERE x\n```",
            "WHERE {match",
            long.as_str(),
        ] {
            let mut q = Clauses::default();
            q.apply("FROM t", &[], &[]);
            q.apply(bad, &names(&["match"]), &[]);
            assert_eq!(q.lines().unwrap(), ["SELECT * FROM t"], "{bad:?}");
        }
        let mut q = Clauses::default();
        q.apply("FROM t", &[], &[]);
        q.apply("WHERE {secret} AND {x?`}", &[], &[]);
        assert_eq!(q.lines().unwrap(), ["SELECT * FROM t", "WHERE … AND …"]);
    }

    #[test]
    fn output_is_bounded() {
        let mut q = Clauses::default();
        q.apply("FROM t", &[], &[]);
        let keys: Vec<_> = (0..MAX_ITEMS)
            .map(|i| (format!("column_{i:0>50}"), Shape::Value))
            .collect();
        let template = "WHERE {match}";
        for _ in 0..64 {
            q.apply(
                template,
                &names(&["match"]),
                &[arg(None, Shape::Map(keys.clone()))],
            );
        }
        let total: usize = q.lines().unwrap().iter().map(String::len).sum();
        assert!(total <= 8 * MAX_SQL, "{total}");
    }

    #[test]
    fn no_table_means_no_sql_and_constants_are_read_as_literals() {
        let mut q = Clauses::default();
        q.apply("WHERE {match}", &[], &[arg(Some("a"), Shape::Value)]);
        assert_eq!(q.lines(), None);
        assert_eq!(
            template("export const whereSql: string = 'WHERE {match}'"),
            Some("WHERE {match}".into())
        );
        assert_eq!(template("export const whereSql: int = 3"), None);
        assert_eq!(template("export fn whereSql(): string => \"x\""), None);
    }
}
