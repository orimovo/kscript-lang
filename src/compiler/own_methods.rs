//! A built-in never stands in for a type's own method. Where the method cannot
//! be called from here, or the value may be of such a type, `check` says so.
use super::*;

impl Context<'_> {
    /// Whether the type `id` declares the method `name`, itself or by `with`.
    fn declares(&self, id: usize, name: &str) -> bool {
        let Some(decl) = self.declarations.get(id).filter(|d| !d.name.is_empty()) else {
            return false;
        };
        let key = format!("#{}.{name}", decl.name);
        self.names[self.owner_of(id)].contains_key(key.as_str())
            || self.stamped.contains_key(&(id, name.to_owned()))
    }

    /// A type that declares the method `name`, in `from` or a file it imports,
    /// also through other files.
    fn some_type_with(&self, from: usize, name: &str) -> Option<&str> {
        let (mut seen, mut next) = (vec![from], 0);
        while let Some(&module) = seen.get(next) {
            next += 1;
            let found = self.names[module].keys().filter_map(|key| {
                let (of, method) = key.strip_prefix('#')?.rsplit_once('.')?;
                (method == name).then_some(of)
            });
            // The same one each time, whatever order the names are kept in.
            if let Some(of) = found.min() {
                return Some(of);
            }
            for &imported in self.modules[module].imports.values() {
                if !seen.contains(&imported) {
                    seen.push(imported);
                }
            }
        }
        None
    }
}

impl Compiler<'_, '_> {
    /// For a call that no own method takes: a built-in must not run where the
    /// value has, or may have, its own method of that name.
    pub(super) fn unsure_method(&self, t: &str, base: &str, name: &str) -> Result<()> {
        if let Some(id) = rule_id(t) {
            let types = match self.cx.program.rules[id].base == UNION {
                true => self.cx.union_members(id).collect(),
                false => vec![id],
            };
            let Some(&of) = types.iter().find(|&&of| self.cx.declares(of, name)) else {
                return Ok(());
            };
            let owner = self.cx.owner_of(of);
            let file = self.cx.modules[owner].path.file_name();
            let from = self.cx.modules[owner]
                .package()
                .or_else(|| file.and_then(|name| name.to_str()))
                .unwrap_or_default();
            let of = &self.cx.declarations[of].name;
            let text = format!(
                "{of} has its own {name}, which this value cannot call here. Import {from} in this file, or narrow the type"
            );
            let mut error = err("KS_METHOD", self.at, &text);
            error["method"] = json!(name);
            return Err(error);
        }
        // JSON is written by the static type, as docs/language.md says.
        if receiver(base) != "any" || name == "toJson" {
            return Ok(());
        }
        let Some(of) = self.cx.some_type_with(self.module, name) else {
            return Ok(());
        };
        let text = format!(
            "The type of this value is not written, and {of} has its own {name}. Write the type, or map for the built-in"
        );
        let mut error = err("KS_METHOD", self.at, &text);
        error["method"] = json!(name);
        Err(error)
    }
}
