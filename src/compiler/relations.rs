//! Step 19: a relation between two block-declared models. A library exports a
//! generic record, such as `HasMany<T>`, and lists `relation` in its
//! `FieldType`. A field `posts: HasMany<Post>` then describes the other model
//! and the one field there that holds this model's ID. `ManyToMany<Tag>` links
//! through a table that holds both IDs. `BelongsTo<Author>` is the other side:
//! the one record that a field of this model holds the ID of. The library
//! decides what to query; the compiler never adds a query of its own.
use super::*;
use crate::syntax::{FIELD_TYPE, Modifier};

/// The suffix of the function that builds a model whose relations name no
/// further model, so two models can name each other. No source can spell it.
pub(crate) const PLAIN: &str = ".@plain";

/// The generic record whose rows are linked by a table of ID pairs.
const MANY_TO_MANY: &str = "ManyToMany";

/// The generic record whose one row this model's own field names.
const BELONGS_TO: &str = "BelongsTo";

fn refuse<T>(at: Span, text: &str) -> Result<T> {
    Err(err("KS_RELATION", at, text))
}

/// The hidden tables by library and name, each with the relations that use it
/// as (model, other model), and the pairs joined by a declared link model.
#[derive(Default)]
pub(super) struct Links {
    hidden: HashMap<(usize, String), Vec<(usize, usize)>>,
    declared: HashSet<(usize, usize, usize)>,
}

/// The name a library gives the hidden table: both columns, in order.
fn table(one: &str, other: &str) -> String {
    let (one, other) = (column(one), column(other));
    if one < other {
        format!("{one}_{other}")
    } else {
        format!("{other}_{one}")
    }
}

/// What a relation's parentheses say, each with its place.
#[derive(Default)]
struct Options<'a> {
    by: Option<(&'a str, Span)>,
    through: Option<&'a Expr>,
}

impl<'a> Options<'a> {
    fn read(options: &[&'a Modifier], many: bool) -> Result<Self> {
        let mut found = Self::default();
        for option in options {
            let at = (option.start, option.end);
            let value = &option.args[0].value;
            let again = match option.name.as_str() {
                "by" => {
                    let Some((word, start)) = queries::dotted(value) else {
                        let text = text!("Write the field as in by: .author");
                        return Err(err("KS_ARGUMENT", span(value), text));
                    };
                    let by = (word, (start, start + word.len()));
                    found.by.replace(by).is_some()
                }
                "through" if many => found.through.replace(value).is_some(),
                _ => return Err(err("KS_ARGUMENT", at, text!("Unknown relation option"))),
            };
            if again {
                return Err(err("KS_DUPLICATE", at, text!("Duplicate relation option")));
            }
        }
        Ok(found)
    }
}

/// `BlogPost` in snake case: `blog_post`, as a link column and in a table name.
pub(crate) fn column(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut text = String::new();
    for (i, c) in chars.iter().enumerate() {
        let starts = c.is_ascii_uppercase()
            && i > 0
            && chars[i - 1] != '_'
            && (!chars[i - 1].is_ascii_uppercase()
                || chars.get(i + 1).is_some_and(char::is_ascii_lowercase));
        if starts {
            text.push('_');
        }
        text.push(c.to_ascii_lowercase());
    }
    text
}

/// Which value a copy of a model's rule is for.
#[derive(Clone, Copy, PartialEq)]
enum Copy {
    /// Written in code, or a record that code gives.
    Opened,
    /// A result that nothing vouches for.
    Held,
    /// A result of a package with the right to read rows.
    Row,
}

impl Context<'_> {
    /// The generic record's ID and the model it names, when a field of this
    /// kind is a relation of the library `owner`.
    pub(super) fn related(&self, owner: usize, kind: &str) -> Option<(usize, usize)> {
        let kind = kind.strip_prefix("hidden ").unwrap_or(kind);
        let (gid, args) = self.instance_view(kind)?;
        let types = self.lookup(owner, FIELD_TYPE)?;
        let asks = |d: &Refinement| d.optional.iter().any(|name| name == "relation");
        let [target] = args.as_slice() else {
            return None;
        };
        (self.owner_of(gid) == owner && asks(self.declarations[types]))
            .then_some((gid, rule_id(target).filter(|_| !target.ends_with('?'))?))
    }

