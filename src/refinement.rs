// A rule is data only. The same code checks constants and dynamic inputs in
// both backends. Values keep the representation of their base type.
use crate::{
    Name,
    gc::{MEMBER, Shared, TAGGED},
    regex::Regex,
    values::Val,
};
use std::{collections::BTreeMap, sync::Arc};

// Source names never contain '#'. A numeric ID refers to one declaration
// in one module, even when multiple imports use the same type name.
pub fn rule_id(t: &str) -> Option<usize> {
    t.trim_end_matches('?').strip_prefix('#')?.parse().ok()
}

/// The `V` of `map<V>`, which the checker spells as it is written.
/// `list<T>` is `T[]` inside it.
pub fn entry(t: &str) -> Option<&str> {
    // A union that starts and ends with a map is no map.
    let value = t.strip_prefix("map<")?.strip_suffix('>')?;
    (!value.contains('|')).then_some(value)
}

/// What a list or a map holds.
pub fn within(t: &str) -> Option<&str> {
    t.strip_suffix("[]").or_else(|| entry(t))
}

/// The type inside every list and map around it, without `?`.
pub fn innermost(t: &str) -> &str {
    let mut t = t.trim_end_matches('?');
    while let Some(inner) = within(t) {
        t = inner.trim_end_matches('?');
    }
    t
}

/// Whether a list or a map holds a declared type, at any depth.
fn declared(item: &str) -> bool {
    rule_id(innermost(item)).is_some()
}

/// The key of a function signature's result among its parameter keys.
pub const RESULT: &str = "#result";

#[derive(Clone, Debug, Default)]
pub struct Rule {
    pub base: &'static str,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub one_of: bool,
    pub fold: u8,
    /// A compiled `pattern` rule, checked after the mapping flags.
    pub pattern: Option<Arc<Regex>>,
    pub numbers: Vec<i64>,
    pub text: Vec<Name>,
    pub variants: Vec<Name>,
    pub fields: crate::Fields,
    /// Fields declared `name?: T`. An absent one reads as `null`.
    pub optional: crate::Names,
    /// The declared name, reported as `expected` by a catchable boundary.
    pub name: Name,
    /// `hidden: true`: every checked value of this type is covered.
    pub hidden: bool,
    /// A struct's cross-field rules as postfix terms, each ended by `;`. A
    /// `rule match` is its lines between `,` terms: a test and `?`, then `+`
    /// and a `*field` for each required field, or `-` to refuse. A rule that
    /// starts with `~field` or `^field` runs only when the record holds that
    /// field, for `~` also with a value. A rule with a message of its own
    /// starts with `$message`.
    ///
    /// A type with no fields has no rules between them, so its list holds its
    /// own messages instead, each `$rule:message`, then `;`.
    pub checks: Vec<Name>,
    /// The type ID plus one that a checked value carries: of an error, so that a
    /// `catch` can tell two of one name apart, and of a struct whose method is
    /// picked where its type is not written. Zero for the rest.
    pub shape: u32,
    /// `tidy:` and `check:`, the functions of the type.
    pub hooks: Vec<Hook>,
}

/// The `tidy:` or `check:` of a type. Its function needs no right and calls no
/// host: the compiler proves that of every body it can reach.
#[derive(Clone, Default)]
pub struct Hook {
    /// `tidy:` gives the value to keep, before the rules. `check:` decides
    /// about it after them.
    pub tidy: bool,
    /// The function is the reader of a struct's JSON, which makes a struct of
    /// a text or a whole number. It names the field that JSON writes. Only a
    /// reader has `tidy` set in the copy of a rule that checks a struct which
    /// the program writes: data reaches the struct through the reader alone.
    pub reads: Option<Name>,
    /// The body of the program that holds it.
    pub body: usize,
    /// Runs it. There is none while the program is built, and a value is then
    /// refused: no code of a program runs to check or build it.
    pub run: Option<Run>,
}

/// The function, ready to call with the value.
pub type Run = Arc<dyn Fn(Val) -> Result<Val, String> + Send + Sync>;

impl std::fmt::Debug for Hook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.body.fmt(f)
    }
}

/// What one call of a check may take. A run also pays for it from its own
/// steps.
pub const CHECK_STEPS: usize = 1_000_000;

