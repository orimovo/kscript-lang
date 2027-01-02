//! Top-level constants that are more than one scalar, such as a list or a
//! struct. Each becomes a hidden function of its file, so its value is in the
//! program once, whatever reads it. Its type is what compiling its own value
//! gives, the same inside a function as at the top of the script.
use super::*;

/// A constant of the file `module`, the value written for it and the function
/// that makes it.
pub(super) struct Hoisted {
    module: usize,
    name: String,
    value: Expr,
    export: bool,
    function: Function,
}

/// The scalar literal that `name` comes to, of those above.
fn scalar_of<'a>(scalars: &[(&str, &'a Expr)], name: &str) -> Option<&'a Expr> {
    let found = scalars.iter().rev().find(|(of, _)| *of == name);
    found.map(|&(_, value)| value)
}

impl<'a> Context<'a> {
    /// A constant may name imported ones and those written above it, so no
    /// circle can be made.
    pub(super) fn constant_functions(&self) -> Result<Vec<Hoisted>> {
        let mut made: Vec<Hoisted> = vec![];
        let modules = self.modules;
        // An imported file comes before the one that names its constants.
        let mut done = HashSet::new();
        for module in 0..modules.len() {
            self.constants_of_file(module, &mut done, &mut made)?;
        }
        Ok(made)
    }

    fn constants_of_file(
        &self,
        owner: usize,
        done: &mut HashSet<usize>,
        made: &mut Vec<Hoisted>,
    ) -> Result<()> {
        if !done.insert(owner) {
            return Ok(());
        }
        let module = &self.modules[owner];
        for &import in module.imports.values() {
            self.constants_of_file(import, done, made)?;
        }
        // The scalar literal that each constant so far comes to, through any
        // number of names. A constant names only what is above it.
        let mut scalars: Vec<(&str, &Expr)> = vec![];
        for (index, stmt) in module.stmts.iter().enumerate() {
            let (name, ty, value, export, required) = match &stmt.kind {
                S::Constant { name, ty, value } => (name, ty, value, true, true),
                S::Bind {
                    mode,
                    name,
                    ty,
                    value,
                } if mode == "const" => (name, ty, value, false, owner != 0),
                _ => continue,
            };
            let key = name.as_str();
            let scalar = match &value.kind {
                E::Name(named) => scalar_of(&scalars, named),
                E::List(_) | E::Map(..) | E::Call(..) | E::Property(..) => None,
                _ => Some(value),
            };
            if let Some(scalar) = scalar {
                scalars.push((key, scalar));
            }
            // A scalar literal is copied to where it is read.
            if self.constants[owner].contains_key(key)
                || self.local_constants[owner].contains_key(key)
            {
                continue;
            }
            if !self.written_out(owner, value, made) {
                // The script keeps it as one of its own values.
                if !required {
                    continue;
                }
                self.check_constant(owner, ty.as_deref(), value)
                    .map_err(|e| in_declaration(module, index, e))?;
                continue;
            }
            // A typed name of a scalar is held to its type now, used or not.
            if let (Some(ty), E::Name(named)) = (ty, &value.kind)
                && let Some(written) = scalar_of(&scalars, named)
            {
                self.check_constant(owner, Some(ty), written)
                    .map_err(|mut e| {
                        e["start"] = crate::json::json!(value.start);
                        e["end"] = crate::json::json!(value.end);
                        in_declaration(module, index, e)
                    })?;
            }
            let at = (value.start, value.end);
            made.push(Hoisted {
                module: owner,
                name: name.clone(),
                value: value.clone(),
                export,
                function: Function {
                    builder: None,
                    generic: None,
                    name: format!("#const {name}"),
                    export: false,
                    params: vec![],
                    result: ty.clone(),
                    body: vec![Stmt {
                        start: at.0,
                        end: at.1,
                        kind: S::Return(Some(value.clone())),
                    }],
                },
            });
        }
        Ok(())
    }