    /// Whether a field of this kind is a relation of the library that
    /// declared the model. The rows it names are not the record's own data.
    pub(super) fn is_relation(&self, record: usize, kind: &str) -> bool {
        let name = &self.declarations[record].name;
        exposure::library(&self.modules[self.owner_of(record)], name)
            .is_some_and(|library| self.related(library, kind).is_some())
    }

    /// The relation fields of the model `record`.
    pub(super) fn relations(&self, record: usize) -> Vec<String> {
        let fields = &self.program.rules[record].fields;
        let held = fields
            .iter()
            .filter(|(_, kind)| self.is_relation(record, kind));
        held.map(|(name, _)| name.clone()).collect()
    }

    /// The rule for a record that comes back from its library: a copy of
    /// `record` that may lack its relations, as a `Self` argument does. The
    /// record's type and every other check still need them, so data from
    /// outside is refused without one, and reading one that is not there
    /// fails.
    pub(super) fn returned(&mut self, record: usize) -> usize {
        if let Some(&(_, copy)) = self.returned.iter().find(|(id, _)| *id == record) {
            return copy;
        }
        let relations = self.relations(record);
        let mut copy = record;
        if !relations.is_empty() {
            let mut rule = self.program.rules[record].clone();
            rule.optional.extend(relations);
            copy = self.program.rules.len();
            self.program.rules.push(rule);
        }
        self.returned.push((record, copy));
        copy
    }

    /// Whether `id` is the rule of a model with a hidden field, or a copy.
    pub(super) fn closed(&self, id: usize) -> bool {
        crate::values::closed_shape(self.program.rules[id].shape)
    }

    /// Whether data cannot become a value of the rule `id` itself.
    pub(super) fn takes_no_data(&self, id: usize) -> bool {
        let text = &self.program.rules[id].text;
        text.iter().any(|entry| entry.starts_with("sealed "))
    }

    /// The copy of the rule `id` for a value that the library returns or that
    /// code writes: at every depth it takes a model with a hidden field, and
    /// marks it with that model's shape.
    pub(super) fn opened(&mut self, id: usize) -> usize {
        self.copied(id, Copy::Opened)
    }

    /// `opened`, for what a package with the right to read rows returns: a
    /// row may hold its `private set` fields as the table has them.
    pub(super) fn row(&mut self, id: usize) -> usize {
        self.copied(id, Copy::Row)
    }

    /// The same for the result of a function whose library has not the right
    /// to read rows: each hidden field has to hold a hidden value already.
    pub(super) fn held(&mut self, id: usize) -> usize {
        self.copied(id, Copy::Held)
    }

    fn copied(&mut self, id: usize, kind: Copy) -> usize {
        if !self.reaches_marked(id, kind == Copy::Row, &mut HashSet::new()) {
            return id;
        }
        // The kinds of copy are told apart by the key.
        let key = |id: usize| match kind {
            Copy::Opened => id,
            Copy::Held => !id,
            Copy::Row => id | 1 << (usize::BITS - 2),
        };
        if let Some(&(_, copy)) = self.opened.iter().find(|(from, _)| *from == key(id)) {
            return copy;
        }
        // Reserve the ID first, so a field naming this rule again ends.
        let copy = self.program.rules.len();
        self.program.rules.push(instances::placeholder());
        self.opened.push((key(id), copy));
        self.opened.push((key(copy), copy));
        let mut rule = self.program.rules[id].clone();
        let word = match kind {
            Copy::Held => "held",
            _ => "open",
        };
        let set = rule.text.iter().any(|entry| entry.starts_with("set "));
        for entry in &mut rule.text {
            if let Some(field) = entry.strip_prefix("sealed ") {
                *entry = format!("{word} {field}");
            }
        }
        if set && kind == Copy::Row {
            rule.text.push("#row".into());
        }
        for field in rule.fields.values_mut() {
            if let Some((start, end, held)) = named_rule(field) {
                let to = self.copied(held, kind);
                field.replace_range(start..end, &to.to_string());
            }
        }
        self.program.rules[copy] = rule;
        copy
    }

