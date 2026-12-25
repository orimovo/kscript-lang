//! One line of `kscript shell`, compiled as if it stood after the lines before
//! it. The numbers of types change with each compilation, so what a variable
//! and its value say about a type is kept by the name of that type.
use super::*;
use crate::{gc, runtime};
use std::{
    cell::RefCell,
    fmt::Write,
    path::{Path, PathBuf},
};

/// A kind that means the same in another compilation.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Kind(Vec<Part>);

#[derive(Clone, Debug, PartialEq)]
enum Part {
    Text(String),
    /// A type by its file.
    Type(PathBuf, String),
    /// `Page<User>`.
    Of(Kind, Vec<Kind>),
    /// The result of a `parallel` block.
    Record(BTreeMap<String, Kind>),
    List(Kind),
    /// A record that a library gives back, which may lack its relations.
    Returned(Kind),
    /// `Paged<Book>` with such records.
    Holding(Kind, Kind),
}

#[derive(Clone)]
pub(crate) struct Variable {
    pub name: String,
    pub kind: Kind,
    mutable: bool,
    model: Option<(Kind, Kind)>,
    pub value: Val,
    /// The types that the value proves to have been checked as.
    marks: BTreeMap<u32, Kind>,
}

struct Bound {
    slot: usize,
    name: String,
    kind: Kind,
    mutable: bool,
    model: Option<(Kind, Kind)>,
}

pub(crate) struct Line {
    pub compiled: Compiled,
    locals: Vec<Val>,
    bound: Vec<Bound>,
    marks: BTreeMap<u32, Kind>,
    /// The `const` names whose value every function sees, and the models.
    constants: HashSet<String>,
    /// The kind of the value that the line shows.
    pub shown: Option<Kind>,
}

/// The name that `let x = x + 1` has until its value is there.
const AGAIN: &str = "#again";

/// The rule IDs in a kind, each with what is written around it.
fn parts(kind: &str, mut id: impl FnMut(usize) -> Part) -> Kind {
    let (mut found, mut rest) = (vec![], kind);
    while let Some(at) = rest.find('#') {
        let digits = &rest[at + 1..];
        let end = digits.find(|c: char| !c.is_ascii_digit());
        let end = end.unwrap_or(digits.len());
        let Ok(n) = digits[..end].parse() else { break };
        found.push(Part::Text(rest[..at].to_owned()));
        found.push(id(n));
        rest = &digits[end..];
    }
    found.push(Part::Text(rest.to_owned()));
    found.retain(|part| !matches!(part, Part::Text(text) if text.is_empty()));
    Kind(found)
}

impl Kind {
    /// The types of the file `entry` that the kind names.
    pub(crate) fn types<'k>(&'k self, entry: &Path, found: &mut Vec<&'k str>) {
        for part in &self.0 {
            match part {
                Part::Text(_) => {}
                Part::Type(file, name) => found.extend((file == entry).then_some(name.as_str())),
                Part::Of(base, args) => {
                    base.types(entry, found);
                    args.iter().for_each(|arg| arg.types(entry, found));
                }
                Part::Record(fields) => {
                    fields.values().for_each(|kind| kind.types(entry, found));
                }
                Part::List(kind) | Part::Returned(kind) => kind.types(entry, found),
                Part::Holding(base, record) => {
                    base.types(entry, found);
                    record.types(entry, found);
                }
            }
        }
    }
}

/// As a person writes it.
impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut kind = String::new();
        self.write(&mut kind)?;
        let open = kind.trim_end_matches('?');
        let null = &kind[open.len()..];
        let mark = if open.starts_with("hidden ") {
            "hidden "
        } else {
            ""
        };
        let item = open[mark.len()..].trim_end_matches("[]");
        let lists = (open.len() - mark.len() - item.len()) / 2;
        let (start, end) = ("list<".repeat(lists), ">".repeat(lists));
        write!(f, "{mark}{start}{item}{end}{null}")
    }
}