thread_local! {
    /// The steps that the check on this thread has left, while one runs.
    static CHECKING: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn checking() -> bool {
    CHECKING.get().is_some()
}

/// Notes what the running check has left, so that only what it took is paid.
pub(crate) fn left(steps: usize) {
    CHECKING.set(Some(steps));
}

impl Hook {
    /// What the function gives for the value, or none when it throws: nothing
    /// of what it threw gets out. No such function runs inside another.
    #[cold]
    fn call(&self, value: &Val) -> Result<Option<Val>, String> {
        let run = self.run.as_ref().ok_or("KS_CHECK")?;
        if checking() {
            return Err("KS_CHECK".into());
        }
        // A list of values has no other place that sees the deadline.
        crate::room::look()?;
        // Nothing noted means that all of it is paid.
        left(0);
        let result = crate::runtime::aside(|| run(value.clone()));
        let spent = CHECK_STEPS - CHECKING.take().unwrap_or(0).min(CHECK_STEPS);
        crate::regex::cost(spent)?;
        match result {
            Ok(value) => Ok(Some(value)),
            Err(code) if code == "KS_THROW" => Ok(None),
            Err(code) => Err(code),
        }
    }
}

/// Copies a text of a rule. A `Name` has no `clone` that gives a `String`, and
/// one function is smaller than its code at every place.
#[inline(never)]
pub(crate) fn owned(text: &str) -> String {
    text.to_owned()
}

/// A number that orders as the float does, so that a bound of a float is kept
/// as one of an int is. `-0.0` is `0.0`.
pub fn ordered(n: f64) -> i64 {
    ordered_bits((n + 0.0).to_bits() as i64) as i64
}

/// The bits of a float as a number that orders as floats do, and back: the
/// change is its own reverse.
pub fn ordered_bits(bits: i64) -> u64 {
    (bits ^ ((bits >> 63) as u64 >> 1) as i64) as u64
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
    /// Whether `value` is still a struct of this type: a check made it one, no
    /// field has joined it since, and it passes the check still.
    pub fn holds(&self, value: &Val, rules: &[Rule]) -> bool {
        let Val::Map(items) = value else {
            return false;
        };
        self.shape != 0
            && items.shape() == self.shape
            && items
                .keys()
                .all(|key| self.fields.contains_key(key.as_str()))
            && dropped(self.check(value.clone(), false, false, rules)).is_some()
    }

    pub fn check(
        &self,
        input: Val,
        nullable: bool,
        choice: bool,
        rules: &[Rule],
    ) -> Result<Val, String> {
        self.check_in(input, nullable, choice, rules, false)
    }

    /// Check data that crossed a wire: a tagged enum's wire shape is read as
    /// that enum, wherever the declared type nests it.
    pub fn decode(&self, input: Val, nullable: bool, rules: &[Rule]) -> Result<Val, String> {
        self.check_in(input, nullable, false, rules, true)
    }

    fn check_in(
        &self,
        input: Val,
        nullable: bool,
        choice: bool,
        rules: &[Rule],
        decode: bool,
    ) -> Result<Val, String> {
        if (nullable && matches!(input, Val::Null)) || (choice && matches!(input, Val::Bool(false)))
        {
            return Ok(Val::Null);
        }
        self.validate(input, rules, 0, decode)
    }

    // A field or list element of a declared kind: a rule, a list of one, or
    // a built-in type.
    pub(crate) fn kind(
        kind: &str,
        raw: Val,
        rules: &[Rule],
        depth: usize,
        decode: bool,
    ) -> Result<Val, String> {
        // No rule ever looks at a private value: passing or failing would
        // tell another file what it is.
        if raw.is_private() {
            return match kind.trim_end_matches('?') {
                "any" => Ok(raw),
                _ => Err("KS_PRIVATE".into()),
            };
        }
        // A field keeps the mark its value arrived with: no declaration
        // uncovers it.
        let (kind, cover) = match kind.strip_prefix("hidden ") {
            Some(inner) => (inner, true),
            None => (kind, matches!(raw, Val::Hidden(_)) && kind != "any"),
        };
        if cover {
            return Self::kind(kind, raw.reveal(), rules, depth, decode).map(Val::hide);
        }
        if let Some(id) = rule_id(kind) {
            return rules[id].validate(raw, rules, depth + 1, decode);
        }
        let plain = kind.trim_end_matches('?');
        if let Some(item) = plain.strip_suffix("[]").filter(|item| declared(item)) {
            return Self::list(item, raw, rules, depth, decode);
        }
        match entry(plain).filter(|item| declared(item)) {
            Some(item) => Self::map(item, raw, rules, depth, decode),
            None => raw.coerce(kind),
        }
    }

    /// Each value of a `map<V>` of a declared type, checked as `V`.
    pub(crate) fn map(
        item: &str,
        raw: Val,
        rules: &[Rule],
        depth: usize,
        decode: bool,
    ) -> Result<Val, String> {
        let Val::Map(items) = raw else {
            return Err("KS_TYPE".into());
        };
        if depth >= 48 {
            return Err(crate::memory::marked(DEEPEST).into());
        }
        crate::room::items(items.len())?;
        crate::room::work(items.measured().0)?;
        let mut items = items;
        for value in items.make_mut().values_mut() {
            *value = Self::kind(item, value.clone(), rules, depth + 1, decode)?;
        }
        Ok(Val::Map(items))
    }

    pub(crate) fn list(
        item: &str,
        raw: Val,
        rules: &[Rule],
        depth: usize,
        decode: bool,
    ) -> Result<Val, String> {
        let Val::List(items) = raw else {
            return Err("KS_TYPE".into());
        };
        if depth >= 48 {
            return Err(crate::memory::marked(DEEPEST).into());
        }
        // An outermost list keeps how many items it was checked for, so adding
        // to a checked list checks what was added. Checking a value twice
        // changes nothing. Deeper lists have less nesting left, and data from
        // outside is always read in full.
        let kind = match rule_id(item) {
            Some(id) => Some(id)
                .filter(|_| depth == 0 && !decode)
                .and_then(|id| u32::try_from(id).ok()?.checked_mul(2)?.checked_add(64))
                .map(|kind| kind + u32::from(item.ends_with('?'))),
            // A value of a built-in type is the same however deep it stands.
            None => crate::values::builtin_kind(item).filter(|_| !decode),
        };
        let known = kind.map_or(0, |kind| items.checked(kind));
        if known < items.len() {
            crate::room::items(items.len() - known)?;
            crate::room::work(items.measured().0)?;
        }
        let check = |v: &Val| Self::kind(item, v.clone(), rules, depth + 1, decode);
        let checked = items[known..]
            .iter()
            .map(check)
            .collect::<Result<Vec<_>, _>>()?;
        let mut items = items;
        if known == 0 {
            items = Shared::new(checked);
        } else if known < items.len() {
            crate::values::replace_tail(&mut items, known, checked);
        }
        if let Some(kind) = kind {
            items.set_checked(kind, items.len());
        }
        Ok(Val::List(items))
    }

    fn validate(
        &self,
        input: Val,
        rules: &[Rule],
        depth: usize,
        decode: bool,
    ) -> Result<Val, String> {
        crate::memory::check()?;
        if input.is_private() {
            return Err("KS_PRIVATE".into());
        }
        if !self.hooks.is_empty()
            && let Some(hook) = self.hooks.iter().find(|hook| hook.reads.is_some())
        {
            return self.read(hook, input, rules, depth, decode);
        }
        if self.hidden {
            return self
                .shape(input.reveal(), rules, depth, decode)
                .map(|value| self.typed(value).hide());
        }
        let value = self.shape(input, rules, depth, decode)?;
        Ok(self.typed(value))
    }

    /// A struct with a reader: a text or a whole number goes to it, and what
    /// it gives is checked as any value. JSON writes the one field.
    #[cold]
    fn read(
        &self,
        hook: &Hook,
        input: Val,
        rules: &[Rule],
        depth: usize,
        decode: bool,
    ) -> Result<Val, String> {
        let covered = matches!(input, Val::Hidden(_));
        let input = match input.reveal() {
            Val::Str(text) => hook.call(&Val::Str(text))?.ok_or("KS_TYPE")?,
            Val::Int(n) => hook
                .call(&Val::Str(n.to_string().as_str().into()))?
                .ok_or("KS_TYPE")?,
            // A struct that is one already, or one that the program writes.
            // Data has no shape, so no object of it is taken.
            Val::Map(items) if hook.tidy || items.shape() == self.shape => Val::Map(items),
            _ => return Err("KS_TYPE".into()),
        };
        let value = match self.shape(input, rules, depth, decode)? {
            Val::Map(items) => {
                let field = hook.reads.as_deref().map(Into::into);
                self.typed(Val::Map(items.with_written(field)))
            }
            _ => return Err("KS_TYPE".into()),
        };
        Ok(if self.hidden || covered {
            value.hide()
        } else {
            value
        })
    }

    /// `value`, which this rule accepted, as a struct of its type.
    fn typed(&self, value: Val) -> Val {
        match value {
            Val::Map(items) if self.shape != 0 => Val::Map(items.with_shape(self.shape)),
            other => other,
        }
    }

    // A struct with private fields keeps them in the lists a struct rule
    // does not otherwise use, so images and native builds need nothing new:
    // `numbers` is its type's ID, then the marks of the types it composes
    // whose values it takes, then 1 on the declaring file's twin, and `text`
    // names each private field, `set name` for `private set`.
    fn mark(&self) -> (u32, bool) {
        match self.numbers.split_first() {
            Some((&id, rest)) if self.base == "map" => (id as u32 + 2, rest.last() == Some(&1)),
            _ => (0, false),
        }
    }

    /// Whether the file that sets the private fields of this type made the
    /// value: as this type, or as one that this type composes.
    fn vouched(&self, items: &Shared<crate::values::Entries, crate::runtime::Methods>) -> bool {
        let (mark, _) = self.mark();
        let proof = items.proof();
        mark != 0 && proof > 1 && (proof == mark || self.numbers[1..].contains(&i64::from(proof)))
    }

    /// Whether `items` is data where only a value of the model may stand: a
    /// model with a hidden field is read through its library or written in
    /// code, and either gives it the model's shape.
    fn foreign(&self, items: &Shared<crate::values::Entries, crate::runtime::Methods>) -> bool {
        self.base == "map"
            && items.shape() != self.shape
            && self.text.iter().any(|entry| entry.starts_with("sealed "))
    }

    /// Whether data gives a plain value for a hidden field of a model. A
    /// model's own value holds it covered.
    fn unsealed(&self, key: &str, raw: &Val) -> bool {
        !matches!(raw, Val::Hidden(_) | Val::Null)
            && self.base == "map"
            && self
                .text
                .iter()
                .any(|entry| entry.strip_prefix("sealed ") == Some(key))
    }

    /// `Some(true)` for a `private` field, `Some(false)` for `private set`.
    pub(crate) fn private(&self, key: &str) -> Option<bool> {
        if self.base != "map" {
            return None;
        }
        self.text
            .iter()
            .find_map(|entry| match entry.strip_prefix("set ") {
                Some(name) => (name == key).then_some(false),
                None => (entry == key).then_some(true),
            })
    }

    /// The first declared rule that a refused `input` breaks, with its own
    /// message or an empty one. A sealed type has no rule to name.
    #[cold]
    pub(crate) fn broke(&self, input: &Val) -> Option<(&'static str, &str)> {
        if self.fields.keys().any(|key| !key.starts_with('#')) || !self.variants.is_empty() {
            return None;
        }
        let value = input.clone().reveal().coerce(self.base).ok()?;
        let mut value = match &value {
            Val::Str(s) if self.fold != 0 => Val::Str(fold(self.fold, s).into()),
            _ => value,
        };
        if let Some(tidy) = self.hook(true) {
            value = match tidy.call(&value).ok()? {
                Some(tidied) => tidied.coerce(self.base).ok()?,
                None => return Some(("tidy", self.message("tidy"))),
            };
        }
        let (n, listed) = self.sized(&value)?;
        let sealed = self.one_of && self.text.is_empty() && self.numbers.is_empty();
        let pattern = || match (&self.pattern, &value) {
            (Some(pattern), Val::Str(s) | Val::Email(s) | Val::Uuid(s)) => {
                matches!(pattern.is_match(s, true), Ok(false))
            }
            _ => false,
        };
        let rule = if self.min.is_some_and(|min| n < min) {
            "min"
        } else if self.max.is_some_and(|max| n > max) {
            "max"
        } else if pattern() {
            "pattern"
        } else if listed == self.one_of || sealed {
            // Every other rule holds, so it was the check.
            self.hook(false).map(|_| "check")?
        } else if self.one_of {
            "oneOf"
        } else {
            "not"
        };
        Some((rule, self.message(rule)))
    }

    /// The rule's own message, or an empty one.
    fn message(&self, rule: &str) -> &str {
        let mut own = self
            .checks
            .iter()
            .filter_map(|term| term.strip_prefix('$')?.strip_prefix(rule))
            .filter_map(|term| term.strip_prefix(':'));
        own.next().unwrap_or_default()
    }

    fn hook(&self, tidy: bool) -> Option<&Hook> {
        let mut checks = self.hooks.iter().filter(|hook| hook.reads.is_none());
        checks.find(|hook| hook.tidy == tidy)
    }

    /// What `min` and `max` measure, and whether the value is in the list.
    fn sized(&self, value: &Val) -> Option<(i64, bool)> {
        Some(match value {
            Val::Int(n) => (*n, self.numbers.binary_search(n).is_ok()),
            Val::Float(n) => (ordered(*n), false),
            Val::Duration(ms) => (*ms, false),
            Val::Money(_, units) => (*units, false),
            Val::List(items) => (items.len() as i64, false),
            Val::Str(s) | Val::Email(s) | Val::Uuid(s) => (
                s.count_chars() as i64,
                self.text
                    .binary_search_by(|t| t.as_bytes().cmp(s.as_bytes()))
                    .is_ok(),
            ),
            // A checked handle includes its leading @ and is ASCII.
            Val::Handle(s) => (
                (s.len() - 1) as i64,
                self.text
                    .binary_search_by(|v| v.as_bytes().cmp(s.as_bytes()))
                    .is_ok(),
            ),
            _ => return None,
        })
    }

    /// The field names each failing cross-field rule reads, once each and in
    /// first-read order, and the rule's own message. `field` gives a checked value, or `None` when the
    /// field failed its own check, which skips each rule that reads it. Each
    /// field is asked for once. Errors name no value, so none can leave.
    /// A chosen `rule match` line that lacks required fields names only them.
    fn broken(
        &self,
        items: &crate::values::Entries,
        field: impl Fn(&str) -> Option<Val>,
    ) -> Vec<(Vec<&str>, &str)> {
        let mut broken = vec![];
        let mut read: BTreeMap<&str, Option<Val>> = BTreeMap::new();
        for rule in self.checks.split(|term| term == ";") {
            // Unknown, such as ordering a `null`, is `Val::Null` and fails.
            let mut stack: Vec<Val> = vec![];
            let mut skip = false;
            let mut names: Vec<&str> = vec![];
            let mut message = "";
            let mut terms = rule.iter();
            while let Some(term) = terms.next() {
                let (head, rest) = term.split_at(1);
                let value = match head {
                    // This line does not apply, so go on with the next one.
                    // With no line left the empty stack fails the rule.
                    "?" => {
                        if stack.pop() != Some(Val::Bool(true)) {
                            stack.clear();
                            terms.by_ref().find(|term| *term == ",");
                        }
                        continue;
                    }
                    "$" => {
                        message = rest;
                        continue;
                    }
                    // The end of the line that applied.
                    "," => break,
                    // A field that failed its own check is reported there.
                    "*" => {
                        let value = read.entry(rest).or_insert_with(|| field(rest));
                        if matches!(value, Some(value) if value.clone().reveal() == Val::Null) {
                            names.push(rest);
                        }
                        continue;
                    }
                    // Some of a record's fields say nothing about the others.
                    "~" | "^" => {
                        let null = matches!(items.get(rest), Some(Val::Null));
                        if items.contains_key(rest) && (head == "^" || !null) {
                            continue;
                        }
                        skip = true;
                        break;
                    }
                    "." => match read.entry(rest).or_insert_with(|| field(rest)) {
                        Some(value) => value.clone().reveal(),
                        None => {
                            skip = true;
                            break;
                        }
                    },
                    "#" => rest.parse().map_or(Val::Null, Val::Int),
                    "%" => rest.parse().map_or(Val::Null, Val::Float),
                    "'" => Val::Str(rest.into()),
                    "+" => Val::Bool(true),
                    "-" => Val::Bool(false),
                    "0" => Val::Null,
                    _ => {
                        let right = stack.pop().unwrap_or(Val::Null);
                        if term == "!" {
                            match right {
                                Val::Bool(value) => Val::Bool(!value),
                                _ => Val::Null,
                            }
                        } else {
                            let left = stack.pop().unwrap_or(Val::Null);
                            match term.as_str() {
                                "&" | "|" => {
                                    let decides = Val::Bool(term == "|");
                                    if left == decides || right == decides {
                                        decides
                                    } else if left == Val::Null || right == Val::Null {
                                        Val::Null
                                    } else {
                                        Val::Bool(term == "&")
                                    }
                                }
                                // Not `binary`, whose `in` brings every method.
                                op @ ("==" | "!=") => left.equality(op, right).unwrap_or(Val::Null),
                                op @ ("<" | ">" | "<=" | ">=") => {
                                    left.order(op, right).unwrap_or(Val::Null)
                                }
                                _ => Val::Null,
                            }
                        }
                    }
                };
                stack.push(value);
            }
            if skip || rule.is_empty() {
                continue;
            }
            if !names.is_empty() {
                broken.push((names, message));
            } else if stack.pop() != Some(Val::Bool(true)) {
                for name in rule.iter().filter_map(|term| term.strip_prefix('.')) {
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
                broken.push((names, message));
            }
        }
        broken
    }

    /// The only text this rule accepts, if it is a literal field's.
    pub(crate) fn literal(&self) -> Option<&str> {
        let plain = self.base == "string"
            && self.one_of
            && !self.hidden
            && self.min.or(self.max).is_none()
            && self.fold == 0
            && self.pattern.is_none()
            && self.hooks.is_empty();
        match self.text.as_slice() {
            [text] if plain => Some(text),
            _ => None,
        }
    }

    /// What `Shared::member` answers for a value held as the member `kind`.
    pub(crate) fn member_mark(kind: &str, rules: &[Rule]) -> Option<u32> {
        let id = rule_id(kind)?;
        Some(match rules.get(id)?.mark() {
            (0, _) => (id as u32 + 2) | MEMBER,
            (mark, _) => mark | MEMBER,
        })
    }

    /// Which member of this union a map is: the one it was checked as, else
    /// the one whose literal field it holds. `text` names that field, and a
    /// union without one never takes a map of unknown origin.
    pub(crate) fn member(
        &self,
        items: &crate::values::Entries,
        mark: u32,
        rules: &[Rule],
    ) -> Result<&str, &'static str> {
        let mut kinds = self.fields.values();
        if let (Some(only), 1) = (kinds.next(), self.fields.len()) {
            return Ok(only);
        }
        // No member's mark is zero.
        let known = |kind: &&Name| Self::member_mark(kind, rules) == Some(mark);
        if let Some(kind) = self.fields.values().find(known) {
            return Ok(kind);
        }
        let key = self.text.first().ok_or("KS_TYPE")?;
        let Val::Str(value) = items.get(key.as_str()).ok_or("KS_FIELD")? else {
            return Err("KS_TYPE");
        };
        let holds = |kind: &&Name| {
            rule_id(kind)
                .and_then(|id| rules.get(id)?.fields.get(key))
                .and_then(|field| rules.get(rule_id(field)?)?.literal())
                == Some(&**value)
        };
        self.fields
            .values()
            .find(holds)
            .map(Name::as_str)
            .ok_or("KS_REFINEMENT")
    }

    fn shape(&self, input: Val, rules: &[Rule], depth: usize, decode: bool) -> Result<Val, String> {
        // A type made on another passes that one's rules first.
        let input = match self.fields.get("#of") {
            Some(of) => Self::kind(of, input, rules, depth, decode)?.reveal(),
            None => input,
        };
        // A union is checked as exactly one of its structs, then marked as it.
        if self.base == "union" {
            let Val::Map(items) = &input else {
                return Err("KS_TYPE".into());
            };
            let kind = self.member(items, items.member(), rules)?;
            let mark = Self::member_mark(kind, rules).ok_or("KS_TYPE")?;
            let member = rule_id(kind)
                .and_then(|id| rules.get(id))
                .ok_or("KS_TYPE")?;
            // The union is no level of its own in the data.
            return match member.validate(input, rules, depth, decode)? {
                Val::Map(items) => Ok(Val::Map(items.with_member(mark))),
                _ => Err("KS_TYPE".into()),
            };
        }
        // A list of a declared type is a rule of its own: `#item` names the
        // element type. Rules about the whole list follow.
        let input = match self.base {
            "list" => {
                let item = self.fields.get("#item").ok_or("KS_TYPE")?;
                Self::list(item, input, rules, depth, decode)?
            }
            _ => input,
        };
        if self.base == "dict" {
            let item = self.fields.get("#item").ok_or("KS_TYPE")?;
            return Self::map(item, input, rules, depth, decode);
        }
        // A set is a list in order without repeats, so two of the same items
        // are equal wherever they are compared.
        if self.base == "set" {
            let item = self.fields.get("#item").ok_or("KS_TYPE")?;
            let listed = match input {
                Val::List(_) => input,
                _ => return Err("KS_TYPE".into()),
            };
            // A set that was checked keeps a mark of its own. One of a
            // declared type is trusted only where it stands alone, as a list.
            let mark = (!decode && (depth == 0 || rule_id(item).is_none()))
                .then(|| rules.iter().position(|rule| std::ptr::eq(rule, self)))
                .flatten()
                .and_then(|id| u32::try_from(id).ok())
                .map(|id| id | 1 << 31);
            return set(item, listed, mark, rules, depth, decode);
        }
        // A tagged enum's fields map each variant to the record of its payload.
        if self.base == "tagged" {
            let Val::Map(items) = &input else {
                return Err("KS_TYPE".into());
            };
            // Only construction or an explicit decode makes a variant. A map
            // that merely has the right keys is data, whatever it claims.
            if !decode && items.mark() != TAGGED {
                return Err("KS_TYPE".into());
            }
            let Some(Val::Str(tag)) = items.get("#tag") else {
                return Err("KS_TYPE".into());
            };
            let kind = self.fields.get(&**tag).ok_or("KS_ENUM")?;
            return match Self::kind(kind, input, rules, depth, decode)? {
                Val::Map(items) => Ok(Val::Map(items.with_mark(TAGGED))),
                other => Ok(other),
            };
        }
        let value = input.coerce(self.base)?;
        if let Val::Function(f) = &value {
            return match f.0.accepts(self, rules) {
                true => Ok(value),
                false => Err("KS_TYPE".into()),
            };
        }
        if let Val::Map(items) = &value {
            // Recursive interfaces follow the input, never the declaration
            // graph alone. Bound the stack even for a deeply nested input.
            if depth >= 48 {
                return Err(crate::memory::marked(DEEPEST).into());
            }
            if self.foreign(items) {
                return Err("KS_HIDDEN".into());
            }
            let mut copy = None;
            let mut present = 0;
            // Only the declaring file's check, or a value this very type
            // already checked, may carry a private field.
            let (mark, own) = self.mark();
            let marked = mark != 0 && items.proof() == mark;
            let trusted = own || self.vouched(items);
            let supplied = mark != 0 && items.keys().any(|key| self.private(key).is_some());
            // Refused before any other check, so supplying one is always
            // reported as that.
            if supplied && !trusted {
                return Err("KS_PRIVATE".into());
            }
            for (key, kind) in self.fields.iter() {
                let Some(raw) = items.get(key.as_str()) else {
                    // An absent optional field stays absent and reads as null.
                    if self.optional.contains(key) {
                        continue;
                    }
                    return Err("KS_FIELD".into());
                };
                present += 1;
                if self.unsealed(key, raw) {
                    return Err("KS_HIDDEN".into());
                }
                let sealed = mark != 0 && self.private(key) == Some(true);
                // This type checked and covered it, and nothing has written
                // to the value since, so it is never looked at again.
                if sealed && marked && raw.is_private() {
                    continue;
                }
                if !sealed && (raw.ty() == kind.trim_end_matches('?') || kind == "any")
                    || kind.ends_with('?') && matches!(raw, Val::Null)
                {
                    continue;
                }
                let mut checked = Self::kind(kind, raw.clone(), rules, depth, decode)?;
                if sealed {
                    checked = checked.seal();
                }
                // Preserve aliases to the original map. Only allocate a new
                // map when conversion changes a field's representation.
                if !checked.unchanged(raw) {
                    copy.get_or_insert_with(|| (**items).clone())
                        .insert(owned(key), checked);
                }
            }
            let fields = copy.as_ref().unwrap_or(items);
            let broken = self.broken(fields, |key| {
                Some(fields.get(key).cloned().unwrap_or(Val::Null))
            });
            if !broken.is_empty() {
                return Err("KS_REFINEMENT".into());
            }
            // A checked value holds only its declared fields, so nothing
            // undeclared travels on into JSON, state or a response.
            if items.len() > present {
                let source = copy.as_ref().unwrap_or(items);
                let declared = source
                    .iter()
                    .filter(|(k, _)| self.fields.contains_key(k.as_str()));
                copy = Some(crate::values::entries(
                    declared.map(|(k, v)| (k.clone(), v.clone())),
                ));
            }
            // A value with no private field to vouch for is this type too,
            // unless another type already vouched for it.
            let stamp = mark != 0 && (trusted || !supplied && items.proof() == 0);
            if let Some(fields) = copy {
                let mut checked = Shared::new(fields);
                checked.metadata = items.metadata.clone();
                let written = items.written().filter(|key| {
                    let key: &str = key;
                    key.is_empty() || checked.contains_key(key)
                });
                let written = written.cloned();
                checked = checked.with_written(written);
                if stamp {
                    checked = checked.with_mark(mark);
                }
                let converted = Val::Map(checked);
                converted.check_text_limits()?;
                return Ok(converted);
            }
            if stamp {
                return Ok(Val::Map(items.clone().with_mark(mark)));
            }
            // Checked as this struct, it is no longer the union member it was.
            if items.member() != 0 {
                let proof = items.proof();
                return Ok(Val::Map(items.clone().with_mark(proof)));
            }
            return Ok(value);
        }
        // A pattern, whose groups the compiler knows.
        if self.base == "regex" {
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
        let value = match self.hook(true) {
            Some(tidy) => tidy
                .call(&value)?
                .ok_or("KS_REFINEMENT")?
                .coerce(self.base)?,
            None => value,
        };
        if let (Some(pat), Val::Str(s) | Val::Email(s) | Val::Uuid(s)) = (&self.pattern, &value)
            && !pat.is_match(s, true)?
        {
            return Err("KS_REFINEMENT".into());
        }
        if let Val::Money(code, _) = &value
            && self
                .fields
                .get("#currency")
                .is_some_and(|only| only[..] != code[..])
        {
            return Err("KS_REFINEMENT".into());
        }
        let (n, listed) = self.sized(&value).ok_or("KS_TYPE")?;
        if listed != self.one_of
            || self.min.is_some_and(|min| n < min)
            || self.max.is_some_and(|max| n > max)
        {
            return Err("KS_REFINEMENT".into());
        }
        let Some(check) = self.hook(false) else {
            return Ok(value);
        };
        match check.call(&value)? {
            Some(Val::Bool(true)) => Ok(value),
            Some(Val::Bool(false)) | None => Err("KS_REFINEMENT".into()),
            Some(_) => Err("KS_TYPE".into()),
        }
    }
}

#[inline(never)]
fn set(
    item: &str,
    input: Val,
    mark: Option<u32>,
    rules: &[Rule],
    depth: usize,
    decode: bool,
) -> Result<Val, String> {
    let Val::List(items) = input else {
        return Err("KS_TYPE".into());
    };
    // How many leading items are a set of this type already.
    let known = mark.map_or(0, |mark| items.checked(mark)).min(items.len());
    if known > 0 {
        return grown(item, items, known, mark, rules, depth);
    }
    crate::room::items(items.len())?;
    let mut checked = Vec::with_capacity(items.len());
    for v in items.iter() {
        checked.push(Rule::kind(item, v.clone(), rules, depth + 1, decode)?);
    }
    let mut places: Vec<usize> = (0..checked.len()).collect();
    if !checked.iter().all(orderable) {
        return Err("KS_TYPE".into());
    }
    // A walk that the deadline stopped compares nothing, so the sort stops too.
    crate::values::merge(&mut places, &mut |a, b| {
        let found = order(&checked[a], &checked[b]);
        crate::room::late().ok().map(|()| found)
    });
    crate::room::late()?;
    places.dedup_by(|a, b| order(&checked[*a], &checked[*b]).is_eq());
    crate::room::late()?;
    // A set that is one already is passed on as it is.
    if places.len() == items.len() && places.iter().enumerate().all(|(i, &p)| i == p) {
        let same = items.iter().zip(&checked).all(|(a, b)| b.unchanged(a));
        if same {
            return Ok(Val::List(marked(items, mark)));
        }
    }
    let made = places.into_iter().map(|p| checked[p].clone()).collect();
    Ok(Val::List(marked(Shared::new(made), mark)))
}

fn marked(items: Shared<Vec<Val>>, mark: Option<u32>) -> Shared<Vec<Val>> {
    if let Some(mark) = mark {
        items.set_checked(mark, items.len());
    }
    items
}

/// A set that was added to: only the new items are checked, and each finds its
/// place by halves, so nothing walks the items that were there.
fn grown(
    item: &str,
    mut items: Shared<Vec<Val>>,
    known: usize,
    mark: Option<u32>,
    rules: &[Rule],
    depth: usize,
) -> Result<Val, String> {
    if known == items.len() {
        return Ok(Val::List(items));
    }
    crate::room::items(items.len() - known)?;
    let mut added = Vec::with_capacity(items.len() - known);
    for v in &items[known..] {
        added.push(Rule::kind(item, v.clone(), rules, depth + 1, false)?);
    }
    if !added.iter().all(orderable) {
        return Err("KS_TYPE".into());
    }
    let mut size = Some(items.measured()).filter(|(size, _)| *size != 0);
    for old in &items[known..] {
        size = size.and_then(|(size, height)| Some((size - old.measure(1).ok()?.0 - 2, height)));
    }
    let list = items.make_mut();
    list.truncate(known);
    for value in added {
        let found = list.binary_search_by(|held| order(held, &value));
        // A walk that the deadline stopped compares nothing.
        crate::room::late()?;
        let Err(at) = found else { continue };
        size = size.and_then(|(size, height)| {
            let (added, levels) = value.measure(1).ok()?;
            Some((size + added + 2, height.max(levels + 1)))
        });
        list.insert(at, value);
    }
    let (size, height) = size
        .filter(|(size, _)| *size <= crate::room::MOST)
        .unwrap_or_default();
    items.set_measured(size, height);
    Ok(Val::List(marked(items, mark)))
}

/// Whether a set can hold `value`: its parts all have an order. A value that
/// holds one list many times takes little memory and long to walk, so each
/// part is a step of a walk, which the deadline stops.
fn orderable(value: &Val) -> bool {
    if !crate::room::walk() {
        // [`crate::room::late`] says why, and nothing reads the answer.
        return true;
    }
    match value {
        Val::List(items) => items.iter().all(orderable),
        Val::Map(items) => items.iter().all(|(_, value)| orderable(value)),
        Val::Float(_) | Val::Money(..) | Val::Duration(_) | Val::Null => true,
        Val::Int(_) | Val::Bool(_) | Val::Str(_) => true,
        Val::Email(_) | Val::Uuid(_) | Val::Path(_) | Val::Handle(_) => true,
        _ => false,
    }
}

/// The order that a set keeps its items in. A struct is compared by the field
/// whose name comes first among those that differ, so that equal ones come out
/// equal.
fn order(a: &Val, b: &Val) -> std::cmp::Ordering {
    use Val::{Bool, Duration, Email, Float, Handle, Int, List, Map, Money, Null, Path, Str, Uuid};
    use std::cmp::Ordering::{Equal, Greater, Less};
    if !crate::room::walk() {
        return Equal;
    }
    match (a, b) {
        (Int(a), Int(b)) | (Duration(a), Duration(b)) => a.cmp(b),
        (Float(a), Float(b)) => ordered(*a).cmp(&ordered(*b)),
        (Bool(a), Bool(b)) => a.cmp(b),
        (Money(c, a), Money(d, b)) => c[..].cmp(&d[..]).then(a.cmp(b)),
        (Str(a) | Email(a) | Uuid(a) | Path(a), Str(b) | Email(b) | Uuid(b) | Path(b)) => {
            a[..].cmp(&b[..])
        }
        (Handle(a), Handle(b)) => a[..].cmp(&b[..]),
        (List(a), List(b)) => {
            let mut pairs = a.iter().zip(b.iter()).map(|(a, b)| order(a, b));
            let first = pairs.find(|found| found.is_ne());
            first.unwrap_or_else(|| a.len().cmp(&b.len()))
        }
        // No field is sorted: each is looked up, and only one whose name
        // comes before the first difference found yet is compared.
        (Map(a), Map(b)) => {
            let mut first: Option<(&str, std::cmp::Ordering)> = None;
            for (key, value) in a.iter() {
                if first.is_none_or(|(least, _)| key.as_str() < least) {
                    let found = b.get(key).map_or(Greater, |other| order(value, other));
                    if found.is_ne() {
                        first = Some((key, found));
                    }
                }
            }
            for (key, _) in b.iter() {
                if a.get(key).is_none() && first.is_none_or(|(least, _)| key.as_str() < least) {
                    first = Some((key, Less));
                }
            }
            first.map_or(Equal, |(_, found)| found)
        }
        // Items of one set are of one type, so only `null` is left to place.
        (Null, Null) => Equal,
        (Null, _) => Less,
        _ => Greater,
    }
}

const DEEPEST: &str = "The value is nested too deeply to check";

/// One failing field of a rejected value: its path, the declared type it
/// expected and the check's code. Every part comes from declarations.
pub struct Failure {
    pub path: String,
    pub expected: String,
    pub code: String,
    /// The fields a failing cross-field rule reads. Empty otherwise.
    pub fields: Vec<String>,
    /// The broken rule of a type, such as `min`, or empty.
    pub rule: &'static str,
    /// The rule's own message, or empty.
    pub message: String,
}

/// A catchable failure lists at most this many fields.
pub(crate) const MAX_FAILURES: usize = 64;

// Cold path after a failed check: one pass over every failing declared field,
// so the cost stays linear in the input. Names come from declarations.
pub fn locate(input: Val, ty: &str, rules: &[Rule], decode: bool) -> Vec<Failure> {
    let mut found = vec![];
    fault(input, ty, rules, 0, "", &mut found, decode);
    if found.is_empty() {
        found.push(Failure {
            path: String::new(),
            expected: name(ty, rules),
            code: "KS_TYPE".into(),
            fields: vec![],
            rule: "",
            message: String::new(),
        });
    }
    found
}

/// A type as the language writes it. Every part comes from declarations.
pub(crate) fn name(ty: &str, rules: &[Rule]) -> String {
    if let Some(item) = ty.strip_prefix("hidden ") {
        return format!("hidden {}", name(item, rules));
    }
    if let Some(item) = ty.strip_suffix('?') {
        return format!("{}?", name(item, rules));
    }
    if let Some(item) = ty.strip_suffix("[]") {
        return crate::form::list_name(item, rules);
    }
    if let Some(item) = entry(ty) {
        return format!("map<{}>", name(item, rules));
    }
    match rule_id(ty) {
        Some(id) => match rules[id].fields.get("#item") {
            Some(item) if &*rules[id].name == "list" => crate::form::list_name(item, rules),
            _ => owned(&rules[id].name),
        },
        None => ty.to_owned(),
    }
}

fn fault(
    input: Val,
    ty: &str,
    rules: &[Rule],
    depth: usize,
    path: &str,
    found: &mut Vec<Failure>,
    decode: bool,
) {
    if found.len() >= MAX_FAILURES || ty.ends_with('?') && matches!(input, Val::Null) {
        return;
    }
    if input.is_private() && ty.trim_end_matches('?') != "any" {
        found.push(Failure {
            path: path.to_owned(),
            expected: name(ty, rules),
            code: "KS_PRIVATE".into(),
            fields: vec![],
            rule: "",
            message: String::new(),
        });
        return;
    }
    let (ty, input) = match ty.strip_prefix("hidden ") {
        Some(inner) => (inner, input.reveal()),
        None => (ty, input),
    };
    let report = |found: &mut Vec<Failure>, expected: String, code: String| {
        found.push(Failure {
            path: path.to_owned(),
            expected,
            code,
            fields: vec![],
            rule: "",
            message: String::new(),
        });
    };
    // A list of declared records names each element that fails.
    let elements = |items: &mut dyn Iterator<Item = &Val>, item: &str, found: &mut Vec<Failure>| {
        for (at, element) in items.enumerate() {
            if found.len() >= MAX_FAILURES {
                break;
            }
            let path = format!("{path}[{at}]");
            fault(
                element.clone(),
                item,
                rules,
                depth + 1,
                &path,
                found,
                decode,
            );
        }
    };
    if let Some(item) = ty.strip_suffix("[]")
        && let Val::List(items) = &input
    {
        match depth >= 48 {
            true => report(found, name(ty, rules), "KS_RESOURCE_LIMIT".into()),
            false => elements(&mut items.iter(), item, found),
        }
        return;
    }
    // Each value of a map fails at its place: a key is data, and a path
    // carries none.
    if let Some(item) = entry(ty)
        && let Val::Map(items) = &input
    {
        match depth >= 48 {
            true => report(found, name(ty, rules), "KS_RESOURCE_LIMIT".into()),
            false => elements(&mut items.values(), item, found),
        }
        return;
    }
    let Some(rule) = rule_id(ty).map(|id| &rules[id]) else {
        if let Err(code) = input.coerce(ty) {
            report(found, name(ty, rules), code);
        }
        return;
    };
    // A declared list names each element that fails, like `T[]` above.
    if rule.base == "list"
        && depth < 48
        && let (Val::List(items), Some(item)) = (&input, rule.fields.get("#item"))
    {
        let before = found.len();
        elements(&mut items.iter(), item, found);
        // With every element good, the list breaks its own rule or none.
        if found.len() > before {
            return;
        }
    }
    if rule.base == "dict"
        && depth < 48
        && let (Val::Map(items), Some(item)) = (&input, rule.fields.get("#item"))
    {
        return elements(&mut items.values(), item, found);
    }
    // A union fails as the member the value is, or at the field naming it.
    if rule.base == "union"
        && depth < 48
        && let Val::Map(items) = &input
    {
        match rule.member(items, items.member(), rules) {
            Ok(kind) => return fault(input.clone(), kind, rules, depth, path, found, decode),
            Err(code) => {
                let path = match (rule.text.first(), path) {
                    (None, _) => path.to_owned(),
                    (Some(key), "") => owned(key),
                    (Some(key), _) => format!("{path}.{key}"),
                };
                let expected = match rule.text.is_empty() {
                    true => owned(&rule.name),
                    false => "string".to_owned(),
                };
                found.push(Failure {
                    path,
                    expected,
                    code: code.into(),
                    fields: vec![],
                    rule: "",
                    message: String::new(),
                });
            }
        }
        return;
    }
    // A tagged enum's fields are its variants, so it fails as a whole.
    if rule.fields.keys().all(|key| key.starts_with('#'))
        || matches!(rule.base, "tagged" | "union")
        || depth >= 48
    {
        if let Err(code) = rule.validate(input.clone(), rules, depth, decode) {
            let broke = rule.broke(&input).filter(|_| code == "KS_REFINEMENT");
            // Asking which part broke drops failures of its own.
            crate::memory::mark();
            report(found, name(ty, rules), code);
            if let (Some((broke, message)), Some(last)) = (broke, found.last_mut()) {
                last.rule = broke;
                last.message = owned(message);
            }
        }
        return;
    }
    let items = match input.coerce(rule.base) {
        Ok(Val::Map(items)) => items,
        Ok(_) => return report(found, name(ty, rules), "KS_TYPE".into()),
        Err(code) => return report(found, name(ty, rules), code),
    };
    if rule.foreign(&items) {
        return report(found, name(ty, rules), "KS_HIDDEN".into());
    }
    for (key, kind) in rule.fields.iter() {
        if found.len() >= MAX_FAILURES {
            return;
        }
        let path = match path {
            "" => owned(key),
            _ => format!("{path}.{key}"),
        };
        if items
            .get(key.as_str())
            .is_some_and(|raw| rule.unsealed(key, raw))
        {
            found.push(Failure {
                path,
                expected: name(kind, rules),
                code: "KS_HIDDEN".into(),
                fields: vec![],
                rule: "",
                message: String::new(),
            });
            continue;
        }
        let (mark, own) = rule.mark();
        let supplied = items.contains_key(key.as_str()) && rule.private(key).is_some();
        if supplied && !own && !rule.vouched(&items) {
            found.push(Failure {
                path,
                expected: name(kind, rules),
                code: "KS_PRIVATE".into(),
                fields: vec![],
                rule: "",
                message: String::new(),
            });
            continue;
        }
        // The type's own covered value was checked when it was marked.
        if items.proof() == mark
            && rule.private(key) == Some(true)
            && items.get(key.as_str()).is_some_and(Val::is_private)
        {
            continue;
        }
        match items.get(key.as_str()) {
            None if rule.optional.contains(key) => {}
            // An explicit null is as good as an absent optional field.
            Some(Val::Null) if kind.ends_with('?') => {}
            None => found.push(Failure {
                path,
                expected: name(kind, rules),
                code: "KS_FIELD".into(),
                fields: vec![],
                rule: "",
                message: String::new(),
            }),
            Some(raw) if raw.ty() == kind.trim_end_matches('?') || kind == "any" => {}
            // Report an optional field's declared type, not its nullable read.
            Some(raw) => {
                let kind = match rule.optional.contains(key) {
                    true => kind.trim_end_matches('?'),
                    false => kind,
                };
                fault(raw.clone(), kind, rules, depth + 1, &path, found, decode);
            }
        }
    }
    // Rules join the report beside the field failures, on the struct's path.
    let broken = rule.broken(&items, |key| {
        let kind = rule.fields.get(key)?;
        match items.get(key) {
            None => rule.optional.contains(key).then_some(Val::Null),
            Some(raw) => {
                let null = matches!(raw, Val::Null) && kind.ends_with('?');
                match null {
                    true => Some(Val::Null),
                    false => dropped(Rule::kind(kind, raw.clone(), rules, depth, decode)),
                }
            }
        }
    });
    for (fields, message) in broken {
        if found.len() >= MAX_FAILURES {
            break;
        }
        found.push(Failure {
            fields: fields.into_iter().map(str::to_owned).collect(),
            path: path.to_owned(),
            expected: owned(&rule.name),
            code: "KS_REFINEMENT".into(),
            rule: "",
            message: owned(message),
        });
    }
}

/// What a check gave, where a failure only says no. It takes the mark that a
/// limit of one call may have left, so that no later limit passes for it.
pub(crate) fn dropped<T>(checked: Result<T, String>) -> Option<T> {
    let value = checked.ok();
    crate::memory::mark();
    value
}

/// The `Refine` instruction. A checked variant record is what a variant's
/// construction produces, so its result carries the constructed mark.
/// `after` is `before` with a field or an item of it written. A write takes
/// the mark off every map on its path, so a struct loses its word that its
/// private fields are its own. Gives that back where `before` had the mark of
/// the very type that stands there, which is the type whose field names the
/// write was allowed by. A value that came to be written through another type
/// has no such mark to get back.
pub fn reproof(rules: &[Rule], k: usize, before: &Val, after: Val) -> Val {
    let (Val::Map(old), Val::Map(new)) = (before, &after) else {
        return after;
    };
    let rule = &rules[k];
    if old.same(new) || rule.base != "map" {
        return after;
    }
    let mut changed = Vec::new();
    for (key, kind) in rule.fields.iter() {
        if let (Some(was), Some(is)) = (old.get(key.as_str()), new.get(key.as_str()))
            && let Some(kept) = reproof_kind(rules, kind, was, is)
        {
            changed.push((owned(key), kept));
        }
    }
    let mut new = new.clone();
    if !changed.is_empty() {
        let written = new.written().cloned();
        let map = new.make_mut();
        for (key, value) in changed {
            map.insert(key, value);
        }
        new = new.with_written(written);
    }
    let (mark, _) = rule.mark();
    if mark != 0 && old.proof() == mark {
        new = new.with_mark(mark);
    }
    Val::Map(new)
}

/// What stands where `kind` is declared, if a struct in it gets its mark back.
fn reproof_kind(rules: &[Rule], kind: &str, before: &Val, after: &Val) -> Option<Val> {
    let kind = kind.trim_end_matches('?');
    let (item, id) = match within(kind) {
        Some(item) => (Some(item), None),
        None => {
            let id = rule_id(kind)?;
            (
                rules[id].fields.get("#item").map(|item| &item[..]),
                Some(id),
            )
        }
    };
    match (item, before, after) {
        (Some(item), Val::List(old), Val::List(new)) => {
            let mut kept = new.clone();
            let mut any = false;
            for (at, (was, is)) in old.iter().zip(new.iter()).enumerate() {
                if let Some(value) = reproof_kind(rules, item, was, is) {
                    kept.make_mut()[at] = value;
                    any = true;
                }
            }
            any.then_some(Val::List(kept))
        }
        (Some(item), Val::Map(old), Val::Map(new)) => {
            let mut kept = new.clone();
            let mut any = false;
            for (key, is) in new.iter() {
                if let Some(was) = old.get(key.as_str())
                    && let Some(value) = reproof_kind(rules, item, was, is)
                {
                    kept.make_mut().insert(key.clone(), value);
                    any = true;
                }
            }
            any.then_some(Val::Map(kept))
        }
        (None, Val::Map(old), Val::Map(new)) if !old.same(new) => {
            let kept = reproof(rules, id?, before, after.clone());
            let changed = matches!(&kept, Val::Map(k) if !k.same(new));
            changed.then_some(kept)
        }
        _ => None,
    }
}

pub fn refine(
    rules: &[Rule],
    k: usize,
    input: Val,
    nullable: bool,
    choice: bool,
) -> Result<Val, String> {
    let rule = &rules[k];
    let checked = rule.check(input, nullable, choice, rules)?;
    Ok(match checked {
        Val::Map(items) if rule.fields.contains_key("#tag") => Val::Map(items.with_mark(TAGGED)),
        other => other,
    })
}