    /// Whether the rule `id` holds a model with a hidden field at any depth,
    /// or for a row one with a `private set` field.
    fn reaches_marked(&self, id: usize, row: bool, seen: &mut HashSet<usize>) -> bool {
        seen.insert(id)
            && (self.takes_no_data(id)
                || self.program.rules.get(id).is_some_and(|rule| {
                    row && rule.text.iter().any(|entry| entry.starts_with("set "))
                        || rule.fields.values().any(|kind| {
                            named_rule(kind)
                                .is_some_and(|(.., held)| self.reaches_marked(held, row, seen))
                        })
                }))
    }

    /// The rule of `Paged<Self>` whose records of the model `record` follow
    /// the rule `copy`, at every depth its fields hold one.
    pub(super) fn returned_instance(&mut self, id: usize, record: usize, copy: usize) -> usize {
        let view = records::View::Returned(record);
        if let Some(&(.., made)) = self.views.iter().find(|v| (v.0, v.1) == (id, view)) {
            return made;
        }
        // Reserve the ID first, so a field naming this instance again ends.
        let made = self.program.rules.len();
        self.program.rules.push(instances::placeholder());
        self.views.push((id, view, made));
        let mut rule = self.program.rules[id].clone();
        for kind in rule.fields.values_mut() {
            let Some(at) = kind.find('#') else {
                continue;
            };
            let digits = &kind[at + 1..];
            let end = digits.find(|c: char| !c.is_ascii_digit());
            let digits = &digits[..end.unwrap_or(digits.len())];
            let Ok(held) = digits.parse::<usize>() else {
                continue;
            };
            let base = self.program.rules[held].base;
            let to = if held == record {
                copy
            } else if self.instance_of.contains_key(&held) || matches!(base, "list" | UNION) {
                self.returned_instance(held, record, copy)
            } else {
                continue;
            };
            kind.replace_range(at + 1..at + 1 + digits.len(), &to.to_string());
        }
        self.program.rules[made] = rule;
        made
    }

    /// The rule of `list<Self>` whose items follow the rule `copy`.
    pub(super) fn returned_list(&mut self, list: usize, copy: usize) -> usize {
        let item = format!("#{copy}");
        let rules = &mut self.program.rules;
        let made = |r: &Rule| r.base == "list" && r.fields.get("#item") == Some(&item);
        rules.iter().position(made).unwrap_or_else(|| {
            let mut rule = rules[list].clone();
            rule.fields.insert("#item".into(), item);
            rules.push(rule);
            rules.len() - 1
        })
    }

    /// Let the relations of `record` be absent from a copy that only checks
    /// what a result sends out.
    pub(super) fn send_without_relations(&self, record: usize, rule: &mut Rule) {
        if self
            .declarations
            .get(record)
            .is_none_or(|d| d.spans.is_empty())
        {
            return;
        }
        let relations = self.relations(record).into_iter();
        let kept = relations.filter(|name| rule.fields.contains_key(name));
        let kept: Vec<_> = kept.collect();
        rule.optional.extend(kept);
    }
}

