//! The compiler's side of a `view` whose library exports `sealed type Html`.
//! Only view lowering builds [`crate::syntax::E::Markup`]: the parser cannot
//! spell it, so this is the one place a string becomes another module's sealed
//! type, and only a string that the lowering put together.

use super::*;
use crate::syntax::Markup;

impl Compiler<'_, '_> {
    pub(super) fn markup(&mut self, kind: &Markup, alias: &str, value: &Expr) -> Result<String> {
        #[cfg(feature = "host")]
        if matches!(kind, Markup::Input) {
            return self.posted(alias, value);
        }
        #[cfg(feature = "host")]
        if let Markup::Keep(field, changed) = kind {
            return self.kept(field, *changed, alias, value);
        }
        #[cfg(feature = "host")]
        if let Markup::Passed(property) = kind {
            return Ok(self.passed(property, value));
        }
        #[cfg(feature = "host")]
        if let Markup::Names(field) = kind {
            return Ok(self.names(field, value));
        }
        #[cfg(feature = "host")]
        if let Markup::Part(part) = kind {
            let E::List(items) = &value.kind else {
                return Err(sealed_error(span(value)));
            };
            let args: Vec<Arg> = items[1..]
                .iter()
                .map(|item| crate::view_html::argument(item.clone()))
                .collect();
            let (owner, name) = self.component_named(&items[0])?;
            let id = self.cx.names[owner].get(format!("{name}.{part}").as_str());
            let id = *id.ok_or_else(|| {
                let message = "later is for a component that keeps its own values in the page";
                err("KS_ARGUMENT", span(value), message)
            })?;
            return self.bind_call(owner, id, &args, None);
        }
        #[cfg(feature = "host")]
        if let Markup::Told(heard) = kind {
            let (action, open, listener) = &**heard;
            return self.told(action, open, listener, value);
        }
        #[cfg(feature = "host")]
        if let Markup::Files(record) = kind {
            let ty = self.cx.checked_type(self.module, record, self.at)?;
            self.emit(Op::Int(self.files_of(&ty).unwrap_or(0)));
            return Ok("int".into());
        }
        #[cfg(feature = "host")]
        if let Markup::Fits(control) = kind {
            let (record, input) = &**control;
            let hidden = self.fitting(record, input, value)?;
            // What was typed into it is not written back, as for a password.
            if hidden
                && matches!(&value.kind, E::Str(control) if control == "text" || control == "area")
            {
                let secret = self.key("secret");
                self.emit(Op::String(secret));
                return Ok("string".into());
            }
            return self.expr(value);
        }
        if matches!(kind, Markup::Given) {
            let actual = self.expr(value)?;
            let item = actual.trim_end_matches('?');
            let item = item.strip_suffix("[]").unwrap_or(item);
            let base = self.cx.underlying(item);
            let base = base.trim_end_matches('?');
            let plain = base == "null"
                || !matches!(base, "map" | "list" | "bytes" | "function" | "any")
                    && crate::values::TYPES.contains(&base)
                || text_native(base);
            return if item.starts_with("hidden ") {
                Err(err(
                    "KS_HIDDEN",
                    span(value),
                    text!("A page cannot hold a hidden value"),
                ))
            } else if plain {
                Ok(actual)
            } else if base == "any" {
                Err(err(
                    "KS_TYPE",
                    span(value),
                    text!(
                        "A page sends back a value of a known type. Declare one, as in let ids: list<int> = [1]"
                    ),
                ))
            } else {
                Err(err(
                    "KS_TYPE",
                    span(value),
                    text!(
                        "A page sends back text, numbers, booleans and ids. Pass the id, and read the rest in the action"
                    ),
                ))
            };
        }
        let html = self
            .cx
            .checked_type(self.module, &format!("{alias}.Html"), self.at)?;
        let at = span(value);
        let Some(sealed) = rule_id(&html).filter(|&id| self.cx.sealed(id)) else {
            return Err(sealed_error(at));
        };
        // What opens an attribute waits below the value, for a library that
        // does not write it itself.
        let before = match kind {
            Markup::Url(url) if !url.2.is_empty() => Some(&url.2),
            _ => None,
        };
        let before = before.filter(|_| !self.drops(alias));
        if let Some(opening) = before {
            let key = self.key(opening);
            self.emit(Op::String(key));
        }
        let actual = self.expr(value)?;
        // The type itself, so that no map or `any` with other keys passes.
        if matches!(kind, Markup::Page) {
            let modules = &self.cx.modules;
            let owner = modules[self.module].imports.get(alias).copied();
            let page = owner.and_then(|owner| {
                let id = *self.cx.names[owner].get("page")?;
                self.check_access(owner, id, at).ok()?;
                let function = self.cx.functions[id - 1].1;
                let [page, head, body] = function.params.as_slice() else {
                    return None;
                };
                let html = [Some(&*head.ty), Some(&*body.ty), function.result.as_deref()];
                (function.generic.is_none() && html.iter().all(|ty| *ty == Some("Html")))
                    .then_some((owner, &*page.ty))
            });
            let Some((owner, page)) = page else {
                return Err(err(
                    "KS_SIGNATURE",
                    at,
                    text!(
                        "k:page needs a view library that exports page(self: Page, head: Html, body: Html): Html"
                    ),
                ));
            };
            return if actual == self.cx.checked_type(owner, page, self.at)? {
                Ok(actual)
            } else {
                Err(err(
                    "KS_TYPE",
                    at,
                    text!("k:page takes a Page of the view library"),
                ))
            };
        }
        // Anything else would show the token as text.
        if matches!(kind, Markup::Fields) {
            return if actual == html {
                Ok("string".into())
            } else {
                Err(err(
                    "KS_SIGNATURE",
                    at,
                    text!("on:submit needs fields(key: Key) to return the view library's Html"),
                ))
            };
        }
        if matches!(kind, Markup::Seal) {
            return if actual == "string" && !self.copied {
                Ok(html)
            } else {
                Err(sealed_error(at))
            };
        }
        // The escapes that follow are the built-in ones of `string`, not a
        // method of a type over it.
        if matches!(kind, Markup::Json) {
            return if actual == "string" {
                Ok(actual)
            } else {
                Err(err(
                    "KS_TYPE",
                    at,
                    text!("Expected a typed value whose toJson gives a string"),
                ))
            };
        }
        // Another view's `Html` is already markup, so only element text takes
        // it. `Html?` shows nothing when null.
        if rule_id(&actual) == Some(sealed) {
            if !matches!(kind, Markup::Text) {
                return Err(err("KS_TYPE", at, text!("Html belongs in element text")));
            }
            if actual.ends_with('?') {
                let jump = self.emit(Op::KeepValue(0));
                let empty = self.key("");
                self.emit(Op::String(empty));
                self.patch(jump);
            }
            return Ok("string".into());
        }
        if matches!(kind, Markup::Data) {
            self.returnable(&actual, "", at)?;
            return Ok(actual);
        }
        let base = self.cx.underlying(&actual);
        let number = matches!(&*base, "int" | "float");
        if matches!(kind, Markup::Number) && !number {
            return Err(err("KS_TYPE", at, text!("Expected an int or a float here")));
        }
        if matches!(kind, Markup::Css) && !number && base != "string" {
            return Err(err(
                "KS_TYPE",
                at,
                text!("Expected a number or a string here"),
            ));
        }
        let owner = *self.cx.modules[self.module]
            .imports
            .get(alias)
            .ok_or_else(|| sealed_error(at))?;
        // A library with `openUrl` and `tryCss` gives null for a value that it
        // refuses, and the page goes on without it. An older one throws.
        let exports = |name: &str| self.cx.names[owner].contains_key(name);
        let mut refused = None;
        let (name, literals) = match kind {
            Markup::Url(url) if !url.2.is_empty() && self.drops(alias) => {
                let (attribute, next, opening) = &**url;
                // The quote that closes the value is the one in the source.
                let quote = opening.chars().last().unwrap_or('"');
                refused = Some((
                    format!("data-refused={quote}"),
                    format!("An unsafe {attribute} value was left out"),
                ));
                (
                    "openUrl",
                    vec![opening.clone(), attribute.clone(), next.clone()],
                )
            }
            Markup::Url(url) => ("escapeUrl", vec![url.0.clone(), url.1.clone()]),
            Markup::Path => ("escapePath", vec![]),
            Markup::Css if !number && exports("tryCss") => {
                // No property takes a `!`, also not a custom one, so the browser
                // drops the whole declaration.
                refused = Some((
                    "!".into(),
                    text!("An unsafe style value was left out").into(),
                ));
                ("tryCss", vec![])
            }
            Markup::Css if !number => ("escapeCss", vec![]),
            Markup::Asset => ("escapeAsset", vec![]),
            _ => ("escapeValue", vec![]),
        };
        let signature = || {
            err(
                "KS_SIGNATURE",
                at,
                text!(
                    "A view library exports escapeValue(value: any), escapeUrl(value: any, attribute: string, next: string), escapePath(value: any) and, where a view needs them, escapeCss(value: any) and escapeAsset(value: any), each returning string"
                ),
            )
        };
        let id = *self.cx.names[owner].get(name).ok_or_else(signature)?;
        self.check_access(owner, id, at)?;
        let function = self.cx.functions[id - 1].1;
        let mut params = function.params.iter();
        let typed = function.params.len() == literals.len() + 1
            && function.generic.is_none()
            && function.result.as_deref()
                == Some(if refused.is_some() {
                    "string?"
                } else {
                    "string"
                })
            && params.next().is_some_and(|p| p.ty == "any")
            && params.all(|p| p.ty == "string");
        if !typed {
            return Err(signature());
        }
        for literal in &literals {
            let key = self.key(literal);
            self.emit(Op::String(key));
        }
        let layout = self.layout((0..=literals.len()).collect());
        self.emit(Op::Call(id as u32, layout as u32));
        if let Some((instead, warning)) = refused {
            let given = self.emit(Op::KeepValue(0));
            #[cfg(feature = "host")]
            {
                let level = self.key("warn");
                self.emit(Op::String(level));
                let message = self.key(&warning);
                self.emit(Op::String(message));
                self.emit(Op::Null);
                self.emit(Op::Map(0));
                let log = self.key("hostLog");
                self.emit(Op::Host(log));
                self.emit(Op::Pop);
            }
            #[cfg(not(feature = "host"))]
            let _ = warning;
            let instead = self.key(&instead);
            self.emit(Op::String(instead));
            self.patch(given);
        }
        if before.is_some() {
            let plus = self.key("+");
            self.emit(Op::Binary(plus));
        }
        Ok("string".into())
    }

