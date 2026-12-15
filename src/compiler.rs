// Resolve modules, calls and lexical slots once. VM instructions never search package names.
use crate::{
    modules::Module,
    syntax::{Arg, E, Expr, Function, S, Stmt},
    values::{FIELDS, METHODS, TYPES, Val},
    vm::{Body, Fault, Op, Program},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
type Result<T> = std::result::Result<T, Value>;
type Span = (usize, usize);
fn err(code: &str, span: Span, message: &str) -> Value {
    json!({"code":code,"message":message,"start":span.0,"end":span.1})
}
fn span(e: &Expr) -> Span {
    (e.start, e.end)
}
fn ty(t: &str) -> &str {
    match t {
        "text" => "string",
        "number" => "float",
        _ => t,
    }
}
fn known(t: &str) -> bool {
    t.len() <= 256
        && t.split('|').all(|part| {
            let base = part.trim_end_matches('?').trim_end_matches("[]");
            base == "any" || TYPES.contains(&ty(base))
        })
}
fn receiver(t: &str) -> &str {
    let base = t.trim_end_matches('?');
    if base.contains('|') {
        "any"
    } else if base.ends_with("[]") {
        "list"
    } else {
        ty(base)
    }
}
fn literal(e: &Expr) -> Option<std::result::Result<Val, String>> {
    Some(match &e.kind {
        E::Int(i) => Ok(Val::Int(*i)),
        E::Bool(b) => Ok(Val::Bool(*b)),
        E::Float(n) => Ok(Val::Float(*n)),
        E::Null => Ok(Val::Null),
        E::Str(s) => Ok(Val::Str(s.clone())),
        E::Money(s) | E::Duration(s) | E::Handle(s) => Val::literal(s),
        _ => return None,
    })
}

pub struct Compiled {
    pub program: Program,
    pub symbols: Value,
    sources: Vec<(String, Vec<Span>)>,
}
impl Compiled {
    pub fn disassemble(&self) -> Value {
        let bodies:Vec<_>=self.program.bodies.iter().enumerate().map(|(id,body)|{
            let (file,spans)=&self.sources[id];
            let instructions:Vec<_>=body.ops.iter().zip(spans).enumerate()
                .map(|(pc,(op,(start,end)))|json!({"pc":pc,"op":format!("{op:?}"),"start":start,"end":end}))
                .collect();
            json!({"id":id,"file":file,"locals":body.slots,"instructions":instructions})
        }).collect();
        json!({"bodies":bodies,"functions":self.symbols,"strings":self.program.strings,"layouts":self.program.slots})
    }
    pub fn diagnostic(&self, f: Fault) -> Value {
        let (path, spans) = &self.sources[f.body];
        let mut diag = err(&f.code, spans[f.pc], "Execution failed");
        diag["file"] = json!(path);
        diag
    }
}

#[derive(Clone)]
struct Binding {
    slot: usize,
    kind: String,
    mutable: bool,
}
#[derive(Default)]
struct Loop {
    first_local: usize,
    breaks: Vec<usize>,
    continues: Vec<usize>,
}
struct Context<'a> {
    modules: &'a [Module],
    functions: Vec<(usize, &'a Function)>,
    names: Vec<HashMap<&'a str, usize>>,
    program: Program,
    strings: HashMap<String, usize>,
}

// Validate each declaration before any caller binds arguments or emits
// defaults. Completion uses the same checks without compiling function bodies.
pub(crate) fn signatures(module: &Module, first_id: usize) -> Result<HashMap<&str, usize>> {
    let mut names = HashMap::new();
    for stmt in &module.stmts {
        let S::Fn(function) = &stmt.kind else {
            continue;
        };
        let at = (stmt.start, stmt.end);
        let name = function.name.as_str();
        if names.insert(name, first_id + names.len()).is_some()
            || module.imports.contains_key(name)
            || name == "assert"
        {
            return Err(err("KS_DUPLICATE", at, "Duplicate or reserved function"));
        }
        if function.result.as_deref().is_some_and(|t| !known(t)) {
            return Err(err("KS_TYPE", at, "Unknown result type"));
        }
        let mut parameters = HashSet::new();
        for p in &function.params {
            let at = (p.start, p.end);
            if !parameters.insert(&p.name) || module.imports.contains_key(&p.name) {
                return Err(err("KS_DUPLICATE", at, "Duplicate binding"));
            }
            if !known(&p.ty) {
                return Err(err("KS_TYPE", at, "Unknown parameter type"));
            }
            if let Some(default) = &p.default {
                if p.group.is_some() {
                    return Err(err("KS_DEFAULT", at, "A choice cannot have a default"));
                }
                literal(default)
                    .ok_or_else(|| err("KS_DEFAULT", span(default), "Expected a literal default"))?
                    .and_then(|v| v.coerce(ty(&p.ty)))
                    .map_err(|code| err(&code, span(default), "Invalid default"))?;
            }
        }
    }
    Ok(names)
}

fn in_module(module: &Module, mut diagnostic: Value) -> Value {
    diagnostic["file"] = json!(module.path.to_string_lossy());
    diagnostic
}

pub fn compile(modules: &[Module]) -> Result<Compiled> {
    let mut cx = Context {
        modules,
        functions: vec![],
        names: vec![],
        program: Program::default(),
        strings: HashMap::new(),
    };
    let mut symbols = vec![];
    for (m, module) in modules.iter().enumerate() {
        let names = signatures(module, cx.functions.len() + 1).map_err(|e| in_module(module, e))?;
        for s in &module.stmts {
            if let S::Fn(function) = &s.kind {
                let name = function.name.as_str();
                let id = names[name];
                cx.functions.push((m, function));
                let params:Vec<_>=function.params.iter().map(|p|json!({"name":p.name,"type":p.ty,"optional":p.optional,"group":p.group,"default":p.default.is_some()})).collect();
                symbols.push(json!({"id":id,"module":m,"name":name,"exported":function.export,"parameters":params,"result":function.result,"start":s.start,"end":s.end}));
            }
        }
        cx.names.push(names)
    }
    let mut sources = vec![];
    for id in 0..=cx.functions.len() {
        let (m, function, stmts) = if id == 0 {
            (0, None, modules[0].stmts.as_slice())
        } else {
            let (m, f) = cx.functions[id - 1];
            (m, Some(f), f.body.as_slice())
        };
        let mut c = Compiler {
            cx: &mut cx,
            module: m,
            scopes: vec![HashMap::new()],
            live: 0,
            allocated: 0,
            body: Body {
                slots: 0,
                ops: vec![],
            },
            loops: vec![],
            at: (0, 0),
            spans: vec![],
            function,
        };
        c.build(stmts).map_err(|e| in_module(&modules[m], e))?;
        sources.push((modules[m].path.display().to_string(), c.spans));
        c.cx.program.bodies.push(c.body);
    }
    Ok(Compiled {
        program: cx.program,
        sources,
        symbols: json!(symbols),
    })
}
struct Compiler<'a, 'b> {
    cx: &'b mut Context<'a>,
    module: usize,
    function: Option<&'a Function>,
    scopes: Vec<HashMap<String, Binding>>,
    // Nested scopes use the live prefix of a frame. Keep the existing
    // declaration budget independent of the peak frame size.
    live: usize,
    allocated: usize,
    body: Body,
    loops: Vec<Loop>,
    at: Span,
    spans: Vec<Span>,
}

impl Compiler<'_, '_> {
    fn build(&mut self, stmts: &[Stmt]) -> Result<()> {
        if let Some(f) = self.function {
            let mut groups = BTreeMap::new();
            for (i, p) in f.params.iter().enumerate() {
                self.at = (p.start, p.end);
                if let Some(g) = p.group {
                    let entry = groups.entry(g).or_insert((vec![], true));
                    entry.0.push(i);
                    entry.1 &= !p.optional;
                }
                let mut kind = ty(&p.ty).to_string();
                if (p.group.is_some() || p.optional && p.default.is_none()) && !kind.ends_with('?')
                {
                    kind.push('?')
                }
                self.declare(&p.name, kind, false)?;
            }
            for (_, (members, required)) in groups {
                let i = self.layout(members);
                self.emit(Op::Group(i, required));
            }
        }
        self.statements(stmts)?;
        if let Some(f) = self.function {
            if let Some(t) = &f.result
                && t != "any"
                && t != "null"
                && !t.ends_with('?')
                && !returns(stmts)
            {
                return Err(err(
                    "KS_RETURN",
                    self.at,
                    "Function must return a value on every path",
                ));
            }
            self.emit(Op::Null);
            self.emit(Op::Return);
        } else {
            self.emit(Op::Halt);
        }
        Ok(())
    }
    fn layout(&mut self, slots: Vec<usize>) -> usize {
        let i = self.cx.program.slots.len();
        self.cx.program.slots.push(slots);
        i
    }
    fn key(&mut self, text: &str) -> usize {
        if let Some(i) = self.cx.strings.get(text) {
            return *i;
        }
        let i = self.cx.program.strings.len();
        self.cx.program.strings.push(text.into());
        self.cx.strings.insert(text.into(), i);
        i
    }
    fn emit(&mut self, op: Op) -> usize {
        self.spans.push(self.at);
        self.body.ops.push(op);
        self.body.ops.len() - 1
    }
    fn patch(&mut self, i: usize) {
        let dest = self.body.ops.len();
        match &mut self.body.ops[i] {
            Op::Jump(d)
            | Op::BranchFalse(d)
            | Op::KeepTrue(d)
            | Op::KeepFalse(d)
            | Op::RangeEnd(_, _, d)
            | Op::Advance(_, _, d)
            | Op::KeepValue(d) => *d = dest,
            _ => unreachable!(),
        }
    }
    fn slot(&mut self) -> Result<usize> {
        if self.allocated >= 4096 {
            return Err(err("KS_LIMIT", self.at, "Too many locals"));
        }
        self.allocated += 1;
        let i = self.live;
        self.live += 1;
        self.body.slots = self.body.slots.max(self.live);
        Ok(i)
    }
    fn declare(&mut self, name: &str, kind: String, mutable: bool) -> Result<usize> {
        let slot = self.slot()?;
        if self.cx.modules[self.module].imports.contains_key(name)
            || self
                .scopes
                .last_mut()
                .unwrap()
                .insert(
                    name.into(),
                    Binding {
                        slot,
                        kind,
                        mutable,
                    },
                )
                .is_some()
        {
            return Err(err("KS_DUPLICATE", self.at, "Duplicate binding"));
        }
        Ok(slot)
    }
    fn find(&self, name: &str) -> Result<Binding> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name))
            .cloned()
            .ok_or_else(|| err("KS_NAME", self.at, &format!("Unknown name {name}")))
    }
    fn cast(&mut self, actual: &str, expected: &str, value: Option<&Expr>) -> Result<()> {
        let expected = ty(expected);
        let where_ = value.map_or(self.at, span);
        if !known(expected) {
            return Err(err("KS_TYPE", where_, "Unknown declared type"));
        }
        if expected == "any" || actual == expected || Some(actual) == expected.strip_suffix('?') {
            return Ok(());
        }
        let base = expected.trim_end_matches('?');
        if let Some(inner) = base.strip_suffix("[]")
            && !base.contains('|')
            && let Some(Expr {
                kind: E::List(items),
                ..
            }) = value
        {
            for item in items {
                if let Some(lit) = literal(item) {
                    lit.and_then(|v| v.coerce(inner))
                        .map_err(|code| err(&code, span(item), "Invalid list element"))?;
                }
            }
        }
        if let Some(v) = value.and_then(literal) {
            v.and_then(|v| v.coerce(expected))
                .map_err(|code| err(&code, where_, "Value does not satisfy the declared type"))?;
        } else if !(actual == "any"
            || actual.contains('|')
            || base.contains('|')
            || (receiver(actual) == "list" && receiver(base) == "list")
            || actual.ends_with('?')
            || (actual == "null" && expected.ends_with('?'))
            || matches!(
                (actual, base),
                ("int", "float" | "duration")
                    | (
                        "string",
                        "handle" | "filePath" | "money" | "duration" | "email"
                    )
                    | (
                        "money" | "duration" | "handle" | "email" | "filePath",
                        "string"
                    )
            ))
        {
            return Err(err(
                "KS_TYPE",
                where_,
                &format!("Expected {expected}, got {actual}"),
            ));
        }
        let k = self.key(expected);
        self.emit(Op::Cast(k));
        Ok(())
    }
    fn condition(&mut self, e: &Expr) -> Result<()> {
        let t = self.expr(e)?;
        self.cast(&t, "bool", Some(e))
    }
    fn block(&mut self, body: &[Stmt]) -> Result<()> {
        self.scopes.push(HashMap::new());
        self.scoped_statements(body)?;
        self.scopes.pop();
        Ok(())
    }
    fn clear_from(&mut self, start: usize) {
        if start < self.live {
            self.emit(Op::Clear(start, self.live));
        }
    }
    fn scoped_statements(&mut self, body: &[Stmt]) -> Result<()> {
        let start = self.live;
        self.statements(body)?;
        // Loop jumps clean up before branching. Return drops the whole frame.
        if !matches!(
            body.last().map(|s| &s.kind),
            Some(S::Break | S::Continue | S::Return(_))
        ) {
            self.clear_from(start);
        }
        self.live = start;
        Ok(())
    }
    fn begin_loop_body(&mut self) {
        self.loops.push(Loop {
            first_local: self.live,
            ..Loop::default()
        });
    }
    fn statements(&mut self, body: &[Stmt]) -> Result<()> {
        for stmt in body {
            self.at = (stmt.start, stmt.end);
            match &stmt.kind {
                S::Import { .. } | S::Fn(_) => {
                    if self.function.is_some() || self.scopes.len() != 1 {
                        return Err(err(
                            "KS_SCOPE",
                            self.at,
                            "Imports and functions belong at top level",
                        ));
                    }
                }
                S::Bind {
                    mode,
                    name,
                    ty: declared,
                    value,
                } => {
                    if mode == "const" && !constant(value) {
                        return Err(err(
                            "KS_CONST",
                            span(value),
                            "Constant requires a pure constant expression",
                        ));
                    }
                    let actual = self.expr(value)?;
                    let kind = ty(declared.as_deref().unwrap_or(&actual)).to_owned();
                    self.cast(&actual, &kind, Some(value))?;
                    let slot = self.declare(name, kind, mode == "var")?;
                    self.emit(Op::Store(slot));
                }
                S::Assign { name, op, value } => {
                    let b = self.find(name)?;
                    if !b.mutable {
                        return Err(err(
                            "KS_IMMUTABLE",
                            self.at,
                            "Use var for a mutable binding",
                        ));
                    }
                    let actual = if op == "=" {
                        self.expr(value)?
                    } else {
                        self.emit(Op::Load(b.slot));
                        let rhs = self.expr(value)?;
                        self.binary(&b.kind, op.trim_end_matches('='), &rhs)?
                    };
                    self.cast(&actual, &b.kind, if op == "=" { Some(value) } else { None })?;
                    self.emit(Op::Store(b.slot));
                }
                S::Return(v) => {
                    let f = self
                        .function
                        .ok_or_else(|| err("KS_RETURN", self.at, "Return outside a function"))?;
                    let actual = if let Some(e) = v {
                        self.expr(e)?
                    } else {
                        self.emit(Op::Null);
                        "null".into()
                    };
                    if let Some(t) = &f.result {
                        self.cast(&actual, t, v.as_ref())?
                    }
                    self.emit(Op::Return);
                }
                S::Echo(e) => {
                    self.expr(e)?;
                    self.emit(Op::Echo);
                }
                S::Expr(e) => {
                    self.expr(e)?;
                    self.emit(Op::Pop);
                }
                S::If(e, yes, no) => {
                    self.condition(e)?;
                    let jump = self.emit(Op::BranchFalse(0));
                    self.block(yes)?;
                    let end = self.emit(Op::Jump(0));
                    self.patch(jump);
                    self.block(no)?;
                    self.patch(end);
                }
                S::While(e, stmts) => {
                    let begin = self.body.ops.len();
                    self.condition(e)?;
                    let end = self.emit(Op::BranchFalse(0));
                    self.begin_loop_body();
                    self.block(stmts)?;
                    self.loop_end(begin, Some(end), None)?;
                }
                S::For(name, e, stmts) => self.for_loop(name, e, stmts)?,
                S::Break | S::Continue => {
                    let active = self
                        .loops
                        .last()
                        .ok_or_else(|| err("KS_LOOP", self.at, "Expected an enclosing loop"))?;
                    self.clear_from(active.first_local);
                    let mark = self.emit(Op::Jump(0));
                    let l = self.loops.last_mut().unwrap();
                    if matches!(stmt.kind, S::Break) {
                        l.breaks.push(mark)
                    } else {
                        l.continues.push(mark)
                    }
                }
            }
        }
        Ok(())
    }
    fn loop_end(
        &mut self,
        begin: usize,
        end: Option<usize>,
        inc: Option<(usize, usize)>,
    ) -> Result<()> {
        let l = self.loops.pop().unwrap();
        for i in l.continues {
            self.patch(i)
        }
        let advance = inc.map(|(counter, bound)| self.emit(Op::Advance(counter, bound, 0)));
        self.emit(Op::Jump(begin));
        if let Some(i) = advance {
            self.patch(i)
        }
        if let Some(end) = end {
            self.patch(end);
        }
        for i in l.breaks {
            self.patch(i)
        }
        Ok(())
    }
    fn for_loop(&mut self, name: &str, e: &Expr, stmts: &[Stmt]) -> Result<()> {
        self.scopes.push(HashMap::new());
        let (counter, bound) = (self.slot()?, self.slot()?);
        let mut collection = None;
        let mut inclusive = false;
        if let E::Binary(a, op, b) = &e.kind
            && matches!(op.as_str(), ".." | "..=")
        {
            inclusive = op == "..=";
            for (val, slot) in [(a, counter), (b, bound)] {
                let kind = self.expr(val)?;
                self.cast(&kind, "int", Some(val))?;
                self.emit(Op::Store(slot));
            }
        } else {
            let slot = self.slot()?;
            let t = self.expr(e)?;
            self.cast(&t, "list", Some(e))?;
            self.emit(Op::Store(slot));
            self.emit(Op::Load(slot));
            let key = self.key("length");
            self.emit(Op::Field(key, false));
            self.emit(Op::Store(bound));
            self.emit(Op::Int(0));
            self.emit(Op::Store(counter));
            collection = Some(slot);
        }
        // Direct ranges use the iteration variable as the counter and never allocate a list.
        let begin = self.body.ops.len();
        // Inclusive ranges terminate at Advance, including at i64::MAX.
        let end = (!inclusive).then(|| self.emit(Op::RangeEnd(counter, bound, 0)));
        if let Some(slot) = collection {
            let item = self.declare(name, "any".into(), false)?;
            self.emit(Op::Load(slot));
            self.emit(Op::Load(counter));
            self.emit(Op::Index);
            self.emit(Op::Store(item));
        } else {
            if self.cx.modules[self.module].imports.contains_key(name) {
                return Err(err("KS_DUPLICATE", self.at, "Loop variable shadows import"));
            }
            self.scopes.last_mut().unwrap().insert(
                name.into(),
                Binding {
                    slot: counter,
                    kind: "int".into(),
                    mutable: false,
                },
            );
        }
        self.begin_loop_body();
        self.scoped_statements(stmts)?;
        self.loop_end(begin, end, Some((counter, bound)))?;
        // Empty, exhausted and broken iterations join here. The collection
        // and current item occupy consecutive slots after the two integers.
        if let Some(slot) = collection {
            self.clear_from(slot);
        }
        self.live = counter;
        self.scopes.pop();
        Ok(())
    }
    fn binary(&mut self, left: &str, op: &str, right: &str) -> Result<String> {
        let instruction = match (left, op, right) {
            ("int", "+", "int") => Op::AddInt,
            ("int", "-", "int") => Op::SubInt,
            ("int", "*", "int") => Op::MulInt,
            _ => Op::Binary(self.key(op)),
        };
        self.emit(instruction);
        let t = match (left, op, right) {
            (_, "==" | "!=" | "===" | "!==" | "<" | ">" | "<=" | ">=" | "in", _) => "bool",
            ("any", _, _) | (_, _, "any") => "any",
            ("int", ".." | "..=", "int") => "list",
            ("string", "+", _) | (_, "+", "string") => "string",
            ("int", "+" | "-" | "*" | "%", "int") => "int",
            ("int", "**", "int") => "any",
            ("float" | "int", "+" | "-" | "*" | "/" | "%" | "**", "float" | "int") => "float",
            ("money", "+" | "-", "money") => "money",
            ("duration", "+" | "-" | "%", "duration") => "duration",
            ("money", "/", "money") | ("duration", "/", "duration") => "float",
            ("duration" | "money", "*" | "/", "int" | "float") => left,
            ("int" | "float", "*", "duration" | "money") => right,
            _ if left.contains('|') || right.contains('|') => "any",
            _ if left.ends_with('?') || right.ends_with('?') => "any",
            _ => {
                return Err(err(
                    "KS_OPERATOR",
                    self.at,
                    &format!("Unsupported {left} {op} {right}"),
                ));
            }
        };
        Ok(t.into())
    }
    fn expr(&mut self, e: &Expr) -> Result<String> {
        let saved = self.at;
        self.at = span(e);
        let t = self.expression(e)?;
        self.at = saved;
        Ok(t)
    }
    fn expression(&mut self, e: &Expr) -> Result<String> {
        if let Some(lit) = literal(e) {
            let val = lit.map_err(|code| err(&code, self.at, "Invalid literal"))?;
            let op = match &e.kind {
                E::Null => Op::Null,
                E::Bool(b) => Op::Bool(*b),
                E::Int(n) => Op::Int(*n),
                E::Float(n) => Op::Float(*n),
                E::Str(s) => Op::String(self.key(s)),
                E::Handle(s) | E::Duration(s) | E::Money(s) => Op::Literal(self.key(s)),
                _ => unreachable!(),
            };
            self.emit(op);
            return Ok(val.ty().into());
        }
        let kind = match &e.kind {
            E::Name(name) => {
                let b = self.find(name)?;
                self.emit(Op::Load(b.slot));
                return Ok(b.kind);
            }
            E::List(items) | E::Interpolate(items) => {
                if items.len() > 10000 {
                    return Err(err("KS_LIMIT", self.at, "Too many items"));
                }
                for item in items {
                    self.expr(item)?;
                }
                if matches!(e.kind, E::List(_)) {
                    self.emit(Op::List(items.len()));
                    "list"
                } else {
                    self.emit(Op::Join(items.len()));
                    "string"
                }
            }
            E::Map(items) => {
                let mut keys = HashSet::new();
                if items.len() > 10000 {
                    return Err(err("KS_LIMIT", self.at, "Too many keys"));
                }
                for (key, item) in items {
                    if !keys.insert(key) {
                        return Err(err("KS_DUPLICATE", span(item), "Duplicate map key"));
                    }
                    let k = self.key(key);
                    self.emit(Op::String(k));
                    self.expr(item)?;
                }
                self.emit(Op::Map(items.len()));
                "map"
            }
            E::Unary(op, a) => {
                let t = self.expr(a)?;
                if matches!(op.as_str(), "not" | "!") {
                    self.cast(&t, "bool", Some(a))?
                }
                let k = self.key(op);
                self.emit(Op::Unary(k));
                return Ok(if matches!(op.as_str(), "not" | "!") {
                    "bool".into()
                } else {
                    t
                });
            }
            E::Binary(a, op, b) if matches!(op.as_str(), "and" | "or" | "&&" | "||" | "??") => {
                let l = self.expr(a)?;
                if op != "??" {
                    self.cast(&l, "bool", Some(a))?
                }
                let jump = self.emit(match op.as_str() {
                    "and" | "&&" => Op::KeepFalse(0),
                    "??" => Op::KeepValue(0),
                    _ => Op::KeepTrue(0),
                });
                let r = self.expr(b)?;
                if op != "??" {
                    self.cast(&r, "bool", Some(b))?;
                    self.emit(Op::AssertBool);
                }
                self.patch(jump);
                if op == "??" {
                    return Ok(if l == "null" || l.trim_end_matches('?') == r {
                        r
                    } else {
                        "any".into()
                    });
                }
                "bool"
            }
            E::Binary(a, op, b) => {
                let l = self.expr(a)?;
                let r = self.expr(b)?;
                return self.binary(&l, op, &r);
            }
            E::Ternary(cond, a, b) => {
                self.condition(cond)?;
                let no = self.emit(Op::BranchFalse(0));
                let l = self.expr(a)?;
                let end = self.emit(Op::Jump(0));
                self.patch(no);
                let r = self.expr(b)?;
                self.patch(end);
                return Ok(if l == r { l } else { "any".into() });
            }
            E::Index(v, key) => {
                self.expr(v)?;
                self.expr(key)?;
                self.emit(Op::Index);
                "any"
            }
            E::Property(v, name, optional) => {
                let t = self.expr(v)?;
                let key = self.key(name);
                self.emit(Op::Field(key, *optional));
                if t.ends_with('?') && !optional {
                    return Err(err(
                        "KS_NULLABLE",
                        self.at,
                        "Use ?. when reading a nullable value",
                    ));
                }
                let base = receiver(&t);
                if matches!(base, "any" | "map") || base == "null" && *optional {
                    "any"
                } else {
                    let (_, _, kind) = FIELDS
                        .iter()
                        .find(|(recv, n, _)| *recv == base && n == name)
                        .ok_or_else(|| {
                            err("KS_FIELD", (e.end - name.len(), e.end), "Unknown property")
                        })?;
                    if *optional && t.ends_with('?') {
                        return Ok(format!("{kind}?"));
                    }
                    kind
                }
            }
            E::Method(v, name, args) => {
                let t = self.expr(v)?;
                if args.iter().any(|a| a.label.is_some()) {
                    return Err(err(
                        "KS_LABEL",
                        self.at,
                        "This method takes positional values",
                    ));
                }
                let kind = if receiver(&t) == "any" {
                    "any"
                } else {
                    METHODS
                        .iter()
                        .find(|(recv, n, count, _)| {
                            *recv == receiver(&t) && n == name && *count == args.len()
                        })
                        .ok_or_else(|| {
                            err(
                                "KS_METHOD",
                                self.at,
                                "Unknown method or wrong argument count",
                            )
                        })?
                        .3
                };
                for a in args {
                    self.expr(&a.value)?;
                }
                let k = self.key(name);
                self.emit(Op::Method(k, args.len()));
                kind
            }
            E::Call(target, args) => return self.call(target, args),
            _ => unreachable!(),
        };
        Ok(kind.into())
    }
    fn call(&mut self, target: &Expr, args: &[Arg]) -> Result<String> {
        let (owner, name) = match &target.kind {
            E::Name(n) if n == "assert" => {
                if args.len() != 1 || args[0].label.is_some() {
                    return Err(err("KS_ARGUMENT", self.at, "assert expects one condition"));
                }
                self.condition(&args[0].value)?;
                self.emit(Op::Assert);
                return Ok("null".into());
            }
            E::Name(n) => (self.module, n),
            E::Property(receiver, n, false) => {
                let E::Name(alias) = &receiver.kind else {
                    return Err(err("KS_CALL", span(target), "Expected module"));
                };
                let m = self.cx.modules[self.module]
                    .imports
                    .get(alias)
                    .copied()
                    .ok_or_else(|| err("KS_IMPORT", span(receiver), "Unknown import alias"))?;
                (m, n)
            }
            _ => {
                return Err(err(
                    "KS_CALL",
                    span(target),
                    "Expected a function or library export",
                ));
            }
        };
        let id = *self.cx.names[owner]
            .get(name.as_str())
            .ok_or_else(|| err("KS_CALL", span(target), "Unknown function"))?;
        let f = self.cx.functions[id - 1].1;
        if owner != self.module && !f.export {
            return Err(err(
                "KS_PRIVATE",
                span(target),
                "Function is private to its module",
            ));
        }
        let mut layout = vec![];
        let mut seen = HashSet::new();
        let mut groups = HashSet::new();
        let mut definite = HashMap::new();
        let mut named = false;
        for (position, arg) in args.iter().enumerate() {
            let flag = if arg.label.is_some() {
                None
            } else {
                match &arg.value.kind {
                    E::Name(n) => Some((n, true)),
                    E::Unary(op, v) if op == "not" => {
                        if let E::Name(n) = &v.kind {
                            Some((n, false))
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
                .and_then(|(n, b)| {
                    f.params
                        .iter()
                        .position(|p| p.name == *n && p.ty == "bool")
                        .map(|i| (i, b))
                })
            };
            let range = (arg.start, arg.end);
            let i = if let Some(label) = &arg.label {
                named = true;
                f.params
                    .iter()
                    .position(|p| p.name == *label)
                    .ok_or_else(|| err("KS_LABEL", range, "Unknown argument label"))?
            } else if let Some((i, _)) = flag {
                named = true;
                i
            } else {
                if named || f.params.get(position).is_none_or(|p| p.group.is_some()) {
                    return Err(err("KS_ARGUMENT", range, "Expected a named argument"));
                }
                position
            };
            if !seen.insert(i) {
                return Err(err("KS_DUPLICATE", range, "Duplicate argument"));
            }
            let p = &f.params[i];
            let absent = matches!(arg.value.kind, E::Null | E::Bool(false))
                || matches!(flag, Some((_, false)));
            if let Some(g) = p.group
                && !absent
            {
                groups.insert(g);
            }
            if let Some(g) = p.group
                && !absent
                && (flag.is_some() || literal(&arg.value).is_some())
                && let Some(first) = definite.insert(g, range)
            {
                let mut diag = err(
                    "KS_GROUP_CONFLICT",
                    range,
                    "Choose only one named alternative",
                );
                diag["related"] = json!({"start":first.0,"end":first.1});
                return Err(diag);
            }
            if absent && p.group.is_some() {
                self.emit(Op::Null);
            } else if let Some((_, b)) = flag {
                self.emit(Op::Bool(b));
            } else {
                let actual = self.expr(&arg.value)?;
                let expected = if (p.optional || p.group.is_some()) && !p.ty.ends_with('?') {
                    format!("{}?", p.ty)
                } else {
                    p.ty.clone()
                };
                // A computed false is absent even when the choice expects a
                // non-boolean value. Keep literal type errors at compile time.
                let may_be_false = actual
                    .split('|')
                    .any(|part| matches!(part.trim_end_matches('?'), "any" | "bool"));
                if p.group.is_some() && may_be_false && literal(&arg.value).is_none() {
                    let ty = self.key(&expected);
                    self.emit(Op::CastChoice(ty));
                } else {
                    self.cast(&actual, &expected, Some(&arg.value))?;
                }
            }
            layout.push(i);
        }
        for (i, p) in f.params.iter().enumerate() {
            if !p.optional && p.group.is_some_and(|g| !groups.contains(&g)) {
                return Err(err("KS_MISSING", self.at, "Missing required alternative"));
            }
            if seen.contains(&i) {
                continue;
            }
            if let Some(d) = &p.default {
                // The declaration was checked in its own file. Instructions
                // inserted here belong to the caller's whole call expression.
                let t = self.expression(d)?;
                self.cast(&t, &p.ty, Some(d))?;
                layout.push(i);
            } else if !p.optional && p.group.is_none() {
                return Err(err("KS_MISSING", self.at, &format!("Missing {}", p.name)));
            }
        }
        let key = self.layout(layout);
        self.emit(Op::Call(id, key));
        Ok(ty(f.result.as_deref().unwrap_or("any")).into())
    }
}
fn returns(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        S::Return(_) => true,
        S::If(_, a, b) => returns(a) && returns(b),
        _ => false,
    })
}
fn constant(e: &Expr) -> bool {
    match &e.kind {
        E::Unary(_, v) => constant(v),
        E::Binary(a, _, b) => constant(a) && constant(b),
        E::List(items) | E::Interpolate(items) => items.iter().all(constant),
        E::Map(items) => items.iter().all(|(_, v)| constant(v)),
        _ => literal(e).is_some(),
    }
}