impl Compiler<'_, '_> {
    /// `{kind, by, model}` for a relation field of the model `record`, and also
    /// `{to, through}` for many to many. A model is null while building the
    /// other side of a relation, which ends the chain.
    #[inline(never)]
    pub(super) fn relation(
        &self,
        owner: usize,
        kind: &str,
        record: Option<&str>,
        options: &[&Modifier],
        at: Span,
    ) -> Result<Option<Expr>> {
        let Some((gid, target)) = self.cx.related(owner, kind) else {
            return Ok(None);
        };
        let kind = &self.cx.declarations[gid].name;
        let many = kind == MANY_TO_MANY;
        let options = Options::read(options, many)?;
        let module = self.partner(owner, target, at)?;
        let types = &self.cx.type_ids[self.module];
        if kind == BELONGS_TO {
            return self.belongs_to(module, target, record, &options, at);
        }
        let own = record.and_then(|record| types.get(format!("{record}.Id").as_str()));
        let (Some(record), Some(&own)) = (record, own) else {
            return refuse(
                at,
                text!("A model with a relation needs a field of the library's Id type"),
            );
        };
        let expr = |kind| Expr {
            kind,
            start: at.0,
            end: at.1,
        };
        let text = |text: &str| expr(E::Str(text.into()));
        let mut fields = vec![("kind".into(), text(kind))];
        // The fields the IDs come from, so a library with another primary key
        // can refuse.
        let key = |module: usize, id: usize| {
            exposure::key_field(&self.cx.modules[module], self.cx.declarations[id])
        };
        let this = types.get(record).copied();
        if let Some(key) = this.and_then(|id| key(self.module, id)) {
            fields.push(("key".into(), text(key)));
        }
        if let Some(key) = key(module, target).filter(|_| many) {
            fields.push(("toKey".into(), text(key)));
        }
        if many {
            let name = self.cx.declarations[target].name.as_str();
            let Some(&other) = self.cx.type_ids[module].get(format!("{name}.Id").as_str()) else {
                return refuse(
                    at,
                    text!("The other model needs a field of the library's Id type"),
                );
            };
            if let Some(through) = options.through {
                let at = span(through);
                let link = self.link_model(through)?;
                let place = self.partner(owner, link, at)?;
                let by = self.linking(place, link, own, options.by, None, false, at)?;
                let to = self.linking(place, link, other, None, Some(by), false, at)?;
                fields.push(("by".into(), text(by)));
                fields.push(("to".into(), text(to)));
                fields.push(("through".into(), expr(self.plain_model(place, link, at)?)));
            } else {
                if let Some((_, at)) = options.by {
                    return refuse(at, text!("Name the link model too, as in through: PostTag"));
                }
                let (by, to) = (column(record), column(name));
                self.claim_link(&table(record, name), record, at)?;
                // Other relations over the same hidden table would share its rows.
                if by == to || !this.is_some_and(|this| self.alone(owner, this, target)) {
                    return refuse(
                        at,
                        text!(
                            "Another relation uses this hidden link table, or its other side has a link model. Declare a link model and write through: PostTag"
                        ),
                    );
                }
                fields.push(("by".into(), text(&by)));
                fields.push(("to".into(), text(&to)));
            }
        } else {
            let by = self.linking(module, target, own, options.by, None, true, at)?;
            fields.push(("by".into(), text(by)));
            // The field holds IDs of other models too, so the library must also
            // match the model.
            let held = &self.cx.program.rules[target].fields[by];
            if let Some(label) = self.cx.id_label(held, own) {
                fields.push(("target".into(), text(label)));
            }
        }
        let model = self.plain_model(module, target, at)?;
        fields.push(("model".into(), expr(model)));
        Ok(Some(expr(E::Map(fields, vec![]))))
    }

    /// `{kind, by, toKey, model}` for `author: BelongsTo<Author>`, with this
    /// model's own field that holds the other one's ID.
    fn belongs_to(
        &self,
        module: usize,
        target: usize,
        record: Option<&str>,
        options: &Options,
        at: Span,
    ) -> Result<Option<Expr>> {
        let other = self.cx.declarations[target];
        let id = self.cx.type_ids[module].get(format!("{}.Id", other.name).as_str());
        let own = record.and_then(|record| self.cx.type_ids[self.module].get(record));
        let (Some(&id), Some(&own)) = (id, own) else {
            return refuse(
                at,
                text!("The other model needs a field of the library's Id type"),
            );
        };
        let by = match self.linking(self.module, own, id, options.by, None, false, at) {
            Ok(by) => by,
            Err(_) if options.by.is_none() => {
                let text = format!(
                    "This model needs one field of the type {0}.Id. With several, name one, as in by: .author_id",
                    other.name
                );
                return refuse(at, &text);
            }
            Err(e) => return Err(e),
        };
        let expr = |kind| Expr {
            kind,
            start: at.0,
            end: at.1,
        };
        let mut fields = vec![
            ("kind".into(), expr(E::Str(BELONGS_TO.into()))),
            ("by".into(), expr(E::Str(by.into()))),
        ];
        if let Some(key) = exposure::key_field(&self.cx.modules[module], other) {
            fields.push(("toKey".into(), expr(E::Str(key.into()))));
        }
        fields.push(("model".into(), expr(self.plain_model(module, target, at)?)));
        Ok(Some(expr(E::Map(fields, vec![]))))
    }

