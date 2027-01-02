//! `ask email free in User.email` lines of a struct. The compiler knows the
//! word and never a table: the library that declares the block `User` answers
//! it with its hook `askFree`. Only the body of a typed handler asks, see
//! `scoped/asks.rs`. Everything else reads the struct as plain data.
use super::*;
use crate::{
    form::{item, value_type},
    syntax::Ask,
};

/// Ask lines one struct may have, composed ones included.
const ASKS: usize = 8;

/// The word that leaves out the record a handler edits.
#[cfg(feature = "host")]
pub(super) const FREE: &str = "free";
/// The one word that takes a list. Every item must exist.
const EXISTS: &str = "exists";

/// One line, resolved.
#[cfg_attr(not(feature = "host"), allow(dead_code))]
pub(super) struct Question {
    /// The module that wrote the line.
    pub module: usize,
    pub field: String,
    pub word: String,
    /// The model's record.
    pub model: usize,
    /// `None` for the model's key.
    pub column: Option<String>,
    /// The library that declared the model, and its hook.
    pub library: usize,
    pub hook: String,
}

impl Context<'_> {
    /// Check every `ask` line once, where it is written, and what a struct
    /// asks together with the ones it composes.
    pub(super) fn finish_asks(&mut self, first: usize) -> Result<()> {
        let modules = self.modules;
        for (owner, module) in modules.iter().enumerate().skip(first) {
            for (index, stmt) in module.stmts.iter().enumerate() {
                let S::Type(decl) = &stmt.kind else { continue };
                if decl.asks().is_empty() && decl.with.is_empty() || decl.base != "interface" {
                    continue;
                }
                let located = |e| in_declaration(module, index, e);
                let id = self.type_ids[owner][decl.name.as_str()];
                for ask in decl.asks() {
                    let asked = self.question(id, ask).map(drop).map_err(located);
                    self.keep(asked)?;
                }
                let all = self.ask_lines(id);
                let mut twice = Ok(());
                for (at, (source, ask)) in all.iter().enumerate() {
                    let again = all[..at]
                        .iter()
                        .any(|(_, a)| (&a.field.0, &a.word.0) == (&ask.field.0, &ask.word.0));
                    // The struct's own line, or the struct that brings two.
                    let place = match *source == id {
                        true => (ask.start, ask.end),
                        false => (stmt.start, stmt.end),
                    };
                    let refused = if again {
                        err("KS_DUPLICATE", place, text!("This field already asks this"))
                    } else if at >= ASKS {
                        err(
                            "KS_LIMIT",
                            place,
                            text!("A struct asks at most 8 questions"),
                        )
                    } else {
                        continue;
                    };
                    twice = Err(located(refused));
                    break;
                }
                self.keep(twice)?;
            }
        }
        self.kept()
    }

    /// The ask lines of a struct with the struct that wrote each one: the
    /// composed structs first, then declaration order.
    fn ask_lines(&self, id: usize) -> Vec<(usize, &Ask)> {
        let sources = self.traits(id, (0, 0)).unwrap_or_default();
        let sources = sources.into_iter().chain([id]);
        sources
            .flat_map(|source| {
                self.declarations[source]
                    .asks()
                    .iter()
                    .map(move |a| (source, a))
            })
            .collect()
    }

    /// What the body `id` asks, in order.
    pub(super) fn questions(&self, id: usize) -> Result<Vec<Question>> {
        self.ask_lines(id)
            .into_iter()
            .map(|(source, ask)| self.question(source, ask))
            .collect()
    }

    /// What `describe` lists.
    pub(super) fn described_asks(&self, id: usize) -> Vec<Value> {
        let asks = self.questions(id).unwrap_or_default();
        asks.iter()
            .map(|q| {
                let model = &self.declarations[q.model].name;
                json!({"field": q.field, "ask": q.word, "in": model, "column": q.column})
            })
            .collect()
    }

    /// One field of the struct `id` against one column of a model.
    fn question(&self, id: usize, ask: &Ask) -> Result<Question> {
        let module = self.owner_of(id);
        let (field, field_at) = &ask.field;
        let (word, word_at) = &ask.word;
        // `models.User.email` starts with an import, `User.email` does not.
        let imported = self.modules[module].imports.contains_key(&ask.target[0].0);
        let names = match imported {
            true => 2.min(ask.target.len()),
            false => 1,
        };
        let (named, rest) = ask.target.split_at(names);
        let spelled: Vec<&str> = named.iter().map(|(name, _)| name.as_str()).collect();
        let named_at = (named[0].1.0, named[named.len() - 1].1.1);
        let model = self
            .lookup(module, &spelled.join("."))
            .ok_or_else(|| err("KS_NAME", named_at, "Unknown model"))?;
        let holder = self.owner_of(model);
        let record = self.declarations[model];
        let library = exposure::library(&self.modules[holder], &record.name).ok_or_else(|| {
            err(
                "KS_TYPE",
                named_at,
                text!("Expected a model that a library declares"),
            )
        })?;
        let (column, column_at) = match rest {
            [] => (None, named_at),
            [(column, at)] => (Some(column.as_str()), *at),
            [_, (_, at), ..] => {
                return Err(err(
                    "KS_FIELD",
                    *at,
                    text!("An ask names one field of a model"),
                ));
            }
        };
        let key = column.or_else(|| exposure::key_field(&self.modules[holder], record));
        let key = key.ok_or_else(|| err("KS_TYPE", column_at, text!("This model has no key")))?;
        let given = self.asked_kind(id, field, *field_at)?;
        let held = self.asked_kind(model, key, column_at)?;
        let rules = &self.program.rules;
        let one = item(&given, rules).filter(|item| !item.ends_with('?'));
        let list = one.is_some();
        if list && word != EXISTS {
            return Err(err("KS_TYPE", *field_at, text!("Only exists takes a list")));
        }
        if !self.column_takes(one.unwrap_or(&given), &held) {
            let text = format!(
                "{} does not fit {}",
                self.written_kind(&given),
                self.written_kind(&held)
            );
            return Err(err("KS_TYPE", *field_at, &text));
        }
        let hook = self.ask_hook(library, word, *word_at, (ask.start, ask.end))?;
        Ok(Question {
            module,
            field: field.clone(),
            word: word.clone(),
            model,
            column: column.map(str::to_owned),
            library,
            hook,
        })
    }

    /// The type of a field an ask line names, without its `?`. What nobody
    /// may read from outside is no part of a question.
    fn asked_kind(&self, id: usize, name: &str, at: Span) -> Result<String> {
        let rule = &self.program.rules[id];
        let Some(kind) = rule.fields.get(name) else {
            return Err(err("KS_FIELD", at, "Unknown field"));
        };
        if rule.private(name).is_some() {
            return Err(err(
                "KS_PRIVATE",
                at,
                text!("An ask cannot read a private field"),
            ));
        }
        let covered = |kind: &str| {
            is_hidden(kind) || rule_id(kind).is_some_and(|id| self.program.rules[id].hidden)
        };
        if covered(kind)
            || item(kind.trim_end_matches('?'), &self.program.rules).is_some_and(covered)
        {
            return Err(err(
                "KS_HIDDEN",
                at,
                text!("An ask cannot read a hidden field"),
            ));
        }
        Ok(kind.trim_end_matches('?').to_owned())
    }

    /// Whether every value of `given` could be one of `held`: both are one
    /// value of the same built-in type, or text for a text column. The IDs of
    /// two models and two enums never fit.
    fn column_takes(&self, given: &str, held: &str) -> bool {
        let base = |kind: &str| match rule_id(kind).map(|id| &self.program.rules[id]) {
            Some(rule) if rule.fields.keys().all(|key| key.starts_with('#')) => {
                Some(rule.base.to_owned())
            }
            Some(_) => None,
            None => Some(kind.to_owned()),
        };
        let plain = |kind: &str| base(kind).filter(|base| value_type(base));
        let (Some(from), Some(to)) = (plain(given), plain(held)) else {
            return false;
        };
        let differ = |of: &dyn Fn(usize) -> bool| {
            let ids = rule_id(given).zip(rule_id(held));
            ids.is_some_and(|(a, b)| a != b && of(a) && of(b))
        };
        (from == to || to == "string" && text_native(&from))
            && !differ(&|id| self.model_id(id).is_some())
            && !differ(&|id| !self.program.rules[id].variants.is_empty())
    }

    /// `askFree(self: Model, column: Self.Field?, values: list, except: any):
    /// bool` for the word `free`.
    fn ask_hook(&self, library: usize, word: &str, word_at: Span, at: Span) -> Result<String> {
        let functions = |name: &str| {
            let mut all = self.modules[library].stmts.iter();
            all.find_map(|stmt| match &stmt.kind {
                S::Fn(f) if f.export && f.name == name => Some(f),
                _ => None,
            })
        };
        let unknown = || {
            err(
                "KS_CALL",
                word_at,
                text!("This model's library answers no such ask"),
            )
        };
        let name = scoped::hook_name("ask", word, word_at).map_err(|_| unknown())?;
        let hook = functions(&name).ok_or_else(unknown)?;
        let types: Vec<&str> = hook.params.iter().skip(1).map(|p| p.ty.as_str()).collect();
        let plain = |p: &crate::syntax::Param| !p.optional && p.default.is_none();
        if !functions("block").is_some_and(|block| receiver_hook(block, hook))
            || types != ["Self.Field?", "list", "any"]
            || !hook.params.iter().all(plain)
            || hook.result.as_deref() != Some("bool")
        {
            let text = format!(
                "Expected {name}(self, column: Self.Field?, values: list, except: any): bool"
            );
            return Err(err("KS_SIGNATURE", at, &text));
        }
        Ok(name)
    }

    /// A struct inside the body `id` that has ask lines of its own, or one of
    /// several bodies that has. Nobody would ask those.
    #[cfg(feature = "host")]
    pub(super) fn asks_inside(&self, id: usize) -> bool {
        let mut seen = HashSet::from([id]);
        let mut open = vec![id];
        while let Some(current) = open.pop() {
            for kind in self.program.rules[current].fields.values() {
                for part in kind.split(|c: char| !c.is_ascii_digit() && c != '#') {
                    let Some(held) = rule_id(part).filter(|&held| seen.insert(held)) else {
                        continue;
                    };
                    let declared = self.declarations.get(held);
                    if declared.is_some_and(|d| d.base == "interface")
                        && !self.ask_lines(held).is_empty()
                    {
                        return true;
                    }
                    open.push(held);
                }
            }
        }
        false
    }
}