    /// Whether the view library `alias` writes a whole URL attribute itself.
    fn drops(&self, alias: &str) -> bool {
        let owner = self.cx.modules[self.module].imports.get(alias);
        owner.is_some_and(|&owner| self.cx.names[owner].contains_key("openUrl"))
    }

    /// The component that `Row` or `parts.Row` names in the markup.
    #[cfg(feature = "host")]
    fn component_named<'a>(&self, callee: &'a Expr) -> Result<(usize, &'a str)> {
        Ok(match &callee.kind {
            E::Name(name) => (self.module, name),
            E::Property(base, name, false, _) => {
                let alias = match &base.kind {
                    E::Name(alias) => self.cx.modules[self.module].imports.get(alias.as_str()),
                    _ => None,
                };
                let unknown = || err("KS_IMPORT", span(callee), text!("Unknown import alias"));
                (*alias.ok_or_else(unknown)?, name)
            }
            _ => return Err(err("KS_VIEW", span(callee), "Name a component")),
        })
    }

    /// `on:done.Row.more={changed}`: that `Row` has the action `more`, and that
    /// it has each input that `changed` still needs.
    #[cfg(feature = "host")]
    fn told(
        &mut self,
        action: &str,
        open: &[(String, bool)],
        listener: &str,
        value: &Expr,
    ) -> Result<String> {
        let (owner, name) = self.component_named(value)?;
        let names = &self.cx.names[owner];
        let find = |part: &str| names.get(format!("{name}.{part}").as_str()).copied();
        let Some(heard) = find("@heard") else {
            let message = format!("{name} is not a component that draws live pages");
            return Err(err("KS_NAME", self.at, &message));
        };
        self.reachable(owner, *names.get(name).unwrap_or(&heard), self.at)?;
        let Some(id) = find(&format!("@patch:{action}")) else {
            let start = format!("{name}.@patch:");
            let mut known: Vec<&str> = names
                .keys()
                .filter_map(|k| k.strip_prefix(&*start))
                .collect();
            crate::maps::sort(&mut known);
            let message = format!("{name} has no action {action}. It has {}", known.join(", "));
            return Err(err("KS_NAME", self.at, &message));
        };
        let params = &self.cx.functions[id - 1].1.params;
        for (input, needed) in open {
            let message = match params.iter().find(|p| p.name == *input) {
                // A listener could keep it in a field that travels.
                Some(p) if self.concealed(owner, &p.ty)? => {
                    let message = format!(
                        "{name}.{action} takes {input} as a hidden value, which no other component hears. Give {input} another value in the call"
                    );
                    return Err(err("KS_HIDDEN", self.at, &message));
                }
                // Nobody would see that the listener refused it.
                Some(p) if self.unlike(owner, &p.ty, listener, input)? => {
                    let message = format!(
                        "{name}.{action} takes {input} as another type. Give both the same one, or write it in the call"
                    );
                    return Err(err("KS_TYPE", self.at, &message));
                }
                _ if !needed => continue,
                Some(p) if !p.optional && p.default.is_none() => continue,
                // What was left out there would be missing here.
                Some(_) => format!(
                    "{name}.{action} can leave {input} out. Give {input} a default in your action too"
                ),
                None => format!(
                    "{name}.{action} has no input {input}. Give it in the call, as in ({input}: value)"
                ),
            };
            return Err(err("KS_ARGUMENT", self.at, &message));
        }
        let layout = self.layout(vec![]);
        self.emit(Op::Call(heard as u32, layout as u32));
        Ok("string".into())
    }

    /// Whether that type and the one of this input of `listener` have nothing in
    /// common.
    #[cfg(feature = "host")]
    fn unlike(&self, owner: usize, told: &str, listener: &str, input: &str) -> Result<bool> {
        let Some(id) = self.cx.names[self.module].get(listener) else {
            return Ok(false);
        };
        let params = &self.cx.functions[id - 1].1.params;
        let Some(taken) = params.iter().find(|p| p.name == input) else {
            return Ok(false);
        };
        let base = |module, ty: &str| -> Result<String> {
            let ty = self.cx.checked_type(module, ty, self.at)?;
            let base = self.cx.underlying(ty.trim_end_matches('?'));
            Ok(base.trim_end_matches('?').to_owned())
        };
        let (told, taken) = (base(owner, told)?, base(self.module, &taken.ty)?);
        Ok(told != taken && taken != "any" && (told.as_str(), taken.as_str()) != ("int", "float"))
    }

    /// Whether a type is hidden, or holds something hidden.
    #[cfg(feature = "host")]
    fn concealed(&self, module: usize, ty: &str) -> Result<bool> {
        let ty = self.cx.checked_type(module, ty, self.at)?;
        let stays = self.stays(&ty, &mut HashSet::default());
        Ok(stays.is_some_and(|(code, _)| code == "KS_HIDDEN"))
    }

    /// The ID that this field of a component holds or leads to.
    #[cfg(feature = "host")]
    fn names(&mut self, field: &str, value: &Expr) -> String {
        if field == "id" || field.ends_with("Id") {
            return self.passed("", value);
        }
        let start = self.body.ops.len();
        let ty = self.expr(value).unwrap_or_default();
        self.body.ops.truncate(start);
        let plain = ty.trim_end_matches('?');
        let named =
            rule_id(plain).is_some_and(|id| self.cx.program.rules[id].fields.contains_key("id"));
        match named {
            true => self.passed("id", value),
            false => self.none(),
        }
    }

    /// Refuses a control that cannot send what its input takes, and names one
    /// that can. Whether the input is hidden.
    #[cfg(feature = "host")]
    fn fitting(&self, record: &str, input: &str, kind: &Expr) -> Result<bool> {
        let E::Str(control) = &kind.kind else {
            return Ok(false);
        };
        let record = self.cx.checked_type(self.module, record, self.at)?;
        let fields = rule_id(&record).map(|id| &self.cx.program.rules[id].fields);
        let Some(ty) = fields.and_then(|fields| fields.get(input)) else {
            return Ok(false);
        };
        let hidden = ty.starts_with("hidden ");
        let ty = ty.trim_start_matches("hidden ").trim_end_matches('?');
        let item = ty.strip_suffix("[]").map(|item| item.trim_end_matches('?'));
        let file = self.cx.largest_file(item.unwrap_or(ty)).is_some();
        let (takes, better) = match (file, item.is_some()) {
            (true, false) => (&["file"][..], "one file. Use <input type=\"file\">"),
            (true, true) => (
                &["files"][..],
                "a list of files. Use <input type=\"file\" multiple>",
            ),
            (false, true) => (
                &["many", "selects"][..],
                "a list. Use tick boxes with a value, or <select multiple>",
            ),
            _ if self.cx.underlying(ty) == "bool" => (
                &["flag", "one", "select"][..],
                "true or false. Use <input type=\"checkbox\"> without a value",
            ),
            _ => (
                &["text", "secret", "area", "one", "select"][..],
                "one value. Use a text input, <select> or radio buttons",
            ),
        };
        if control == "option" || takes.contains(&control.as_str()) {
            return Ok(hidden);
        }
        let message = format!("This control cannot send {input}, which is {better}");
        Err(err("KS_TYPE", span(kind), &message))
    }

    /// The JSON of a changed field, which the page carries to its next request.
    /// `value` is a local. The visitor can read it, so what may not leave the
    /// server stays in the arguments that the page gives each time.
    #[cfg(feature = "host")]
    fn kept(&mut self, field: &str, changed: bool, alias: &str, value: &Expr) -> Result<String> {
        let at = span(value);
        let start = self.body.ops.len();
        let actual = self.expr(value)?;
        self.body.ops.truncate(start);
        let Some((code, why)) = self.stays(&actual, &mut HashSet::new()) else {
            let expr = |kind| Expr {
                kind,
                ..value.clone()
            };
            let json = expr(E::Method(
                Box::new(value.clone()),
                "toJson".into(),
                vec![],
                at.0,
            ));
            if !actual.ends_with('?') {
                return self.expr(&json);
            }
            let empty = E::Binary(
                Box::new(value.clone()),
                "==".into(),
                Box::new(expr(E::Null)),
            );
            let none = expr(E::Str("null".into()));
            return self.expr(&expr(E::Ternary(
                Box::new(expr(empty)),
                Box::new(none),
                Box::new(json),
            )));
        };
        if changed {
            let message = format!(
                "{field} changes in the page, and the page cannot hold {why}. Keep its id here instead, or let the page pass {field} and change the stored data"
            );
            return Err(err(code, at, &message));
        }
        // Only a run can tell that something changed it after all.
        let owner = self.cx.modules[self.module].imports.get(alias).copied();
        let refuse = owner.and_then(|owner| self.cx.names[owner].get("unkept").copied());
        let id = refuse
            .ok_or_else(|| err("KS_SIGNATURE", at, "Expected unkept(field: string): string"))?;
        let key = self.key(field);
        self.emit(Op::String(key));
        let layout = self.layout(vec![0]);
        self.emit(Op::Call(id as u32, layout as u32));
        Ok("string".into())
    }

    /// What the signature holds of a value that the page passed: the value, or
    /// what names it when it stays on the server. The action itself reports a
    /// property that does not exist.
    #[cfg(feature = "host")]
    fn passed(&mut self, path: &str, value: &Expr) -> String {
        let start = self.body.ops.len();
        let read = |this: &mut Self, value: &Expr, property: &str| {
            let nullable = this.expr(value).is_ok_and(|ty| ty.ends_with('?'));
            this.body.ops.truncate(start);
            let base = Box::new(value.clone());
            let kind = E::Property(base, property.into(), nullable, value.start);
            Expr {
                kind,
                ..value.clone()
            }
        };
        let mut value = value.clone();
        for property in path.split('.').filter(|property| !property.is_empty()) {
            value = read(self, &value, property);
        }
        let value = &value;
        let ty = self.expr(value).unwrap_or_default();
        self.body.ops.truncate(start);
        let plain = ty.trim_end_matches('?');
        let item = plain.strip_suffix("[]").unwrap_or(plain);
        if let Some(ty) = self.travels(value) {
            return ty;
        }
        // It only goes into the signature, which does not show it.
        let shown = Expr {
            kind: E::Method(
                Box::new(value.clone()),
                "reveal".into(),
                vec![],
                value.start,
            ),
            ..value.clone()
        };
        if let Some(ty) = self.travels(&shown) {
            return ty;
        }
        let fields = rule_id(item).map(|id| self.cx.program.rules[id].fields.clone());
        let mut fields = fields.unwrap_or_default();
        let id = fields.remove_entry("id");
        if item != plain {
            // The list of the IDs. Its type does not say what it holds.
            let kept = id.is_some_and(|(_, ty)| self.stays(&ty, &mut HashSet::new()).is_none());
            let mut ids = crate::syntax::fragment("x->map(.id)", 0).expect("a constant expression");
            if let E::Method(list, ..) = &mut ids.kind {
                **list = value.clone();
            }
            let ids = if kept { self.expr(&ids).ok() } else { None };
            return ids.unwrap_or_else(|| {
                self.body.ops.truncate(start);
                self.none()
            });
        }
        let fields: Vec<String> = match id {
            Some((id, _)) => vec![id],
            None => fields.into_keys().collect(),
        };
        let mut named = vec![];
        for field in fields {
            let value = read(self, value, &field);
            if self.travels(&value).is_some() {
                self.body.ops.truncate(start);
                named.push((field, value));
            }
        }
        if named.is_empty() {
            return self.none();
        }
        let named = Expr {
            kind: E::Map(named, vec![]),
            ..value.clone()
        };
        self.expr(&named).unwrap_or_else(|_| self.none())
    }

    #[cfg(feature = "host")]
    fn none(&mut self) -> String {
        self.emit(Op::Null);
        "null".into()
    }

    /// Emits a value that a page can hold.
    #[cfg(feature = "host")]
    fn travels(&mut self, value: &Expr) -> Option<String> {
        let start = self.body.ops.len();
        if let Ok(ty) = self.expr(value)
            && self.stays(&ty, &mut HashSet::new()).is_none()
        {
            return Some(ty);
        }
        self.body.ops.truncate(start);
        None
    }

    /// Why a value of this type stays on the server, if it does.
    #[cfg(feature = "host")]
    fn stays(&self, ty: &str, seen: &mut HashSet<usize>) -> Option<(&'static str, &'static str)> {
        if ty.starts_with("hidden ") {
            return Some(("KS_HIDDEN", "a hidden value"));
        }
        let ty = ty.trim_end_matches('?');
        if let Some(item) = ty.strip_suffix("[]") {
            return self.stays(item, seen);
        }
        let other = Some(("KS_TYPE", "a value of this type"));
        let scalar = |ty: &str| {
            text_native(ty) || matches!(ty, "string" | "int" | "float" | "bool" | "null")
        };
        let Some(id) = rule_id(ty) else {
            return if scalar(ty) { None } else { other };
        };
        if !seen.insert(id) {
            return None;
        }
        if self.cx.is_model(id) {
            return Some(("KS_EXPOSE", "a model"));
        }
        let rule = &self.cx.program.rules[id];
        // The item of a list names its type without the mark.
        if rule.hidden {
            return Some(("KS_HIDDEN", "a hidden value"));
        }
        match rule.base {
            "map" if !rule.fields.is_empty() => {}
            "list" | "tagged" | UNION => {}
            base if scalar(base) => return None,
            _ => return other,
        }
        rule.fields.iter().find_map(|(field, kind)| {
            match rule.private(field) {
                Some(true) => return Some(("KS_HIDDEN", "a private field")),
                // What comes back is data, which never sets it.
                Some(false) => return Some(("KS_PRIVATE", "a private set field")),
                None => {}
            }
            self.stays(kind, seen)
        })
    }

    /// A form sends text, so each input of the record `ty` is read by its own
    /// type. What cannot be read stays as sent, so the typed boundary after
    /// this names the input that failed.
    #[cfg(feature = "host")]
    fn posted(&mut self, ty: &str, value: &Expr) -> Result<String> {
        let ty = self.cx.checked_type(self.module, ty, self.at)?;
        self.expr(value)?;
        let key = self.key(&format!("&{ty}"));
        self.emit(Op::Parse(key));
        Ok("map".into())
    }
}