    /// `{table, key}` of the model whose ID a field of this type holds, for a
    /// library that asks for `references`.
    #[inline(never)]
    pub(super) fn references(&self, owner: usize, kind: &str) -> Option<E> {
        let id = rule_id(kind.trim_end_matches('?'))?;
        let name = self.cx.model_id(id)?.strip_suffix(".Id")?;
        let module = self.cx.owner_of(id);
        let place = &self.cx.modules[module];
        let record = *self.cx.type_ids[module].get(name)?;
        let key = exposure::key_field(place, self.cx.declarations[record])?;
        let table = self.table_of(owner, module, name)?;
        let text = |value: &str| Expr {
            kind: E::Str(value.into()),
            start: self.at.0,
            end: self.at.1,
        };
        let mut fields = vec![("table".into(), text(&table)), ("key".into(), text(key))];
        // Where the other model says it is, so that the library can refuse a
        // reference into another database.
        if let Some(name) = self.database_of(module, name) {
            fields.push(("database".into(), text(&name)));
        }
        Some(E::Map(fields, vec![]))
    }

    /// The module of a model the same library declares.
    fn partner(&self, owner: usize, model: usize, at: Span) -> Result<usize> {
        let Some((module, _)) = self.record_model(model) else {
            return refuse(at, text!("A relation names another model"));
        };
        let name = &self.cx.declarations[model].name;
        if exposure::library(&self.cx.modules[module], name) != Some(owner) {
            return refuse(at, text!("Both models of a relation need the same library"));
        }
        Ok(module)
    }

    /// The model `through:` names, `PostTag` or `models.PostTag`.
    fn link_model(&self, value: &Expr) -> Result<usize> {
        let name = match &value.kind {
            E::Name(name) => name.clone(),
            E::Property(alias, name, false, _) => match &alias.kind {
                E::Name(alias) => format!("{alias}.{name}"),
                _ => String::new(),
            },
            _ => String::new(),
        };
        if name.is_empty() {
            let text = text!("Write the link model as in through: PostTag");
            return Err(err("KS_ARGUMENT", span(value), text));
        }
        let kind = self.cx.checked_type(self.module, &name, span(value))?;
        rule_id(&kind).map_or_else(
            || refuse(span(value), text!("A relation names another model")),
            Ok,
        )
    }

    /// The models a field typed `Post.Id | Video.Id` can name, for a library
    /// that asks for `targets` and whose relations say which one they match.
    #[inline(never)]
    pub(super) fn targets(&self, owner: usize, union: usize, at: Span) -> Result<Vec<String>> {
        let optional = |name: &str, field: &str| {
            let id = self.cx.lookup(owner, name)?;
            let decl = self.cx.declarations[id];
            let kind = decl.members.iter().find(|(n, _)| n == field);
            kind.filter(|_| decl.optional.iter().any(|n| n == field))
                .map(|(_, kind)| kind.trim_end_matches('?'))
        };
        let relation = optional(FIELD_TYPE, "relation");
        if optional(FIELD_TYPE, "targets").is_none()
            || relation.and_then(|kind| optional(kind, "target")).is_none()
        {
            return refuse(
                at,
                text!("This library cannot store the ID of one of several models"),
            );
        }
        let mut found = vec![];
        for member in self.cx.program.rules[union].fields.values() {
            let model = self.cx.held_id(member).and_then(|id| {
                let name = self.cx.model_id(id)?.strip_suffix(".Id")?;
                let module = self.cx.owner_of(id);
                self.cx.type_ids[module].get(name).map(|&model| (id, model))
            });
            let Some((id, model)) = model else {
                return refuse(at, text!("Each part names the Id of a model"));
            };
            self.partner(owner, model, at)?;
            let label = self.cx.id_label(&format!("#{union}"), id);
            found.push(label.unwrap_or_default().to_owned());
        }
        Ok(found)
    }

    /// The field of `model` typed as the ID `id`: the one named by `by`, else
    /// the only one apart from `taken`. A model's own key is no link. With
    /// `shared`, a field that holds the ID of one of several models counts.
    #[allow(clippy::too_many_arguments)]
    fn linking(
        &self,
        module: usize,
        model: usize,
        id: usize,
        by: Option<(&str, Span)>,
        taken: Option<&str>,
        shared: bool,
        at: Span,
    ) -> Result<&str> {
        let key = exposure::key_field(&self.cx.modules[module], self.cx.declarations[model]);
        let mut links = self.cx.program.rules[model]
            .fields
            .iter()
            .filter(|(_, kind)| {
                rule_id(kind) == Some(id) || shared && self.cx.id_label(kind, id).is_some()
            })
            .map(|(field, _)| field.as_str())
            .filter(|&field| Some(field) != key && Some(field) != taken);
        if let Some((by, at)) = by {
            return links.find(|&field| field == by).map_or_else(
                || refuse(at, text!("This is no field of the linked model's Id type")),
                Ok,
            );
        }
        match (links.next(), links.next()) {
            (Some(field), None) => Ok(field),
            (None, _) => refuse(
                at,
                text!("The other model needs a field of this model's Id type"),
            ),
            _ => refuse(
                at,
                text!("Several fields hold this model's Id. Name one, as in by: .author"),
            ),
        }
    }