impl Kind {
    fn write(&self, f: &mut String) -> std::fmt::Result {
        for part in &self.0 {
            match part {
                Part::Text(text) => f.write_str(text)?,
                Part::Type(_, name) => f.write_str(name)?,
                Part::Of(base, args) => {
                    write!(f, "{base}<")?;
                    for (at, arg) in args.iter().enumerate() {
                        write!(f, "{}{arg}", if at > 0 { ", " } else { "" })?;
                    }
                    f.write_str(">")?;
                }
                Part::Record(fields) => {
                    f.write_str("{")?;
                    for (at, (name, kind)) in fields.iter().enumerate() {
                        write!(f, "{}{name}: {kind}", if at > 0 { ", " } else { "" })?;
                    }
                    f.write_str("}")?;
                }
                Part::List(kind) => write!(f, "{kind}[]")?,
                Part::Returned(kind) => write!(f, "{kind}")?,
                Part::Holding(base, record) => write!(f, "{base}<{record}>")?,
            }
        }
        Ok(())
    }
}

impl Context<'_> {
    fn kept_kind(&self, kind: &str) -> Kind {
        parts(kind, |id| self.kept_type(id))
    }

    fn kept_type(&self, id: usize) -> Part {
        let named = |id: usize| self.kept_kind(&format!("#{id}"));
        if let Some((record, _)) = self.returned.iter().find(|r| r.1 == id && r.0 != id) {
            return Part::Returned(named(*record));
        }
        let made = |view: &&(usize, records::View, usize)| view.2 == id;
        if let Some((base, records::View::Returned(record), _)) = self.views.iter().find(made) {
            return Part::Holding(named(*base), named(*record));
        }
        if let Some((base, args)) = self.instance_of.get(&id) {
            let args = args.iter().map(|arg| self.kept_kind(arg)).collect();
            return Part::Of(named(*base), args);
        }
        if let Some((fields, _)) = self.record_ids.iter().find(|(_, made)| **made == id) {
            let fields = fields.iter().map(|(k, v)| (k.clone(), self.kept_kind(v)));
            return Part::Record(fields.collect());
        }
        let rule = &self.program.rules[id];
        if rule.base == "list"
            && let Some(item) = rule.fields.get("#item")
        {
            return Part::List(self.kept_kind(item));
        }
        if let Some(decl) = self.declarations.get(id)
            && let Some(m) =
                (0..self.type_ids.len()).find(|&m| self.type_ids[m].get(&*decl.name) == Some(&id))
        {
            return Part::Type(self.modules[m].path.clone(), decl.name.clone());
        }
        // What is left has no name. Its value is still checked when it is used.
        Part::Text(if rule.hidden { "any" } else { rule.base }.to_owned())
    }

    /// The kind in this compilation, or nothing when a type is not there.
    fn kind_again(&mut self, kind: &Kind) -> Result<Option<String>> {
        let mut out = String::new();
        for part in &kind.0 {
            if let Part::Text(text) = part {
                out.push_str(text);
                continue;
            }
            let Some(id) = self.type_again(part)? else {
                return Ok(None);
            };
            let _ = write!(out, "#{id}");
        }
        Ok(Some(out))
    }

    fn id_again(&mut self, kind: &Kind) -> Result<Option<usize>> {
        Ok(self.kind_again(kind)?.as_deref().and_then(rule_id))
    }

    fn type_again(&mut self, part: &Part) -> Result<Option<usize>> {
        Ok(match part {
            Part::Text(_) => None,
            Part::Type(file, name) => {
                let owner = self.modules.iter().position(|m| m.path == *file);
                owner.and_then(|m| self.type_ids[m].get(name.as_str()).copied())
            }
            Part::Of(base, args) => {
                let Some(base) = self.id_again(base)? else {
                    return Ok(None);
                };
                let mut kinds = vec![];
                for arg in args {
                    let Some(kind) = self.kind_again(arg)? else {
                        return Ok(None);
                    };
                    kinds.push(kind);
                }
                Some(self.intern_instance(base, kinds, (0, 0))?)
            }
            Part::Record(fields) => {
                let mut kinds = BTreeMap::new();
                for (name, kind) in fields {
                    let Some(kind) = self.kind_again(kind)? else {
                        return Ok(None);
                    };
                    kinds.insert(name.clone(), kind);
                }
                Some(self.record(kinds))
            }
            Part::List(item) => {
                let Some(item) = self.kind_again(item)? else {
                    return Ok(None);
                };
                let held = |r: &Rule| r.base == "list" && r.fields.get("#item") == Some(&item);
                let known = self.program.rules.iter().position(held);
                match (known, rule_id(&item).filter(|_| !item.ends_with('?'))) {
                    (None, Some(id)) => Some(self.list_rule(id)),
                    (known, _) => known,
                }
            }
            Part::Returned(record) => self.id_again(record)?.map(|id| self.returned(id)),
            Part::Holding(base, record) => match (self.id_again(base)?, self.id_again(record)?) {
                (Some(base), Some(record)) => {
                    let copy = self.returned(record);
                    Some(self.returned_instance(base, record, copy))
                }
                _ => None,
            },
        })
    }
}

