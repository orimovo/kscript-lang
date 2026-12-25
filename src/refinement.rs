// A rule is data only. The same code checks constants and dynamic inputs in
// both backends. Values keep the representation of their base type.
use crate::{
    gc::{MEMBER, Shared, TAGGED},
    values::{Val, ordered},
};
use std::collections::{BTreeMap, BTreeSet};

// Source names never contain '#'. A numeric ID refers to one declaration
// in one module, even when multiple imports use the same type name.
pub fn rule_id(t: &str) -> Option<usize> {
    t.trim_end_matches('?').strip_prefix('#')?.parse().ok()
}

/// The key of a function signature's result among its parameter keys.
pub const RESULT: &str = "#result";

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
    /// `hidden: true`: every checked value of this type is covered.
    pub hidden: bool,
    /// A struct's cross-field rules as postfix terms, each ended by `;`. A
    /// `rule match` is its lines between `,` terms: a test and `?`, then `+`
    /// and a `*field` for each required field, or `-` to refuse. A rule that
    /// starts with `~field` or `^field` runs only when the record holds that
    /// field, for `~` also with a value. A `"` term is what the rule says when
    /// it fails.
    ///
    /// Of any other type: `~id` and `?id`, the functions of `tidy` and `check`,
    /// and `"min=` with what that rule says.
    pub checks: Vec<String>,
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

/// A cross-field rule that failed: the fields it reads and its place.
struct Broken<'a> {
    names: Vec<&'a str>,
    place: usize,
    said: Option<&'a str>,
}

/// Why a value is no value of this type: the code, the rule that failed, and
/// what that says to the person who sent it.
struct Wrong {
    code: String,
    rule: &'static str,
    said: Option<String>,
}

impl Rule {
    /// The functions that a type of one value runs.
    pub fn vets(&self) -> impl Iterator<Item = usize> {
        let own = self.base != "map";
        let ids = self.checks.iter().filter(move |_| own);
        ids.filter_map(|term| term.strip_prefix(['~', '?'])?.parse().ok())
    }

    /// Follows the functions to their new numbers.
    #[allow(dead_code)]
    pub fn renumber(&mut self, ids: &[usize]) {
        if self.base == "map" {
            return;
        }
        for term in &mut self.checks {
            if let Some(id) = term
                .strip_prefix(['~', '?'])
                .and_then(|id| id.parse::<usize>().ok())
            {
                *term = format!("{}{}", &term[..1], ids[id]);
            }
        }
    }

    /// Runs the function of `tidy` or `check`, if there is one.
    fn vet(&self, mark: char, value: &Val) -> Result<Option<Val>, String> {
        if !crate::vetting::VETS {
            return Ok(None);
        }
        let id = self.checks.iter().find_map(|term| term.strip_prefix(mark));
        match id.and_then(|id| id.parse().ok()) {
            Some(id) => crate::vetting::call(id, value.clone()).map(Some),
            None => Ok(None),
        }
    }

