//! Regular expressions in the source: the literal, the groups that it names,
//! and the text methods that take one.
use super::*;
use crate::regex::{Fault, Regex};
use crate::syntax::{path_pattern, pattern_parts};
use std::fmt::Write;

/// What the program knows of all patterns with the same groups.
pub(super) struct Shape {
    /// Each name in the order of the pattern, and whether every match has it.
    names: Vec<(String, bool)>,
    /// How many groups there are, with and without a name.
    count: usize,
    pattern: usize,
    found: usize,
    groups: usize,
}

/// The text of a pattern literal. A path such as `/cat/` that no route takes
/// is one too.
pub(super) fn pattern_text(e: &Expr) -> Option<&str> {
    match &e.kind {
        E::Regex(text) => Some(text),
        E::Route(path, segments) if segments.is_empty() && path_pattern(path) => Some(path),
        _ => None,
    }
}

/// What to say about a pattern that has a fault. The words are in
/// `regex.tsv`, where some signs stand for parts of the pattern.
fn words(pattern: &str, flags: &str, fault: &Fault) -> String {
    let (start, middle, end) = (fault.start, fault.middle, fault.end);
    #[inline(never)]
    fn cut(text: &str, start: usize, end: usize) -> &str {
        text.get(start..end).unwrap_or_default()
    }
    let text = [pattern, "/", flags].concat();
    let part = |start, end| cut(&text, start, end);
    let mut out = String::new();
    for c in crate::codes::pattern_fault(fault.say as usize).chars() {
        out.push_str(match c {
            '~' => part(start, end),
            // The character behind the backslash.
            '@' => {
                let mut rest = part(start + 1, end).chars();
                let from = rest.as_str();
                rest.next();
                from.strip_suffix(rest.as_str()).unwrap_or_default()
            }
            // Before the middle, and behind it. The same between braces.
            '&' => part(start, middle),
            '%' => part(middle + 1, end),
            '!' => part(start + 1, middle),
            '=' => part(middle + 1, end - 1),
            // Before the fault, and behind it up to a bracket.
            '#' => part(0, start),
            ';' => {
                let rest = part(end, pattern.len());
                rest.split([')', '(']).next().unwrap_or_default()
            }
            _ => {
                out.push(c);
                continue;
            }
        });
    }
    out
}

/// The error of a pattern whose first character is at byte `start`, or that
/// has only one place.
pub(super) fn wrong(pattern: &str, flags: &str, fault: &Fault, at: Span, exact: bool) -> Value {
    let place = match exact {
        true => (at.0 + 1 + fault.start, at.0 + 1 + fault.end),
        false => at,
    };
    err("KS_REGEX", place, &words(pattern, flags, fault))
}

/// The compiled literal that starts at byte `start`.
pub(super) fn compiled(text: &str, start: usize) -> Result<Regex> {
    let (pattern, flags) = pattern_parts(text).unwrap_or((text, ""));
    Regex::new(pattern, flags).map_err(|fault| wrong(pattern, flags, &fault, (start, start), true))
}

/// What is wrong with text in the source that a `regex` is made of.
pub(super) fn text_fault(e: &Expr) -> Option<Value> {
    let E::Str(text) = &e.kind else {
        return None;
    };
    Some(if pattern_parts(text).is_none() {
        let shown = Regex::new(text, "").map_or("[a-z]+".into(), |re| re.pattern);
        let message = format!("Write a pattern between slashes: /{shown}/");
        err("KS_REGEX", span(e), &message)
    } else {
        // Each character has its place unless the text has an escape.
        let mut fault = compiled(text, e.start + 1).err()?;
        if e.end - e.start != text.len() + 2 {
            fault["start"] = json!(e.start);
            fault["end"] = json!(e.end);
        }
        fault
    })
}

/// `$1` and `${name}` of a replacement as the code to write, if a group of
/// the pattern has that number or name.
fn placeholder(text: &str, shape: &Shape) -> Option<String> {
    let mut out = String::new();
    let mut rest = text;
    let mut found = false;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let number = rest[..digits].parse::<usize>().ok();
        // `$1.50` is a price.
        let price = rest[digits..].strip_prefix('.');
        let price = price.is_some_and(|cents| cents.starts_with(|c: char| c.is_ascii_digit()));
        let name = [('{', '}'), ('<', '>')].iter().find_map(|&(open, close)| {
            let (name, _) = rest.strip_prefix(open)?.split_once(close)?;
            shape.names.iter().any(|(n, _)| n == name).then_some(name)
        });
        if let Some(number) = number.filter(|n| *n <= shape.count && !price) {
            let _ = write!(out, "{{m.captures[{number}]}}");
            rest = &rest[digits..];
            found = true;
        } else if let Some(name) = name {
            let _ = write!(out, "{{m.groups.{name}}}");
            rest = &rest[name.len() + 2..];
            found = true;
        } else {
            out.push('$');
        }
    }
    out.push_str(rest);
    found.then_some(out)
}