/// What a mark says beside the number of a type.
const FLAGS: u32 = gc::MEMBER | gc::UNPROVED;

/// Calls `f` with the mark of every map in the value.
fn each_mark(value: &Val, f: &mut impl FnMut(u32)) {
    match value {
        Val::List(items) => {
            // The number of a type in the last compilation says nothing now.
            items.set_checked(0, 0);
            items.iter().for_each(|item| each_mark(item, f));
        }
        Val::Map(items) => {
            f(items.mark());
            items.values().for_each(|item| each_mark(item, f));
        }
        Val::Hidden(inner) => each_mark(inner, f),
        _ => {}
    }
}

/// The value with other marks, and whether that changed anything.
fn marked(value: &Val, marks: &BTreeMap<u32, u32>) -> Option<Val> {
    match value {
        Val::List(items) => {
            let new: Vec<_> = items.iter().map(|item| marked(item, marks)).collect();
            new.iter().any(Option::is_some).then(|| {
                let items = new.into_iter().zip(items.iter());
                Val::List(gc::Shared::new(
                    items
                        .map(|(n, old)| n.unwrap_or_else(|| old.clone()))
                        .collect(),
                ))
            })
        }
        Val::Map(items) => {
            let new: Vec<_> = items.values().map(|item| marked(item, marks)).collect();
            let old = items.mark();
            // The number of a type that has no name would now be another type.
            let mark = marks.get(&old).copied().unwrap_or(match old & !FLAGS {
                0 | gc::TAGGED => old,
                _ => 0,
            });
            (mark != old || new.iter().any(Option::is_some)).then(|| {
                let written = items.written().cloned();
                let mut items = items.clone();
                for (slot, new) in items.make_mut().values_mut().zip(new) {
                    if let Some(new) = new {
                        *slot = new;
                    }
                }
                Val::Map(items.with_mark(mark).with_written(written))
            })
        }
        // One cover stands for hidden and two for private, and both stay.
        Val::Hidden(inner) => Some(Val::Hidden(std::rc::Rc::new(marked(inner, marks)?))),
        _ => None,
    }
}

/// Whether a value holds a function, whose code is that of one compilation.
fn holds_function(value: &Val) -> bool {
    match value {
        Val::Function(_) => true,
        Val::Hidden(inner) => holds_function(inner),
        Val::List(items) => items.iter().any(holds_function),
        Val::Map(items) => !items.metadata.is_empty() || items.values().any(holds_function),
        _ => false,
    }
}

fn names(values: &[&str]) -> String {
    values.join(", ")
}

fn function_error(at: Span, names: &[&str]) -> Value {
    let mut error = err(
        "KS_SHELL_FUNCTION",
        at,
        &format!("{} would hold a function", self::names(names)),
    );
    error["variables"] = json!(names);
    error
}

pub(crate) fn type_error(names: &[&str]) -> Value {
    let mut error = json!({"code":"KS_SHELL_TYPE","message":
        format!("{} still has a value of the type as it was", self::names(names))});
    error["variables"] = json!(names);
    error
}