    /// Every relation of the program that uses a hidden table, and each pair
    /// of models a declared link model joins.
    fn links(&self) -> &Links {
        self.cx.links.get_or_init(|| {
            let mut found = Links::default();
            for (module, types) in self.cx.type_ids.iter().enumerate() {
                for (&name, &id) in types {
                    let Some(owner) = exposure::library(&self.cx.modules[module], name) else {
                        continue;
                    };
                    for (field, kind) in &self.cx.program.rules[id].fields {
                        let Some((gid, target)) = self.cx.related(owner, kind) else {
                            continue;
                        };
                        if self.cx.declarations[gid].name != MANY_TO_MANY {
                            continue;
                        }
                        let through = exposure::field_child(&self.cx.modules[module], name, field)
                            .is_some_and(|c| c.modifiers.iter().any(|m| m.name == "through"));
                        if through {
                            found.declared.insert((owner, id, target));
                        } else {
                            let table = table(name, &self.cx.declarations[target].name);
                            let users = found.hidden.entry((owner, table)).or_default();
                            users.push((id, target));
                        }
                    }
                }
            }
            found
        })
    }

    /// Whether the hidden table from `own` to `target` holds this relation
    /// and its other side only.
    fn alone(&self, owner: usize, own: usize, target: usize) -> bool {
        let links = self.links();
        let key = (
            owner,
            table(
                &self.cx.declarations[own].name,
                &self.cx.declarations[target].name,
            ),
        );
        let users = links.hidden.get(&key).map_or(&[][..], Vec::as_slice);
        let same = users.iter().filter(|&&u| u == (own, target)).count();
        let back = users.iter().filter(|&&u| u == (target, own)).count();
        // The other side reads a declared link model, so the two disagree,
        // unless this model has a relation by one as well.
        let split = back == 0
            && links.declared.contains(&(owner, target, own))
            && !links.declared.contains(&(owner, own, target));
        same <= 1 && back <= 1 && same + back == users.len() && !split
    }

    /// The model a relation reads, without its own relations' models.
    fn plain_model(&self, module: usize, model: usize, at: Span) -> Result<E> {
        if self.function.is_some_and(|f| f.name.ends_with(PLAIN)) {
            return Ok(E::Null);
        }
        let name = &self.cx.declarations[model].name;
        let call = Expr {
            kind: self.plain_name(module, name, at)?,
            start: at.0,
            end: at.1,
        };
        Ok(E::Call(Box::new(call), vec![]))
    }

    /// The function that builds a model without its relations' models.
    fn plain_name(&self, module: usize, name: &str, at: Span) -> Result<E> {
        let plain = format!("{name}{PLAIN}");
        if module == self.module {
            return Ok(E::Name(plain));
        }
        let imports = &self.cx.modules[self.module].imports;
        let (alias, _) = imports.iter().find(|&(_, &m)| m == module).ok_or_else(|| {
            err(
                "KS_RELATION",
                at,
                text!("Import the file that declares the other model"),
            )
        })?;
        let alias = Expr {
            kind: E::Name(alias.clone()),
            start: at.0,
            end: at.1,
        };
        Ok(E::Property(Box::new(alias), plain, false, at.0))
    }
}

/// The rule that a field's kind names, and where its number stands.
fn named_rule(kind: &str) -> Option<(usize, usize, usize)> {
    let start = kind.find('#')? + 1;
    let digits = &kind[start..];
    let end = digits.find(|c: char| !c.is_ascii_digit());
    let end = start + end.unwrap_or(digits.len());
    Some((start, end, kind[start..end].parse().ok()?))
}