    /// A value of one of the plain types, through every rule in its order.
    fn scalar(&self, value: Val) -> Result<Val, Wrong> {
        let stop = |code: String| Wrong {
            code,
            rule: "",
            said: None,
        };
        let fails = |rule: &'static str| {
            let mut terms = self.checks.iter().filter(|_| crate::vetting::SAYS);
            let said = terms.find_map(|term| {
                let (name, text) = term.strip_prefix('"')?.split_once('=')?;
                (name == rule).then(|| text.to_owned())
            });
            Wrong {
                code: "KS_REFINEMENT".into(),
                rule,
                said,
            }
        };
        let value = self.vet('~', &value).map_err(stop)?.unwrap_or(value);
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
            _ => return Err(stop("KS_TYPE".into())),
        };
        if self.min.is_some_and(|min| n < min) {
            return Err(fails("min"));
        }
        if self.max.is_some_and(|max| n > max) {
            return Err(fails("max"));
        }
        if let (Some(pat), Val::Str(s)) = (&self.pattern, &value)
            && !pat.1.is_match(s)
        {
            return Err(fails("pattern"));
        }
        if listed != self.one_of {
            return Err(fails(if self.one_of { "oneOf" } else { "not" }));
        }
        match self.vet('?', &value).map_err(stop)? {
            None | Some(Val::Null) => Ok(value),
            Some(said) => Err(Wrong {
                said: match said {
                    Val::Str(text) => Some(text.to_string()),
                    _ => None,
                },
                ..fails("check")
            }),
        }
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
        match plain
            .strip_suffix("[]")
            .filter(|item| rule_id(item).is_some())
        {
            Some(item) => Self::list(item, raw, rules, depth, decode),
            None => raw.coerce(kind),
        }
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
            return Err("KS_RESOURCE_LIMIT".into());
        }
        // An outermost list keeps how many items it was checked for, so adding
        // to a checked list checks what was added. Checking a value twice
        // changes nothing. Deeper lists have less nesting left, and data from
        // outside is always read in full.
        let kind = rule_id(item)
            .filter(|_| depth == 0 && !decode)
            .and_then(|id| u32::try_from(id).ok()?.checked_mul(2)?.checked_add(64))
            .map(|kind| kind + u32::from(item.ends_with('?')));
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
            // The size follows from what changed, or is measured again later.
            let mut known_size = Some(items.measured()).filter(|(size, _)| *size != 0);
            for (old, new) in items[known..].iter().zip(&checked) {
                known_size = known_size.and_then(|(size, height)| {
                    let (gone, (added, levels)) = (old.measure(1).ok()?.0, new.measure(1).ok()?);
                    Some((size - gone + added, height.max(levels + 1)))
                });
            }
            let (size, height) = known_size
                .filter(|(size, _)| *size <= crate::room::MOST)
                .unwrap_or_default();
            items.make_mut().splice(known.., checked).for_each(drop);
            items.set_measured(size, height);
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
        if self.hidden {
            return self
                .shape(input.reveal(), rules, depth, decode)
                .map(Val::hide);
        }
        self.shape(input, rules, depth, decode)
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
    fn vouched(&self, items: &Shared<BTreeMap<String, Val>, crate::runtime::Methods>) -> bool {
        let (mark, _) = self.mark();
        let proof = items.proof();
        mark != 0 && proof > 1 && (proof == mark || self.numbers[1..].contains(&i64::from(proof)))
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

    /// The field names each failing cross-field rule reads, once each and in
    /// first-read order. `field` gives a checked value, or `None` when the
    /// field failed its own check, which skips each rule that reads it. Each
    /// field is asked for once. Errors name no value, so none can leave.
    /// A chosen `rule match` line that lacks required fields names only them.
    fn broken(
        &self,
        items: &BTreeMap<String, Val>,
        field: impl Fn(&str) -> Option<Val>,
    ) -> Vec<Broken<'_>> {
        let mut broken = vec![];
        let mut read: BTreeMap<&str, Option<Val>> = BTreeMap::new();
        for (place, rule) in self.checks.split(|term| term == ";").enumerate() {
            let (rule, said) = match rule {
                [said, rest @ ..] if said.starts_with('"') => (rest, Some(&said[1..])),
                _ => (rule, None),
            };
            let place = place + 1;
            // Unknown, such as ordering a `null`, is `Val::Null` and fails.
            let mut stack: Vec<Val> = vec![];
            let mut skip = false;
            let mut names: Vec<&str> = vec![];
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
                broken.push(Broken { names, place, said });
            } else if stack.pop() != Some(Val::Bool(true)) {
                for name in rule.iter().filter_map(|term| term.strip_prefix('.')) {
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
                broken.push(Broken { names, place, said });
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
            && self.pattern.is_none();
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
        items: &BTreeMap<String, Val>,
        mark: u32,
        rules: &[Rule],
    ) -> Result<&str, &'static str> {
        let mut kinds = self.fields.values();
        if let (Some(only), 1) = (kinds.next(), self.fields.len()) {
            return Ok(only);
        }
        // No member's mark is zero.
        let known = |kind: &&String| Self::member_mark(kind, rules) == Some(mark);
        if let Some(kind) = self.fields.values().find(known) {
            return Ok(kind);
        }
        let key = self.text.first().ok_or("KS_TYPE")?;
        let Val::Str(value) = items.get(key).ok_or("KS_FIELD")? else {
            return Err("KS_TYPE");
        };
        let holds = |kind: &&String| {
            rule_id(kind)
                .and_then(|id| rules.get(id)?.fields.get(key))
                .and_then(|field| rules.get(rule_id(field)?)?.literal())
                == Some(&**value)
        };
        self.fields
            .values()
            .find(holds)
            .map(String::as_str)
            .ok_or("KS_REFINEMENT")
    }

    fn shape(&self, input: Val, rules: &[Rule], depth: usize, decode: bool) -> Result<Val, String> {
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
        // A list of a declared type is a rule of its own: its one field names
        // the element type.
        if self.base == "list" {
            let item = self.fields.get("#item").ok_or("KS_TYPE")?;
            return Self::list(item, input, rules, depth, decode);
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
                return Err("KS_RESOURCE_LIMIT".into());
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
            for (key, kind) in &self.fields {
                let Some(raw) = items.get(key) else {
                    // An absent optional field stays absent and reads as null.
                    if self.optional.contains(key) {
                        continue;
                    }
                    return Err("KS_FIELD".into());
                };
                present += 1;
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
                        .insert(key.clone(), checked);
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
                let declared = self.fields.keys().filter_map(|k| source.get_key_value(k));
                copy = Some(ordered(declared.map(|(k, v)| (k.clone(), v.clone()))));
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
        self.scalar(value).map_err(|wrong| wrong.code)
    }
}

/// One failing field of a rejected value: its path, the declared type it
/// expected and the check's code. Every part comes from declarations.
#[derive(Default)]
pub struct Failure {
    pub path: String,
    pub expected: String,
    pub code: String,
    /// The fields a failing cross-field rule reads. Empty otherwise.
    pub fields: Vec<String>,
    /// The rule that failed, such as `min` or `rule 1`, or nothing.
    pub rule: String,
    /// What the declaration says about it.
    pub message: Option<String>,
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
            ..Failure::default()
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
    match rule_id(ty) {
        Some(id) => match rules[id].fields.get("#item") {
            Some(item) if rules[id].base == "list" => crate::form::list_name(item, rules),
            _ => rules[id].name.clone(),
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
    let covered = ty.starts_with("hidden ")
        || matches!(input, Val::Hidden(_))
        || rule_id(ty).is_some_and(|id| rules[id].hidden);
    let from = found.len();
    inspect(input, ty, rules, depth, path, found, decode);
    if covered {
        // The text of a function can hold the value that it looked at.
        for failure in found[from..].iter_mut().filter(|f| f.rule == "check") {
            failure.message = None;
        }
    }
}

fn inspect(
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
            ..Failure::default()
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
            ..Failure::default()
        });
    };
    // A list of declared records names each element that fails.
    let elements = |items: &[Val], item: &str, found: &mut Vec<Failure>| {
        for (at, element) in items.iter().enumerate() {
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
            false => elements(items, item, found),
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
        elements(items, item, found);
        return;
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
                    (Some(key), "") => key.clone(),
                    (Some(key), _) => format!("{path}.{key}"),
                };
                let expected = match rule.text.is_empty() {
                    true => rule.name.clone(),
                    false => "string".to_owned(),
                };
                found.push(Failure {
                    path,
                    expected,
                    code: code.into(),
                    ..Failure::default()
                });
            }
        }
        return;
    }
    // A tagged enum's fields are its variants, so it fails as a whole.
    if rule.fields.is_empty() || matches!(rule.base, "tagged" | "union") || depth >= 48 {
        let Err(code) = rule.validate(input.clone(), rules, depth, decode) else {
            return;
        };
        let mut failure = Failure {
            path: path.to_owned(),
            expected: name(ty, rules),
            code,
            ..Failure::default()
        };
        // Which rule it was, now that one failed.
        if failure.code == "KS_REFINEMENT"
            && let Ok(value) = input.reveal().coerce(rule.base)
            && let Err(wrong) = rule.scalar(value)
        {
            failure.rule = wrong.rule.to_owned();
            failure.message = wrong.said;
        }
        found.push(failure);
        return;
    }
    let items = match input.coerce(rule.base) {
        Ok(Val::Map(items)) => items,
        Ok(_) => return report(found, name(ty, rules), "KS_TYPE".into()),
        Err(code) => return report(found, name(ty, rules), code),
    };
    for (key, kind) in &rule.fields {
        if found.len() >= MAX_FAILURES {
            return;
        }
        let path = match path {
            "" => key.clone(),
            _ => format!("{path}.{key}"),
        };
        let (mark, own) = rule.mark();
        let supplied = items.contains_key(key) && rule.private(key).is_some();
        if supplied && !own && !rule.vouched(&items) {
            found.push(Failure {
                path,
                expected: name(kind, rules),
                code: "KS_PRIVATE".into(),
                ..Failure::default()
            });
            continue;
        }
        // The type's own covered value was checked when it was marked.
        if items.proof() == mark
            && rule.private(key) == Some(true)
            && items.get(key).is_some_and(Val::is_private)
        {
            continue;
        }
        match items.get(key) {
            None if rule.optional.contains(key) => {}
            // An explicit null is as good as an absent optional field.
            Some(Val::Null) if kind.ends_with('?') => {}
            None => found.push(Failure {
                path,
                expected: name(kind, rules),
                code: "KS_FIELD".into(),
                ..Failure::default()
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
                    false => Rule::kind(kind, raw.clone(), rules, depth, decode).ok(),
                }
            }
        }
    });
    for one in broken {
        if found.len() >= MAX_FAILURES {
            break;
        }
        found.push(Failure {
            fields: one.names.into_iter().map(str::to_owned).collect(),
            path: path.to_owned(),
            expected: rule.name.clone(),
            code: "KS_REFINEMENT".into(),
            rule: format!("rule {}", one.place),
            message: one.said.map(str::to_owned),
        });
    }
}