impl Compiler<'_, '_> {
    /// The variables of the earlier lines, in the first slots.
    fn earlier(&mut self, vars: &[Variable]) -> Result<Vec<Val>> {
        let mut locals = vec![];
        for var in vars {
            let lost = || type_error(&[&var.name]);
            let kind = self.cx.kind_again(&var.kind)?.ok_or_else(lost)?;
            let mut marks = BTreeMap::new();
            for (&mark, kind) in &var.marks {
                let id = self.cx.id_again(kind)?.ok_or_else(lost)?;
                marks.insert(mark, (id as u32 + 2) | mark & FLAGS);
            }
            let model = match &var.model {
                Some((record, fields)) => {
                    let record = self.cx.id_again(record)?.ok_or_else(lost)?;
                    Some((record, self.cx.id_again(fields)?.ok_or_else(lost)?))
                }
                None => None,
            };
            let slot = self.bind(&var.name, kind, var.mutable)?;
            if let Some(b) = self.scopes[0].get_mut(&var.name) {
                b.model = model;
            }
            // Nothing that ran since could have changed it.
            if var.value != Val::Null {
                self.learn(Facts::from([(slot, String::new())]));
            }
            locals.push(marked(&var.value, &marks).unwrap_or_else(|| var.value.clone()));
        }
        Ok(locals)
    }

    /// Compiles the statements of the line. `show` keeps the value of the last
    /// one, and else only what a statement leaves is a value.
    fn line(&mut self, stmts: &[&Stmt], vars: &[Variable], show: bool) -> Result<Option<Kind>> {
        let mut old: Vec<&str> = vars.iter().map(|var| var.name.as_str()).collect();
        let mut shown = None;
        for (at, stmt) in stmts.iter().enumerate() {
            self.at = (stmt.start, stmt.end);
            if let S::Bind { name, .. } | S::Lambda(name, _) = &stmt.kind
                && self.model_factory(name)
            {
                continue;
            }
            if let S::Expr(e) = &stmt.kind
                && at + 1 == stmts.len()
            {
                let kind = self.shown_statement(e, show)?;
                shown = kind.map(|kind| self.cx.kept_kind(&kind));
                continue;
            }
            let mut stmt = (*stmt).clone();
            let mut again = None;
            if let S::Bind { name, .. } | S::Lambda(name, _) = &mut stmt.kind
                && let Some(at) = old.iter().position(|old| old == name)
            {
                old.swap_remove(at);
                again = Some(std::mem::replace(name, AGAIN.to_owned()));
            }
            self.statements(std::slice::from_ref(&stmt))?;
            if let Some(name) = again
                && let Some(binding) = self.scopes[0].remove(AGAIN)
            {
                self.scopes[0].insert(name, binding);
            }
        }
        Ok(shown)
    }

    fn bound(&self) -> Result<Vec<Bound>> {
        let mut bound: Vec<(&String, &Binding)> = self.scopes[0].iter().collect();
        bound.sort_by_key(|(_, b)| b.slot);
        bound.retain(|(name, _)| !name.starts_with('#'));
        let functions = bound.iter().filter(|(_, b)| b.kind == "#lambda");
        let functions: Vec<&str> = functions.map(|(name, _)| name.as_str()).collect();
        if !functions.is_empty() {
            return Err(function_error(self.at, &functions));
        }
        let kind = |id: usize| self.cx.kept_kind(&format!("#{id}"));
        let bound = bound.into_iter().map(|(name, b)| Bound {
            slot: b.slot,
            name: name.clone(),
            kind: self.cx.kept_kind(&b.kind),
            mutable: b.mutable,
            model: b.model.map(|(record, fields)| (kind(record), kind(fields))),
        });
        Ok(bound.collect())
    }

    /// The bindings that later lines get as declarations, not as variables.
    fn constants(&self, stmts: &[&Stmt]) -> HashSet<String> {
        let known = &self.cx.local_constants[self.module];
        let names = stmts.iter().filter_map(|stmt| match &stmt.kind {
            S::Bind { mode, name, .. } => {
                let constant = mode == "const" && matches!(known.get(name.as_str()), Some(Some(_)));
                (constant || self.model_factory(name)).then(|| name.clone())
            }
            _ => None,
        });
        names.collect()
    }