    /// Whether every part of `e` is written down, so that making it runs
    /// nothing. `made` has the constants written above it.
    fn written_out(&self, owner: usize, e: &Expr, made: &[Hoisted]) -> bool {
        let all = |parts: &[Expr]| parts.iter().all(|e| self.written_out(owner, e, made));
        // A scalar of this file counts only if it is written above.
        let above = |name: &str| {
            self.modules[owner].stmts.iter().any(|s| {
                s.start < e.start
                    && matches!(&s.kind, S::Bind { name: n, .. } | S::Constant { name: n, .. } if n == name)
            })
        };
        let named = |module: usize, name: &str, exported: bool| {
            let scalar = self.constants[module].contains_key(name)
                || self.local_constants[module].contains_key(name) && !exported;
            scalar && (module != owner || above(name))
                || made
                    .iter()
                    .any(|c| c.module == module && c.name == name && (c.export || !exported))
        };
        match &e.kind {
            E::Null
            | E::Bool(_)
            | E::Int(_)
            | E::Float(_)
            | E::Str(_)
            | E::Handle(_)
            | E::Duration(_)
            | E::Money(_) => true,
            E::Fence { shape: None, .. } => literal(e, &self.blocks[owner]).is_some(),
            E::Unary(op, of) => op == "-" && matches!(of.kind, E::Int(_) | E::Float(_)),
            E::List(items) => all(items),
            E::Map(items, _) => items.iter().all(|(_, e)| self.written_out(owner, e, made)),
            E::Name(name) => named(owner, name, false),
            E::Property(base, name, false, _) => {
                if matches!(self.enum_member(owner, e), Ok(Some(_))) {
                    return true;
                }
                let E::Name(alias) = &base.kind else {
                    return false;
                };
                let import = self.modules[owner].imports.get(alias);
                import.is_some_and(|&module| named(module, name, true))
            }
            E::Call(target, args) => {
                // A struct, unless making it runs a check of its own.
                let id = match &target.kind {
                    E::Name(name) => self.type_ids[owner].get(name.as_str()),
                    E::Property(base, name, false, _) => match &base.kind {
                        E::Name(alias) => self.modules[owner]
                            .imports
                            .get(alias)
                            .and_then(|&module| self.type_ids[module].get(name.as_str())),
                        _ => None,
                    },
                    _ => None,
                };
                id.is_some_and(|&id| !self.runs_code(id))
                    && args.iter().all(|a| self.written_out(owner, &a.value, made))
            }
            _ => patterns::pattern_text(e).is_some(),
        }
    }

    /// Adds the function of each constant and notes its type, in the order
    /// they are written, so that what one names is typed before it.
    pub(super) fn add_constants(&mut self, made: &'a [Hoisted]) {
        for constant in made {
            self.functions.push((constant.module, &constant.function));
            let id = self.functions.len();
            let key = (constant.module, constant.name.as_str());
            if constant.export {
                self.exported_values.insert(key);
            }
            let declared = constant.function.result.as_deref();
            let mut listed = None;
            let mut written = None;
            let kind = match declared {
                Some(declared) => Some(self.resolve(constant.module, declared)),
                // Read as the top of the script reads it. What is wrong with
                // it is told when its function is compiled.
                None => {
                    let (deferred, closures) = (self.deferred.len(), self.closures.len());
                    let mut compiler = Compiler::blank(self, constant.module, None);
                    let kind = compiler.expr(&constant.value).ok();
                    listed = compiler.listed.take();
                    written = compiler.written_value(&constant.value);
                    self.deferred.truncate(deferred);
                    self.closures.truncate(closures);
                    kind
                }
            };
            self.hoisted
                .insert(key, (id, kind.unwrap_or_else(|| "any".into())));
            if let Some(listed) = listed {
                self.listed_constants.push((id, listed));
            }
            if let Some(value) = written {
                self.written_values.push((id, value));
            }
        }
    }
}

#[cfg(feature = "lsp")]
impl<'a> Context<'a> {
    pub(super) fn note_constants(
        &self,
        made: &[Hoisted],
        out: &mut std::collections::HashSet<Span>,
    ) {
        let own = made.iter().filter(|c| c.module == 0);
        out.extend(own.map(|c| span(&c.value)));
    }
}

impl Compiler<'_, '_> {
    /// The function and type of the constant that `e` reads, where no local
    /// holds it: inside a function, or in another file.
    pub(super) fn hoisted(&self, e: &Expr) -> Option<(usize, String)> {
        let bound = |name: &str| self.scopes.iter().any(|s| s.contains_key(name));
        let found = match &e.kind {
            E::Name(name) if !bound(name) && (self.function.is_some() || self.module != 0) => {
                self.cx.hoisted.get(&(self.module, name.as_str()))
            }
            E::Property(base, name, false, _) => {
                let E::Name(alias) = &base.kind else {
                    return None;
                };
                let &owner = self.cx.modules[self.module].imports.get(alias)?;
                let key = (owner, name.as_str());
                let shown = !bound(alias) && self.cx.exported_values.contains(&key);
                shown.then(|| self.cx.hoisted.get(&key)).flatten()
            }
            _ => None,
        };
        found.cloned()
    }