/// The `Refine` instruction. A checked variant record is what a variant's
/// construction produces, so its result carries the constructed mark.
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

/// A bounded full-match regex subset (ASCII pattern, linear time, no
/// backtracking): literals, `.`, `[...]`, `[^...]`, `\d \w \s`, escaped
/// punctuation, groups, `|`, `* + ?` and `{m,n}`. A leading `^` and a trailing
/// `$` are accepted and ignored, since a match is always whole.
/// Limits: 256 pattern bytes, 512 instructions, repeats up to 100, nesting 16,
/// input 64K bytes. A class is a 128-bit set plus one flag for non-ASCII.
pub mod pattern {
    type R<T> = Result<T, ()>;
    const MAX: usize = 512;
    /// Longer input fails the rule, which bounds work to 64K bytes x 512 steps.
    const MAX_INPUT: usize = 1 << 16;
    // A class: bits for ASCII, and one flag for every non-ASCII character.
    type Set = (u128, bool);

    #[derive(Clone, Debug)]
    pub struct Prog {
        ops: Vec<(u8, u16, u16)>,
        sets: Vec<Set>,
    }

    struct P<'a> {
        s: &'a [u8],
        i: usize,
        g: Prog,
    }

    fn only(c: u8) -> Set {
        (1 << c, false)
    }

    fn span(set: &mut Set, lo: u8, hi: u8) {
        for c in lo..=hi {
            set.0 |= 1 << c;
        }
    }

    impl P<'_> {
        fn peek(&self) -> u8 {
            self.s.get(self.i).copied().unwrap_or(0)
        }
        fn next(&mut self) -> u8 {
            self.i += 1;
            self.s.get(self.i - 1).copied().unwrap_or(0)
        }
        fn emit(&mut self, op: u8, a: usize, b: usize) -> R<usize> {
            if self.g.ops.len() >= MAX {
                return Err(());
            }
            self.g.ops.push((op, a as u16, b as u16));
            Ok(self.g.ops.len() - 1)
        }
        fn class(&mut self, set: Set) -> R<()> {
            self.g.sets.push(set);
            self.emit(0, self.g.sets.len() - 1, 0).map(drop)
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
                for op in &mut self.g.ops[start + 1..] {
                    if op.0 == 2 || op.0 == 3 {
                        op.1 += 1;
                        op.2 += (op.0 == 2) as u16;
                    }
                }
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
        // An escape adds a class to `set`, or is a literal punctuation byte.
        fn escape(&mut self, set: &mut Set) -> R<Option<u8>> {
            let ranges: &[(u8, u8)] = match self.next() {
                b'd' => &[(b'0', b'9')],
                b'w' => &[(b'0', b'9'), (b'A', b'Z'), (b'_', b'_'), (b'a', b'z')],
                b's' => &[(b' ', b' '), (9, 13)],
                c if c.is_ascii_punctuation() => return Ok(Some(c)),
                _ => return Err(()),
            };
            ranges.iter().for_each(|&(lo, hi)| span(set, lo, hi));
            Ok(None)
        }
        fn atom(&mut self, depth: u8) -> R<()> {
            let mut set: Set = (0, false);
            match self.next() {
                b'(' => {
                    self.alt(depth + 1)?;
                    return if self.next() == b')' { Ok(()) } else { Err(()) };
                }
                b'.' => set = (!0, true),
                b'[' => {
                    let neg = self.peek() == b'^';
                    self.i += neg as usize;
                    let mut first = true;
                    while self.peek() != b']' || first {
                        first = false;
                        let mut c = self.next();
                        if c == 0 {
                            return Err(());
                        }
                        if c == b'\\' {
                            match self.escape(&mut set)? {
                                Some(e) => c = e,
                                None => continue,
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
                        span(&mut set, c, hi);
                    }
                    self.i += 1;
                    if neg {
                        set = (!set.0, true);
                    }
                }
                b'\\' => {
                    if let Some(c) = self.escape(&mut set)? {
                        set = only(c);
                    }
                }
                0 | b'*' | b'+' | b'?' | b'{' | b'^' | b'$' => return Err(()),
                c => set = only(c),
            }
            self.class(set)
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
                    let max = match self.peek() {
                        b',' => {
                            self.i += 1;
                            if self.peek() == b'}' {
                                None
                            } else {
                                Some(self.number()?)
                            }
                        }
                        _ => Some(min),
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
            let put = |g: &mut Prog| -> R<()> {
                let at = g.ops.len();
                if at + atom.len() >= MAX {
                    return Err(());
                }
                g.ops.extend(atom.iter().map(|&(op, a, b)| match op {
                    2 => (op, a + (at - start) as u16, b + (at - start) as u16),
                    3 => (op, a + (at - start) as u16, b),
                    _ => (op, a, b),
                }));
                Ok(())
            };
            for _ in 0..min {
                put(&mut self.g)?;
            }
            let mut tops = vec![];
            for _ in min..max.unwrap_or(min + 1) {
                tops.push(self.emit(2, 0, 0)?);
                put(&mut self.g)?;
                if max.is_none() {
                    let top = tops[0];
                    self.emit(3, top, 0)?;
                }
            }
            for top in tops {
                self.g.ops[top] = (2, top as u16 + 1, self.g.ops.len() as u16);
            }
            Ok(())
        }
    }

    pub fn compile(pattern: &str) -> Result<Prog, ()> {
        let mut s = pattern.as_bytes();
        if s.len() > 256 || !pattern.is_ascii() {
            return Err(());
        }
        // The match is always whole, so a leading `^` and a trailing
        // unescaped `$` change nothing. Anywhere else they are errors.
        if let [b'^', rest @ ..] = s {
            s = rest;
        }
        if let [rest @ .., b'$'] = s
            && rest.iter().rev().take_while(|&&c| c == b'\\').count() % 2 == 0
        {
            s = rest;
        }
        let mut p = P {
            s,
            i: 0,
            g: Prog {
                ops: vec![],
                sets: vec![],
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
        fn add(&self, list: &mut Vec<usize>, seen: &mut [bool], stack: &mut Vec<usize>, pc: usize) {
            stack.push(pc);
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
        pub fn is_match(&self, text: &str) -> bool {
            if text.len() > MAX_INPUT {
                return false;
            }
            let (mut cur, mut next, mut stack) = (vec![], vec![], vec![]);
            let mut seen = vec![false; self.ops.len()];
            self.add(&mut cur, &mut seen, &mut stack, 0);
            for c in text.chars() {
                seen.fill(false);
                next.clear();
                for &pc in &cur {
                    let (op, a, _) = self.ops[pc];
                    if op == 0 {
                        let (bits, other) = self.sets[a as usize];
                        if if c.is_ascii() {
                            bits >> c as u32 & 1 == 1
                        } else {
                            other
                        } {
                            self.add(&mut next, &mut seen, &mut stack, pc + 1);
                        }
                    }
                }
                std::mem::swap(&mut cur, &mut next);
            }
            cur.iter().any(|&pc| self.ops[pc].0 == 4)
        }
    }
}