    /// Every type a value may be marked as.
    fn marks(&self) -> BTreeMap<u32, Kind> {
        let ids = 0..self.cx.program.rules.len();
        let kinds = ids.map(|id| (id as u32 + 2, self.cx.kept_type(id)));
        kinds
            .filter(|(_, part)| !matches!(part, Part::Text(_) | Part::List(_)))
            .map(|(mark, part)| (mark, Kind(vec![part])))
            .collect()
    }
}

/// Compiles the statements of the entry from the byte `from` on. Those before
/// it only declare.
pub(crate) fn line(modules: &[Module], vars: &[Variable], from: usize) -> Result<Line> {
    let stmts = modules[0].stmts.iter().filter(|stmt| stmt.start >= from);
    let stmts: Vec<&Stmt> = stmts.collect();
    let compile = |show: bool, every: bool| -> Result<Line> {
        let made = RefCell::new(None);
        let compiled = compile_with_root(
            modules,
            #[cfg(feature = "debug")]
            None,
            #[cfg(feature = "lsp")]
            None,
            every,
            |c| {
                let locals = c.earlier(vars)?;
                let shown = c.line(&stmts, vars, show)?;
                c.emit(Op::Halt);
                *made.borrow_mut() =
                    Some((locals, shown, c.bound()?, c.marks(), c.constants(&stmts)));
                Ok(())
            },
        );
        let compiled: Compiled = compiled?;
        let (locals, shown, bound, marks, constants) = made.take().expect("the root was compiled");
        Ok(Line {
            compiled,
            locals,
            bound,
            marks,
            constants,
            shown,
        })
    };
    let first = match compile(false, false) {
        // Nothing drops the value of the last expression here: it is shown.
        Err(e) if e["code"] == "KS_UNUSED_RESULT" => compile(true, false),
        made => made,
    };
    first.map_err(|first: Value| {
        let every = compile(false, true).err();
        let every = every.filter(|every| every["code"] == first["code"]);
        crate::modules::explained(modules, every.unwrap_or(first))
    })
}

impl Line {
    /// Gives what the line shows and the variables after it.
    pub(crate) fn run(&self, output: &mut runtime::Output) -> std::result::Result<Ran, Fault> {
        self.compiled.program.run_line(self.locals.clone(), output)
    }

    pub(crate) fn constants(&self) -> &HashSet<String> {
        &self.constants
    }

    /// The variables for the next line.
    pub(crate) fn keep(&self, mut locals: Vec<Val>) -> Result<Vec<Variable>> {
        let mut vars = vec![];
        let mut functions = vec![];
        for bound in &self.bound {
            let value = std::mem::replace(&mut locals[bound.slot], Val::Null);
            if holds_function(&value) {
                functions.push(bound.name.as_str());
                continue;
            }
            let mut marks = BTreeMap::new();
            each_mark(&value, &mut |mark| {
                if mark > gc::TAGGED
                    && let Some(kind) = self.marks.get(&(mark & !FLAGS))
                {
                    marks.insert(mark, kind.clone());
                }
            });
            vars.push(Variable {
                name: bound.name.clone(),
                kind: bound.kind.clone(),
                mutable: bound.mutable,
                model: bound.model.clone(),
                value,
                marks,
            });
        }
        if functions.is_empty() {
            return Ok(vars);
        }
        Err(function_error((0, 0), &functions))
    }
}

/// The value of the last expression and the locals.
pub(crate) type Ran = (Option<Val>, Vec<Val>);

impl Variable {
    /// The types of the file `entry` that the variable needs.
    pub(crate) fn types(&self, entry: &Path) -> Vec<&str> {
        let mut found = vec![];
        self.kind.types(entry, &mut found);
        for kind in self.marks.values() {
            kind.types(entry, &mut found);
        }
        if let Some((record, _)) = &self.model {
            record.types(entry, &mut found);
        }
        found
    }
}
