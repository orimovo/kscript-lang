//! Generic record instances. `struct Page<T> { items: list<T> }` declares one
//! rule per argument list: `Page<Issue>` is an ordinary record rule whose
//! fields have `T` filled in. Methods and the constructor compile once with
//! each variable erased to `any`, and the declaration's own ID is that erased
//! instance. Instances are data, so the VM and standalone builds need no
//! support: a boundary checks `Page<Issue>` as it checks any record.
//!
//! An instance is keyed by its declaration and resolved argument kinds, so
//! the same spelling in two modules is one rule. Written spellings are
//! interned before signature rules take their IDs. A spelling nobody wrote,
//! such as a constructor result, is interned when it is first needed.
use super::*;
use crate::refinement::{Rule, entry, innermost};
use crate::syntax::substitute;
use std::borrow::Cow;

/// Most instances of one declaration.
const MAX_INSTANCES: usize = 256;

/// `Page<A, B<C>>` as its name and top-level arguments.
pub(super) fn split_instance(t: &str) -> Option<(&str, Vec<&str>)> {
    let open = t.find('<')?;
    let head = &t[..open];
    let inner = t[open + 1..].strip_suffix('>')?;
    if head.is_empty() || head.starts_with("fn(") {
        return None;
    }
    let (mut depth, mut from, mut args) = (0usize, 0, vec![]);
    for (i, c) in inner.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                args.push(inner[from..i].trim());
                from = i + 1;
            }
            _ => {}
        }
    }
    args.push(inner[from..].trim());
    (depth == 0).then_some((head, args))
}

