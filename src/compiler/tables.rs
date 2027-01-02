//! The table of a block-declared model. When the library's `block` takes
//! `table: string? = null` and the header leaves it out, the compiler names it:
//! the model name in snake case, plural. A model named that way shares its
//! table with no other model and with no hidden many to many link. Each use is
//! recorded as it is compiled, so declarations at any depth count.
use super::*;

const PARAM: &str = "table";

/// The program's tables and who uses each.
#[derive(Default)]
pub(super) struct Tables(HashMap<String, Vec<User>>);

#[derive(Clone, PartialEq)]
struct User {
    /// The module and place of the declaration: two of one name are two.
    at: (usize, usize),
    name: String,
    named: Named,
}

#[derive(Clone, Copy, PartialEq)]
enum Named {
    Model,
    Header,
    Link,
}

/// Common English endings only. Any other word only gains an `s`.
fn plural(mut word: String) -> String {
    let mut last = word.chars().rev();
    let (end, before) = (last.next(), last.next());
    if end == Some('y') && !before.is_none_or(|c| "aeiou_".contains(c)) {
        word.pop();
        word.push_str("ies");
    } else if ["s", "x", "z", "ch", "sh"]
        .iter()
        .any(|e| word.ends_with(e))
    {
        word.push_str("es");
    } else {
        word.push('s');
    }
    word
}

/// The `table:` the header writes, by name or in the place of that parameter.
/// A bare flag such as `exposed` takes no place.
fn written<'a>(block: &Function, args: &'a [Arg]) -> Option<&'a Expr> {
    let named = args.iter().find(|a| a.label.as_deref() == Some(PARAM));
    let arg = named.or_else(|| {
        let flag = |name: &str| {
            block
                .params
                .iter()
                .any(|p| p.name == name && p.ty == "bool")
        };
        let place = block.params.iter().position(|p| p.name == PARAM)?;
        args.iter()
            .filter(|a| a.label.is_none() && !matches!(&a.value.kind, E::Name(name) if flag(name)))
            .nth(place)
    })?;
    Some(&arg.value)
}

fn names_tables(block: &Function) -> bool {
    block
        .params
        .iter()
        .any(|p| p.name == PARAM && matches!(p.default.as_ref().map(|d| &d.kind), Some(E::Null)))
}

/// The library's alias and the table of a model that a file declares, for the
/// editor. A table written as a constant is not worked out.
#[cfg(feature = "lsp")]
pub(crate) fn declared_table(stmts: &[Stmt], model: &str) -> Option<(String, String)> {
    let (alias, args, _) = exposure::declared_in(stmts, model)?;
    let written = args.iter().find(|a| a.label.as_deref() == Some(PARAM));
    let table = match written.map(|a| &a.value.kind) {
        None => plural(relations::column(model)),
        Some(E::Str(text)) => text.clone(),
        Some(_) => return None,
    };
    Some((alias.to_owned(), table))
}

impl Compiler<'_, '_> {
    /// Records `user` of `table`, and refuses it beside an earlier user unless
    /// both are models that write the table, or both are hidden links. A model
    /// on a hidden link table would read and write its pairs.
    fn claim(&self, table: &str, user: User, at: Span) -> Result<()> {
        let mut tables = self.cx.tables.borrow_mut();
        let users = tables.0.entry(table.to_owned()).or_default();
        let clashes = |other: &&User| {
            other.at != user.at && (other.named != user.named || user.named == Named::Model)
        };
        if let Some(other) = users.iter().find(clashes) {
            let (name, other_name) = (&user.name, &other.name);
            let link = user.named == Named::Link || other.named == Named::Link;
            let fix = if link {
                text!("One is a hidden link table, so give the model another table:")
            } else {
                text!("Write table: on both")
            };
            let text = format!("{other_name} and {name} would share the table {table}. {fix}");
            return Err(err("KS_DUPLICATE", at, &text));
        }
        if !users.contains(&user) {
            users.push(user);
        }
        Ok(())
    }

    /// The hidden link table of a many to many relation of `model`.
    pub(super) fn claim_link(&self, table: &str, model: &str, at: Span) -> Result<()> {
        let user = User {
            at: (self.module, at.0),
            name: format!("a relation of {model}"),
            named: Named::Link,
        };
        self.claim(table, user, at)
    }

    /// The table of the model `name`, declared in `module` with the block of
    /// the library `owner`. A header's own choice is text or a constant.
    pub(super) fn table_of(&self, owner: usize, module: usize, name: &str) -> Option<String> {
        let (alias, args, _) = exposure::declared(&self.cx.modules[module], name)?;
        let same = self.cx.modules[module].imports.get(alias) == Some(&owner);
        let id = *self.cx.names[owner].get("block").filter(|_| same)?;
        let block = self.cx.functions[id - 1].1;
        let Some(value) = written(block, args) else {
            return names_tables(block).then(|| plural(relations::column(name)));
        };
        let index = match &value.kind {
            E::Str(text) => return Some(text.clone()),
            E::Name(name) => {
                let local = self.cx.local_constants[module].get(name.as_str());
                self.cx
                    .exported_constant(module, value)
                    .or(local.copied().flatten())
            }
            _ => self.cx.exported_constant(module, value),
        };
        match &self.cx.constant_values[index?].value {
            Val::Str(text) => Some(text.to_string()),
            _ => None,
        }
    }

    /// The `database:` of the header of the model `name`, declared in `module`.
    pub(super) fn database_of(&self, module: usize, name: &str) -> Option<String> {
        let (_, args, _) = exposure::declared(&self.cx.modules[module], name)?;
        let named = args.iter().find(|a| a.label.as_deref() == Some("database"));
        match &named?.value.kind {
            E::Str(text) => Some(text.clone()),
            _ => None,
        }
    }

    /// The `table:` argument to add to a model that leaves it out, after
    /// refusing a table that two would share by accident.
    #[inline(never)]
    pub(super) fn default_table(
        &self,
        owner: usize,
        block: &Function,
        args: &[Arg],
    ) -> Result<Option<Arg>> {
        let typed = self.cx.names[owner]
            .get("field")
            .is_some_and(|&id| self.cx.functions[id - 1].1.typed_field());
        let takes = block.params.iter().any(|p| p.name == PARAM);
        let Some(first) = args.first().filter(|_| typed && takes) else {
            return Ok(None);
        };
        let Some(name) = first.implicit_name() else {
            return Ok(None);
        };
        let header = written(block, args);
        let (table, named) = match header {
            None if names_tables(block) => (plural(relations::column(name)), Named::Model),
            None => return Ok(None),
            Some(value) => {
                let constant = self.inline_constant(value);
                let text = match (&value.kind, constant) {
                    (E::Str(text), _) => Some(text.clone()),
                    (_, Some(index)) => match &self.cx.constant_values[index].value {
                        Val::Str(text) => Some(text.to_string()),
                        _ => None,
                    },
                    _ => None,
                };
                match text {
                    Some(text) => (text, Named::Header),
                    // A table only known when run could be another model's.
                    None if names_tables(block) => {
                        return Err(err(
                            "KS_CONST",
                            span(value),
                            text!("table: is written as text or a constant"),
                        ));
                    }
                    None => return Ok(None),
                }
            }
        };
        let user = User {
            at: (self.module, first.start),
            name: name.to_owned(),
            named,
        };
        self.claim(&table, user, span(&first.value))?;
        Ok(header.is_none().then(|| Arg {
            label: Some(PARAM.into()),
            start: first.start,
            end: first.end,
            value: Expr {
                kind: E::Str(table),
                start: first.start,
                end: first.end,
            },
        }))
    }
}