impl Compiler<'_, '_> {
    /// The type that `value` is known to have without compiling it: a local,
    /// or a field of one.
    fn plain_kind(&self, value: &Expr) -> Option<String> {
        match &value.kind {
            E::Name(local) => {
                let binding = self.find(local).ok()?;
                let fact = Some((binding.slot, String::new()));
                Some(self.narrowed(fact, binding.kind))
            }
            E::Property(base, name, false, _) => {
                let id = rule_id(&self.plain_kind(base)?)?;
                self.cx.program.rules[id].fields.get(name).cloned()
            }
            _ => None,
        }
    }

    /// `code.groups` of a type with a pattern is what the pattern captured in
    /// the value: a match of the whole of it, which the type has checked.
    pub(super) fn pattern_groups(&self, value: &Expr, at: &Expr) -> Option<Expr> {
        let kind = self.plain_kind(value)?;
        if kind.ends_with('?') {
            return None;
        }
        let rule = &self.cx.program.rules[rule_id(&kind)?];
        let pattern = rule.pattern.as_ref().filter(|_| rule.base == "string")?;
        let mut text = String::from("/^(?:");
        let mut escaped = false;
        for c in pattern.pattern.chars() {
            if c == '/' && !escaped {
                text.push('\\');
            }
            escaped = c == '\\' && !escaped;
            text.push(c);
        }
        text.push_str(")$/");
        text.push_str(&pattern.flags);
        let part = |kind| Expr {
            kind,
            start: at.start,
            end: at.end,
        };
        let pattern = Arg {
            label: None,
            value: part(E::Regex(text)),
            start: at.start,
            end: at.end,
        };
        let found = part(E::Method(
            Box::new(value.clone()),
            "find".into(),
            vec![pattern],
            at.start,
        ));
        Some(part(E::Property(
            Box::new(found),
            "groups".into(),
            true,
            at.start,
        )))
    }
}

impl Context<'_> {
    /// The rule of a pattern, whose number says which groups it has.
    pub(super) fn pattern_rule(&mut self, re: &Regex) -> usize {
        let known = |shape: &&Shape| {
            let same = |((a, _, always), (b, other)): (&(String, usize, bool), &(String, bool))| {
                a == b && always == other
            };
            shape.count == re.groups
                && shape.names.len() == re.names.len()
                && re.names.iter().zip(&shape.names).all(same)
        };
        if let Some(shape) = self.shapes.iter().find(known) {
            return shape.pattern;
        }
        let (mut names, mut kinds) = (vec![], BTreeMap::new());
        for (name, _, always) in &re.names {
            let kind = if *always { "string" } else { "string?" };
            kinds.insert(name.clone(), kind.to_owned());
            names.push((name.clone(), *always));
        }
        let groups = self.push_record(kinds, "Groups".into());
        let found = self.match_rule(&format!("#{groups}"));
        let pattern = self.push_record(BTreeMap::new(), "regex".into());
        self.program.rules[pattern].base = "regex";
        self.shapes.push(Shape {
            names,
            count: re.groups,
            pattern,
            found,
            groups,
        });
        pattern
    }

    fn match_rule(&mut self, groups: &str) -> usize {
        let mut fields = BTreeMap::new();
        for (name, kind) in [
            ("text", "string"),
            ("start", "int"),
            ("end", "int"),
            ("groups", groups),
            ("captures", "list"),
        ] {
            fields.insert(name.to_owned(), kind.to_owned());
        }
        match self.record_ids.get(&fields) {
            Some(&id) => id,
            None => {
                let id = self.push_record(fields.clone(), "Match".into());
                self.record_ids.insert(fields, id);
                id
            }
        }
    }

    fn shape(&self, kind: &str) -> Option<&Shape> {
        let id = rule_id(kind)?;
        self.shapes.iter().find(|shape| shape.pattern == id)
    }

    /// The type of a place that can hold another pattern later, or a match
    /// of another one.
    pub(super) fn any_pattern(&mut self, kind: String) -> String {
        let Some(id) = rule_id(kind.split('[').next().unwrap_or(&kind)) else {
            return kind;
        };
        let rest = kind.trim_start_matches(|c: char| c == '#' || c.is_ascii_digit());
        if self.shapes.iter().any(|shape| shape.pattern == id) {
            return format!("regex{rest}");
        }
        if self.shapes.iter().any(|shape| shape.found == id) {
            return format!("#{}{rest}", self.match_rule("map"));
        }
        kind
    }

    /// What to say about a field that a record of groups does not have.
    pub(super) fn no_group(&self, id: usize, name: &str) -> Option<String> {
        let shape = self.shapes.iter().find(|shape| shape.groups == id)?;
        if shape.names.is_empty() {
            let text = text!("This pattern names no groups. Write (?<~> ), or use captures");
            return Some(text.replace('~', name));
        }
        let mut text = [text!("This pattern has no group "), name, ". It has "].concat();
        for (i, (name, _)) in shape.names.iter().enumerate() {
            text.push_str(match i {
                0 => "",
                _ if i + 1 == shape.names.len() => " and ",
                _ => ", ",
            });
            text.push_str(name);
        }
        Some(text)
    }
}

