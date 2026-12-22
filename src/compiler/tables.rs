//! The table of a block-declared model. When the library's `block` takes
//! `table: string? = null` and the header leaves it out, the compiler names it:
//! the model name in snake case, plural. No two models may share such a name.
use super::*;
use std::collections::BTreeMap;

const PARAM: &str = "table";

/// The models of the program by table, each with whether its table was named
/// by the compiler.
#[derive(Default)]
pub(super) struct Tables(BTreeMap<String, Vec<(usize, String, bool)>>);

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

/// The table the header writes: nothing when it is left out, and no text when
/// it is computed. A bare flag such as `exposed` is not a table.
fn written<'a>(block: &Function, args: &'a [Arg]) -> Option<Option<&'a str>> {
    let flag = |name: &str| {
        block
            .params
            .iter()
            .any(|p| p.name == name && p.ty == "bool")
    };
    let arg = args
        .iter()
        .find(|a| a.label.as_deref() == Some(PARAM))
        .or_else(|| {
            args.iter().skip(1).find(|a| {
                a.label.is_none() && !matches!(&a.value.kind, E::Name(name) if flag(name))
            })
        })?;
    Some(match &arg.value.kind {
        E::Str(text) => Some(text),
        _ => None,
    })
}

fn names_tables(block: &Function) -> bool {
    block
        .params
        .iter()
        .any(|p| p.name == PARAM && matches!(p.default.as_ref().map(|d| &d.kind), Some(E::Null)))
}

impl Compiler<'_, '_> {
    fn tables(&self) -> &Tables {
        self.cx.tables.get_or_init(|| {
            let mut found = Tables::default();
            for (module, types) in self.cx.type_ids.iter().enumerate() {
                let mut names: Vec<_> = types.keys().copied().collect();
                names.sort_unstable();
                for name in names {
                    let source = &self.cx.modules[module];
                    let Some((alias, args, _)) = exposure::declared(source, name) else {
                        continue;
                    };
                    let block = source
                        .imports
                        .get(alias)
                        .and_then(|&owner| self.cx.names[owner].get("block"))
                        .map(|&id| self.cx.functions[id - 1].1);
                    let Some(block) = block.filter(|block| names_tables(block)) else {
                        continue;
                    };
                    let (table, defaulted) = match written(block, args) {
                        None => (plural(relations::column(name)), true),
                        Some(Some(table)) => (table.to_owned(), false),
                        Some(None) => continue,
                    };
                    let users = found.0.entry(table).or_default();
                    users.push((module, name.to_owned(), defaulted));
                }
            }
            found
        })
    }

    /// The `table:` argument to add to a model that leaves it out, after
    /// refusing a table that two models would share by accident.
    #[inline(never)]
    pub(super) fn default_table(&self, block: &Function, args: &[Arg]) -> Result<Option<Arg>> {
        let Some(first) = args.first() else {
            return Ok(None);
        };
        let Some(name) = first.implicit_name().filter(|_| names_tables(block)) else {
            return Ok(None);
        };
        let table = match written(block, args) {
            None => plural(relations::column(name)),
            Some(Some(table)) => table.to_owned(),
            Some(None) => return Ok(None),
        };
        if let Some(users) = self.tables().0.get(&table)
            && users.iter().any(|(_, _, defaulted)| *defaulted)
            && let Some((_, other, _)) = users
                .iter()
                .find(|(module, user, _)| (*module, user.as_str()) != (self.module, name))
        {
            let text = format!(
                "Models {name} and {other} would share the table {table}. Write table: on both"
            );
            return Err(err("KS_DUPLICATE", span(&first.value), &text));
        }
        Ok(written(block, args).is_none().then(|| Arg {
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