#[cfg(feature = "host")]
impl Context<'_> {
    /// A `computed` value is read while a page is drawn, any number of times.
    /// So nothing it reaches may have an effect, depend on anything but the
    /// component's fields, or come back to it. The compiled calls are followed,
    /// which covers methods, guards and add-ons too.
    pub(super) fn check_computed(&self, sources: &[(String, Vec<Span>)]) -> Result<()> {
        let bodies: Vec<&Body> = self
            .program
            .bodies
            .iter()
            .chain(self.deferred.iter().map(|d| &d.body))
            .collect();
        let computed = |id: usize| {
            let function = id.checked_sub(1).and_then(|at| self.functions.get(at));
            function.is_some_and(|(_, f)| f.name.contains(".@computed:"))
        };
        // Effects first, each in the value that has it, then cycles.
        for cycles in [false, true] {
            for id in (1..=self.functions.len()).filter(|&id| computed(id)) {
                let mut seen = HashSet::new();
                for (op, &span) in bodies[id].ops.iter().zip(&sources[id].1) {
                    let mut pending = vec![];
                    let mut reason = self.effect(op, &mut pending);
                    while reason.is_none()
                        && let Some(next) = pending.pop()
                    {
                        if cycles && next == id {
                            reason = Some("A computed value cannot depend on itself");
                        } else if (cycles || !computed(next)) && seen.insert(next) {
                            pending.extend(self.next.get(&next).map(|next| next.id));
                            reason = bodies[next]
                                .ops
                                .iter()
                                .find_map(|op| self.effect(op, &mut pending));
                        }
                    }
                    if let Some(message) = reason {
                        let error = err("KS_COMPUTED", span, message);
                        let module = &self.modules[self.functions[id - 1].0];
                        return Err(in_module(module, error));
                    }
                }
            }
        }
        Ok(())
    }

    /// Why a computed value cannot reach `op`, or the functions it leads to.
    fn effect(&self, op: &Op, pending: &mut Vec<usize>) -> Option<&'static str> {
        match *op {
            Op::Call(to, _) | Op::Closure(to, _, _) | Op::Attach(_, to, _) => {
                pending.push(to as usize)
            }
            // Measuring text only reads its argument.
            Op::Host(k) if &*self.program.strings[k] == "hostByteLength" => {}
            Op::Host(_) | Op::Echo => {
                return Some("A computed value only reads the component's fields");
            }
            // What an add-on kept depends on earlier calls and the clock.
            Op::Method(k, _)
                if matches!(
                    &*self.program.strings[k as usize],
                    "#slotGet" | "#slotPut" | "#slotDrop"
                ) =>
            {
                return Some("A computed value cannot use an add-on that keeps results");
            }
            // Which function runs is not known here.
            Op::Apply(_) | Op::Invoke(..) => {
                return Some("A computed value cannot call a function it was given");
            }
            _ => {}
        }
        None
    }
}