/// The arguments of a built-in method that are on the stack.
#[derive(Default)]
pub(super) struct Given {
    pub count: usize,
    /// The result, when a pattern among them decides it.
    pub kind: Option<String>,
    /// The call is complete too.
    pub done: bool,
}

impl Compiler<'_, '_> {
    /// Puts a pattern literal on the stack.
    pub(super) fn pattern(&mut self, text: &str) -> Result<String> {
        let re = compiled(text, self.at.0)?;
        let key = self.key(text);
        self.emit(Op::Literal(key));
        Ok(format!("#{}", self.cx.pattern_rule(&re)))
    }

    /// `/x/->test(text)`, as other languages write it.
    pub(super) fn on_pattern(&self, target: &Expr, name: &str, args: &[Arg]) -> Option<String> {
        let better = match name {
            "find" | "match" | "exec" | "search" => "find",
            "findAll" | "matchAll" | "match_all" => "findAll",
            "replace" | "split" => name,
            "test" | "matches" | "isMatch" => "matches",
            _ => return None,
        };
        let pattern = pattern_text(target).map(str::to_owned).or(dotted(target));
        let text = args.first().and_then(|arg| dotted(&arg.value));
        Some(format!(
            "Call it on the text: {}->{better}({})",
            text.as_deref().unwrap_or("text"),
            pattern.as_deref().unwrap_or("pattern")
        ))
    }

    /// The first argument of a method of a text, already on the stack.
    /// Answers the result of a method that takes a pattern.
    pub(super) fn first_argument(
        &mut self,
        base: &str,
        name: &str,
        kind: &str,
        value: &Expr,
    ) -> Result<Option<String>> {
        let text = receiver(base) == "string";
        if !(text || receiver(base) == "any") {
            return Ok(None);
        }
        let given = self.cx.underlying(kind).into_owned();
        let given = given.trim_end_matches('?');
        let fail = |text: &str| Err(err("KS_TYPE", span(value), text));
        if given == "regex" {
            let found = match self.cx.shape(kind) {
                Some(shape) => shape.found,
                None => self.cx.match_rule("map"),
            };
            return match name {
                "matches" => Ok(Some("bool".into())),
                "find" => Ok(Some(format!("#{found}?"))),
                "findAll" => Ok(Some(format!("#{found}[]"))),
                "contains" | "startsWith" | "endsWith" | "containsOnly" if text => fail(text!(
                    "This looks for exact text. Use ->matches() for a pattern"
                )),
                "indexOf" if text => fail(text!("Use ->find() for a pattern. It has a start")),
                "before" | "after" if text => fail(text!(
                    "Use ->find() for a pattern, and ->slice() with its start or end"
                )),
                "countOf" if text => fail(text!("Use ->findAll() for a pattern, and its length")),
                _ => Ok(None),
            };
        }
        if text && matches!(name, "matches" | "find" | "findAll") {
            if is_hidden(kind) {
                return Err(hidden_error(span(value)));
            }
            if given != "any" {
                return match &value.kind {
                    E::Str(s) if s.len() <= 80 && !s.contains('\n') => {
                        let s = Regex::new(s, "").map_or(s.clone(), |re| re.pattern);
                        fail(&format!("Write a pattern between slashes: /{s}/"))
                    }
                    _ => fail(&match dotted(value) {
                        Some(name) if given == "string" => {
                            format!("Make a pattern of the text first: {name}->toRegex()")
                        }
                        _ => text!("Write a pattern between slashes: /[a-z]+/").into(),
                    }),
                };
            }
        }
        Ok(None)
    }

    /// The rest of `text->replace(pattern, ..)`, with both on the stack.
    pub(super) fn replace_pattern(&mut self, kind: &str, args: &[Arg]) -> Result<Given> {
        let [pattern, with, more @ ..] = args else {
            return Ok(Given {
                count: args.len(),
                ..Given::default()
            });
        };
        if let Some(more) = more.first() {
            return Err(err(
                "KS_ARGUMENT",
                (more.start, more.end),
                text!("Write the flags after the pattern: /[a-z]+/i"),
            ));
        }
        if with.label.is_some() {
            let at = (with.start, with.end);
            return Err(err("KS_LABEL", at, text!("Expected a positional value")));
        }
        let element = self.first_argument("string", "find", kind, &pattern.value)?;
        let element = element.unwrap_or_else(|| format!("#{}", self.cx.match_rule("map")));
        if let E::Str(text) = &with.value.kind
            && let Some(shape) = self.cx.shape(kind)
            && let Some(code) = placeholder(text, shape)
        {
            return Err(err(
                "KS_REGEX",
                span(&with.value),
                &format!("Text is put in as written. Use fn(m) => \"{code}\""),
            ));
        }
        let given = self.replace_each(element.trim_end_matches('?'), &with.value)?;
        if let Some(given) = &given {
            self.cast(given, "string", Some(&with.value))?;
        }
        Ok(Given {
            count: 2,
            kind: Some("string".into()),
            done: given.is_none(),
        })
    }
}