    /// The function of a `const` of the script that declares `value`.
    pub(super) fn declares(&self, name: &str, value: &Expr) -> Option<(usize, String)> {
        let (id, kind) = self.cx.hoisted.get(&(self.module, name))?;
        let first = self.cx.functions[*id - 1].1.body.first()?;
        let here = self.function.is_none() && self.scopes.len() == 1;
        (here && (first.start, first.end) == (value.start, value.end)).then(|| (*id, kind.clone()))
    }

    pub(super) fn read_constant(&mut self, (id, kind): (usize, String)) -> String {
        let layout = self.layout(vec![]);
        // Built on the first read of a run, and that value is read after.
        let cached = self.emit(Op::Cached(id as u32, 0));
        self.emit(Op::Call(id as u32, layout as u32));
        self.emit(Op::Keep(id as u32));
        self.patch(cached);
        let listed = self.cx.listed_constants.iter().find(|(of, _)| *of == id);
        self.listed = listed.map(|(_, listed)| listed.clone());
        kind
    }
}

impl Compiler<'_, '_> {
    /// An operation on constants that fails every time is told now, with the
    /// code that running it would give.
    pub(super) fn always_fails(&self, e: &Expr) -> Result<()> {
        let Some(&held) = self.cx.sure.get(&super::sure::place(self.module, e)) else {
            return Ok(());
        };
        let found = match &e.kind {
            E::Binary(a, op, b) if matches!(op.as_str(), "+" | "-" | "*" | "/" | "%") => {
                match (self.written_value(a), self.written_value(b)) {
                    (Some(a), Some(b)) => a.binary(op, b).err(),
                    _ => None,
                }
            }
            E::Index(of, key) => match (self.written_value(of), self.written_value(key)) {
                (Some(of), Some(key)) => of.index(&key).err(),
                _ => None,
            },
            _ => None,
        };
        let code = found.as_deref().unwrap_or_default();
        // What it says, and the name that a `catch` takes it by.
        let (said, taken) = match code {
            "KS_DIV_ZERO" => ("This divides by zero every time it runs", "Math"),
            "KS_OVERFLOW" => ("This number is out of range every time it runs", "Math"),
            "KS_CURRENCY" if self.text_operand(e) => {
                ("This text is not an amount of the same currency", "")
            }
            "KS_CURRENCY" => ("These amounts have different currencies", ""),
            "KS_INDEX" => ("This index is outside the list every time it runs", "Index"),
            "KS_KEY" => (
                "The map has no such key, so this fails every time it runs",
                "Key",
            ),
            _ => return Ok(()),
        };
        if held & usize::from(super::sure::flag(taken)) != 0 {
            return Ok(());
        }
        Err(err(code, span(e), said))
    }

    fn text_operand(&self, e: &Expr) -> bool {
        let text = |e: &Expr| matches!(self.written_value(e), Some(Val::Str(_)));
        matches!(&e.kind, E::Binary(a, _, b) if text(a) || text(b))
    }

    /// The value of a constant as it is written, if `e` is one.
    fn written_value(&self, e: &Expr) -> Option<Val> {
        if let Some(entry) = self.inline_constant(e) {
            let constant = &self.cx.constant_values[entry];
            let value = constant.value.clone();
            return (constant.kind == value.ty()).then_some(value);
        }
        match &e.kind {
            E::Int(_) | E::Float(_) | E::Bool(_) | E::Str(_) | E::Money(_) | E::Duration(_) => {
                literal(e, self.blocks())?.ok()
            }
            E::Unary(..) => rule_literal(e, self.blocks())?.ok(),
            E::List(items) => {
                let mut made = Vec::with_capacity(items.len());
                for item in items {
                    made.push(self.written_value(item)?);
                }
                Some(Val::List(crate::gc::Shared::new(made)))
            }
            E::Map(items, _) => {
                let mut made = crate::values::Entries::new();
                for (key, item) in items {
                    made.insert(key.clone(), self.written_value(item)?);
                }
                Some(Val::Map(crate::gc::Shared::new(made)))
            }
            E::Name(name) => {
                // A list or map constant of this file, unless a local hides it.
                // A function holds no constant in a scope. The script holds
                // its own in the first one.
                let outer = usize::from(self.function.is_none());
                let local = self.scopes.iter().skip(outer).any(|s| s.contains_key(name));
                let (id, _) = self.cx.hoisted.get(&(self.module, name.as_str()))?;
                let found = self.cx.written_values.binary_search_by_key(id, |v| v.0);
                found
                    .ok()
                    .filter(|_| !local)
                    .map(|at| self.cx.written_values[at].1.clone())
            }
            _ => None,
        }
    }
}