/// Every outermost `Name<..>` spelling inside a type string.
pub(super) fn instance_spellings(t: &str) -> Vec<&str> {
    let bytes = t.as_bytes();
    let mut found = vec![];
    let (mut i, mut word) = (0, 0);
    while i < bytes.len() {
        let c = bytes[i];
        // Names may hold any letter. Cutting only at ASCII keeps every slice
        // on a character boundary.
        if !c.is_ascii() || c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'#') {
            i += 1;
            continue;
        }
        // The declaration's own name decides, so `orm.Page<Issue>` counts too.
        let head = t[word..i].rsplit('.').next().unwrap_or_default();
        if c == b'<' && head.starts_with(char::is_uppercase) {
            let mut depth = 0;
            let mut end = None;
            for (at, &b) in bytes.iter().enumerate().skip(i) {
                match b {
                    b'<' => depth += 1,
                    b'>' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(at + 1);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(end) = end {
                found.push(&t[word..end]);
                i = end;
                word = i;
                continue;
            }
        }
        i += 1;
        word = i;
    }
    found
}

pub(super) fn placeholder() -> Rule {
    Rule {
        shape: 0,
        base: "map",
        min: None,
        max: None,
        one_of: false,
        fold: 0,
        pattern: None,
        numbers: vec![],
        text: vec![],
        variants: vec![],
        checks: vec![],
        hooks: vec![],
        fields: BTreeMap::new(),
        optional: Default::default(),
        name: String::new(),
        hidden: false,
    }
}

impl<'a> Context<'a> {
    /// The generic declaration an instance was made from, or the record a
    /// copy checks, else the ID itself.
    pub(super) fn base_of(&self, id: usize) -> usize {
        if let Some(&record) = self.copies.get(&id) {
            return record;
        }
        self.instance_of.get(&id).map_or(id, |(gid, _)| *gid)
    }

    /// The declaration and argument kinds of a kind such as `#9` or `#9?`.
    /// A generic declaration's own ID is the instance of `any`.
    pub(super) fn instance_view(&self, kind: &str) -> Option<(usize, Vec<String>)> {
        let id = rule_id(kind)?;
        if let Some((gid, args)) = self.instance_of.get(&id) {
            return Some((*gid, args.clone()));
        }
        let decl = self.declarations.get(id)?;
        (!decl.params.is_empty()).then(|| (id, vec!["any".to_owned(); decl.params.len()]))
    }

    /// Whether an ID is a generic declaration, written bare.
    pub(super) fn generic_declaration(&self, id: usize) -> bool {
        self.declarations
            .get(id)
            .is_some_and(|decl| !decl.params.is_empty())
            && !self.instance_of.contains_key(&id)
    }

    /// The instance a spelling names, when it was interned.
    pub(super) fn instance_lookup(&self, owner: usize, head: &str, args: &[&str]) -> Option<usize> {
        let gid = self.lookup(owner, head)?;
        if self.declarations[gid].params.len() != args.len() {
            return None;
        }
        let kinds: Vec<String> = args.iter().map(|a| self.resolve(owner, a)).collect();
        if kinds.iter().all(|k| k == "any") {
            return Some(gid);
        }
        self.instances.get(&(gid, kinds)).copied()
    }

    /// The name of an instance as written: `Page<Issue>`.
    pub(super) fn instance_name(&self, id: usize) -> Option<String> {
        let (gid, args) = self.instance_of.get(&id).cloned().or_else(|| {
            self.generic_declaration(id).then(|| {
                (
                    id,
                    vec!["any".to_owned(); self.declarations[id].params.len()],
                )
            })
        })?;
        let args: Vec<String> = args.iter().map(|a| self.spell_kind(a)).collect();
        Some(format!(
            "{}<{}>",
            self.declarations[gid].name,
            args.join(", ")
        ))
    }

    /// Match a generic parameter spelling against an argument's type,
    /// binding the type variables it names. False when a variable would need
    /// two types, or an instance's declaration differs.
    pub(super) fn unify(
        &self,
        owner: usize,
        pattern: &str,
        actual: &str,
        vars: &[String],
        out: &mut Vec<(String, String)>,
    ) -> bool {
        let (mut p, mut a) = (pattern, actual);
        // A map names a hidden value type without its mark.
        let mut mapped = false;
        loop {
            if let Some(rest) = p.strip_suffix('?') {
                (p, a) = (rest, a.strip_suffix('?').unwrap_or(a));
            } else if let (Some(rest), Some(item)) = (p.strip_suffix("[]"), a.strip_suffix("[]")) {
                (p, a) = (rest, item);
            } else if let (Some(rest), Some(item)) = (entry(p), entry(a)) {
                (p, a) = (rest, item);
                mapped = true;
            } else {
                break;
            }
        }
        if let Some((head, wanted)) = split_instance(p) {
            let Some(view) = self.instance_view(a) else {
                // Nothing known about the argument. A call checks it later.
                return matches!(a, "any" | "null") || rule_id(a).is_none();
            };
            if self.lookup(owner, head) != Some(view.0) || wanted.len() != view.1.len() {
                return false;
            }
            return wanted
                .iter()
                .zip(&view.1)
                .all(|(w, got)| self.unify(owner, w, got, vars, out));
        }
        if a == "null" || !vars.iter().any(|v| v == p) {
            return true;
        }
        match out.iter().find(|(v, _)| v == p) {
            Some((_, old)) => {
                let uncovered = old.strip_prefix("hidden ");
                old == a || old == "any" || a == "any" || mapped && uncovered == Some(a)
            }
            None => {
                out.push((p.into(), a.into()));
                true
            }
        }
    }

    /// A kind as written: `Page<Issue>`, `Issue[]`.
    pub(super) fn written_kind(&self, kind: &str) -> String {
        let plain = kind.trim_end_matches('?');
        let suffix = &kind[plain.len()..];
        if let Some(item) = entry(plain) {
            return format!("map<{}>{suffix}", self.written_kind(item));
        }
        let item = plain.trim_end_matches("[]");
        let lists = &plain[item.len()..];
        if let Some(item) = entry(item) {
            return format!("map<{}>{lists}{suffix}", self.written_kind(item));
        }
        let name = match rule_id(item) {
            Some(id) => self
                .instance_name(id)
                .unwrap_or_else(|| self.program.rules[id].name.clone()),
            None => item.to_owned(),
        };
        format!("{name}{lists}{suffix}")
    }

    /// Intern every instance a type string names, nested ones included.
    pub(super) fn intern_all(&mut self, owner: usize, ty: &str, at: Span) -> Result<()> {
        for spelled in instance_spellings(ty) {
            self.intern_spelled(owner, spelled, at)?;
        }
        Ok(())
    }

    /// Resolve and intern one `Name<Args>` spelling, written in `owner`.
    pub(super) fn intern_spelled(
        &mut self,
        owner: usize,
        spelled: &str,
        at: Span,
    ) -> Result<usize> {
        let plain = innermost(spelled);
        let Some((head, args)) = split_instance(plain) else {
            return Err(err("KS_TYPE", at, &unknown_type(spelled)));
        };
        let gid = self
            .lookup(owner, head)
            .ok_or_else(|| err("KS_TYPE", at, &unknown_type(head)))?;
        if !self.generic_declaration(gid) {
            return Err(err(
                "KS_TYPE",
                at,
                text!("This type takes no type arguments"),
            ));
        }
        let wanted = self.declarations[gid].params.len();
        if args.len() != wanted {
            return Err(err(
                "KS_TYPE",
                at,
                &format!("{head} takes {wanted} type arguments, not {}", args.len()),
            ));
        }
        let mut kinds = vec![];
        for arg in args {
            let held = innermost(arg);
            let kind = if held.contains('<') {
                let id = self.intern_spelled(owner, held, at)?;
                replaced(arg, held, &format!("#{id}"))
            } else {
                self.checked_type(owner, arg, at)?
            };
            kinds.push(kind);
        }
        self.intern_instance(gid, kinds, at)
    }

    /// The ID of `gid` with these argument kinds, made when new.
    pub(super) fn intern_instance(
        &mut self,
        gid: usize,
        args: Vec<String>,
        at: Span,
    ) -> Result<usize> {
        if args.iter().all(|a| a == "any") {
            return Ok(gid);
        }
        let key = (gid, args);
        if let Some(&id) = self.instances.get(&key) {
            return Ok(id);
        }
        let made = self.instance_count.entry(gid).or_default();
        if *made >= MAX_INSTANCES {
            return Err(err(
                "KS_LIMIT",
                at,
                text!("Too many instances of one generic type"),
            ));
        }
        *made += 1;
        let decl = self.declarations[gid];
        let id = if self.constructing {
            self.declarations.len()
        } else {
            let id = self.program.rules.len().max(self.declarations.len());
            while self.declarations.len() < id {
                self.declarations.push(&SIGNATURE);
            }
            self.program.rules.resize(id, placeholder());
            self.program.rules.push(placeholder());
            id
        };
        self.declarations.push(decl);
        self.instances.insert(key.clone(), id);
        self.instance_of.insert(id, key);
        self.instance_sites.insert(id, at);
        if self.constructing {
            self.pending.push(id);
        }
        // Reserve the ID first, so a field naming this instance again ends.
        let owner = self.owner_of(gid);
        for (_, kind) in self.substituted(id) {
            self.intern_all(owner, &kind, at)?;
        }
        if !self.constructing {
            let rule = self.instance_rule(id)?;
            self.program.rules[id] = rule;
        }
        Ok(id)
    }

    /// The members of an instance with its arguments filled in.
    fn substituted(&self, id: usize) -> Vec<(String, String)> {
        let (gid, args) = &self.instance_of[&id];
        let map: Vec<(String, String)> = self.declarations[*gid]
            .params
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        self.declarations[*gid]
            .members
            .iter()
            .map(|(key, kind)| (key.clone(), substitute(kind, &map)))
            .collect()
    }

    /// The rule of an interned instance.
    pub(super) fn instance_rule(&self, id: usize) -> Result<Rule> {
        let (gid, _) = self.instance_of[&id].clone();
        let at = self.instance_sites.get(&id).copied().unwrap_or((0, 0));
        let mut rule = self.filled_rule(gid, self.substituted(id), at)?;
        rule.name = self.instance_name(id).unwrap_or_default();
        self.mark_private(gid, at, &mut rule)?;
        Ok(rule)
    }

    /// The generic declaration's own rule: every variable is `any`.
    pub(super) fn erased_rule(&self, gid: usize, at: Span) -> Result<Rule> {
        let decl = self.declarations[gid];
        self.check_self_naming(gid, at)?;
        let map: Vec<(String, String)> = decl
            .params
            .iter()
            .map(|v| (v.clone(), "any".to_owned()))
            .collect();
        let members = decl
            .members
            .iter()
            .map(|(key, kind)| (key.clone(), substitute(kind, &map)))
            .collect();
        let mut rule = self.filled_rule(gid, members, at)?;
        rule.name = self.instance_name(gid).unwrap_or_default();
        self.mark_private(gid, at, &mut rule)?;
        Ok(rule)
    }

    fn filled_rule(&self, gid: usize, members: Vec<(String, String)>, at: Span) -> Result<Rule> {
        let mut decl = self.declarations[gid].clone();
        decl.members = members;
        decl.params = vec![];
        for (_, kind) in &decl.members {
            if kind.starts_with("fn(") {
                // A signature naming a variable cannot take its ID yet.
                if !self
                    .signatures
                    .contains_key(&(self.owner_of(gid), kind.clone()))
                {
                    return Err(err(
                        "KS_TYPE",
                        at,
                        text!(
                            "A generic field cannot have a function type that names a type parameter yet"
                        ),
                    ));
                }
            }
        }
        make_rule(self, self.owner_of(gid), &decl, at)
    }

    /// A declaration naming itself with other arguments would expand
    /// forever.
    fn check_self_naming(&self, gid: usize, at: Span) -> Result<()> {
        let decl = self.declarations[gid];
        let owner = self.owner_of(gid);
        for (i, (_, kind)) in decl.members.iter().enumerate() {
            let at = decl.spans.get(i).copied().unwrap_or(at);
            for spelled in instance_spellings(kind) {
                let Some((head, args)) = split_instance(spelled) else {
                    continue;
                };
                if self.lookup(owner, head) == Some(gid)
                    && args != decl.params.iter().map(String::as_str).collect::<Vec<_>>()
                {
                    return Err(err(
                        "KS_TYPE",
                        at,
                        text!("A generic type cannot name itself with other arguments"),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Build the rules of instances interned while the context was made.
    pub(super) fn finish_instances(&mut self) -> Result<()> {
        let mut pending = std::mem::take(&mut self.pending);
        maps::sort(&mut pending);
        for id in pending {
            let rule = self
                .instance_rule(id)
                .map_err(|e| in_module(&self.modules[self.owner_of(self.base_of(id))], e))?;
            debug_assert_eq!(self.program.rules.len(), id);
            self.program.rules.push(rule);
        }
        self.constructing = false;
        Ok(())
    }
}

/// Every `Name<..>` type written in a module, with a span to report it at.
pub(super) fn written_instances<'a>(stmts: &'a [Stmt], found: &mut Vec<(Cow<'a, str>, Span)>) {
    use crate::naming::{Item, visit};
    let mut at = (0, 0);
    fn add<'a>(ty: &'a str, at: Span, found: &mut Vec<(Cow<'a, str>, Span)>) {
        for spelled in instance_spellings(ty) {
            found.push((spelled.into(), at));
        }
    }
    visit(stmts, &mut |item| match item {
        Item::Stmt(stmt) => {
            at = (stmt.start, stmt.end);
            match &stmt.kind {
                S::Bind { ty: Some(ty), .. } | S::Constant { ty: Some(ty), .. } => {
                    add(ty, at, found)
                }
                // A generic declaration names its variables. Each instance
                // interns what its members become.
                S::Type(decl) if decl.params.is_empty() => {
                    for (i, (_, kind)) in decl.members.iter().enumerate() {
                        add(kind, decl.spans.get(i).copied().unwrap_or(at), found);
                    }
                }
                S::Fn(f) => function_instances(f, at, found),
                _ => {}
            }
        }
        Item::Function(f) => function_instances(f, at, found),
        Item::Expr(e) => {
            if let E::Fence {
                shape: Some(shape), ..
            } = &e.kind
            {
                add(&shape.0, (shape.1, shape.2), found);
            }
        }
    });
    fn function_instances<'a>(f: &'a Function, at: Span, found: &mut Vec<(Cow<'a, str>, Span)>) {
        for p in &f.params {
            add(&p.ty, (p.start, p.end), found);
        }
        let model = f.params.first().is_some_and(|p| p.name == "self");
        let Some(result) = &f.result else {
            return;
        };
        // Inside the library `Paged<Self>` holds plain maps.
        match queries::holding(result, "map").filter(|_| model) {
            Some(own) => found.push((own.trim_end_matches('?').to_owned().into(), at)),
            None => add(result, at, found),
        }
    }
}
