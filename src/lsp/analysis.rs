//! Single-buffer symbol analysis. Never resolve a URI through the filesystem.
//! Definitions come from the parser, inferred types from the compiler. A use
//! points at a declaration ID so two scopes can safely share a spelling.
use super::{Document, Server, starts};
use crate::json::json;
use crate::{
    compiler,
    syntax::{self, Arg, E, Expr, S, Stmt},
    values::{FIELDS, TYPES},
};
use serde_json::Value;
use std::{collections::HashMap, ops::Range, rc::Rc};

pub(super) type Span = Range<usize>;
type Scope = HashMap<String, usize>;
const CHECKPOINT: usize = 256;

pub(super) struct Symbol {
    pub name: String,
    pub kind: &'static str,
    pub ty: String,
    pub signature: String,
    pub docs: String,
    pub span: Span,
    pub selection: Span,
    pub parent: Option<usize>,
    pub exported: bool,
    pub scope_child: bool,
    /// Also written as data: a key of the state, a posted name or an input.
    /// A rename cannot find those.
    pub wire: bool,
    pub visible: Span,
    pub parameters: Vec<usize>,
}

/// A call resolved to a library export, kept for query SQL on hover. The
/// receiver points at the previous link of an arrow chain by its span.
pub(super) struct Link {
    pub name: Span,
    pub receiver: Option<(usize, usize)>,
    pub alias: Rc<str>,
    pub export: String,
    pub args: Vec<super::sql::Arg>,
}

/// The text of an html fence and what its `{…}` may name: slots (view
/// parameters or component fields) and actions (component methods).
pub(super) struct Fence {
    pub body: Span,
    pub slots: Vec<usize>,
    pub actions: Vec<usize>,
    /// `for` and `let` names.
    pub locals: Vec<usize>,
}

pub(super) struct Usage {
    pub span: Span,
    pub id: usize,
    pub write: bool,
}

// Unbound names can denote a declaration in a contract part. Qualified
// names need a checked import edge. Keep the AST spans for interpolation.
pub(super) struct External<'a> {
    pub span: Span,
    pub name: &'a str,
    pub alias: Option<Rc<str>>,
    pub call: bool,
    pub scoped: bool,
}

// Source spellings map to the actual exports. Only a declared group may
// reinterpret a statement body as child calls.
#[derive(Default)]
struct Contract<'a> {
    methods: HashMap<String, Option<&'a str>>,
    modifiers: HashMap<String, &'a str>,
    groups: std::collections::HashSet<String>,
    field: bool,
    typed: bool,
    /// Its named blocks are components: typed fields and any methods.
    component: bool,
    id: [Option<syntax::Refinement>; 3],
    selection: bool,
}

/// The symbols a `view` or `component` block declares.
#[derive(Default)]
struct Names {
    /// What `{…}` may name: parameters, fields and computed values.
    slots: Vec<usize>,
    /// What `on={…}` may name.
    actions: Vec<usize>,
    /// Each method, with where its child starts.
    methods: Vec<(usize, usize)>,
    /// Each `look ui`, which `Card.ui` names.
    looks: Vec<usize>,
}

impl<'a> Contract<'a> {
    fn read(source: &'a str) -> Option<Self> {
        let tree = syntax::parse(source).ok()?;
        let functions = || {
            tree.iter().filter_map(|stmt| match &stmt.kind {
                S::Fn(f) if f.export => Some((stmt, f)),
                _ => None,
            })
        };
        let (_, block) = functions().find(|(_, f)| f.name == "block")?;
        let mut result = Self {
            id: crate::modules::id_types(&tree),
            ..Self::default()
        };
        let member = |f: &syntax::Function| {
            f.name == "member" && f.params.len() == 2 && f.params[0].name == "self"
        };
        result.component =
            functions().any(|(_, f)| f.typed_field()) && functions().any(|(_, f)| member(f));
        for (stmt, f) in functions() {
            result.selection |= f.name == "matches";
            if !compiler::receiver_hook(block, f) {
                continue;
            }
            let export = &source[name_span(source, stmt.start..stmt.end, &f.name)?];
            if let Some(name) = compiler::scope_member(export, "optional")
                .or_else(|| compiler::scope_member(export, "required"))
            {
                result
                    .methods
                    .entry(name)
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some(export));
            } else if compiler::page_hook(block, f) {
                // The page reads path segments, as a guard does.
                let name = compiler::PAGE_MODIFIER.to_owned();
                result.modifiers.entry(name).or_insert(export);
            } else if !compiler::scope_hook(block, f) {
                continue;
            } else if export == "field" && f.params.len() == 3 {
                result.field = true;
                result.typed = f.typed_field();
            } else if let Some(name) = compiler::scope_member(export, "leave") {
                result.groups.insert(name);
            } else if let Some(name) = compiler::scope_member(export, "modify") {
                result.modifiers.insert(name, export);
            } else if let Some(name) = compiler::scope_member(export, "guard") {
                result.modifiers.insert(name, export);
            }
        }
        Some(result)
    }
}

pub(super) struct Analysis<'a> {
    contracts: HashMap<String, Rc<Contract<'a>>>,
    pub doc: &'a Document,
    pub source: &'a str,
    pub docs: Vec<crate::doc::Entry>,
    pub tokens: Vec<(usize, &'a str)>,
    pub symbols: Vec<Symbol>,
    pub uses: Vec<Usage>,
    pub functions: Scope,
    pub types: Scope,
    pub members: HashMap<usize, Scope>,
    /// The names of each component, by where its block starts.
    components: HashMap<usize, Names>,
    /// The methods of a component, by the symbol of its type.
    methods: HashMap<usize, Scope>,
    pub hints: Vec<(usize, String, &'static str)>,
    pub imports: Vec<(Span, String, String)>,
    /// The alias and the identity of each member of an imported bundle.
    pub bundled: Vec<(String, String)>,
    pub external: Vec<External<'a>>,
    pub builtin: HashMap<usize, (Span, String)>,
    pub blocks: Vec<(Span, String)>,
    pub links: HashMap<(usize, usize), Link>,
    /// Html fences of `view` and `component` blocks, for completion.
    pub fences: Vec<Fence>,
    /// KScript tokens inside fences, for highlighting.
    pub fence_tokens: Vec<(usize, &'a str)>,
    /// The name spans of each `<k:…>` and its `</k:…>`.
    pub pairs: Vec<(Span, Span)>,
    /// `for` and `let` names of the fence being read.
    locals: Vec<usize>,
    lines: Vec<usize>,
    utf16_prefix: Vec<usize>,
    scopes: Vec<Scope>,
    pub(super) constants: Scope,
    builder: Option<Rc<str>>,
    parent: Option<usize>,
    /// Names an import lists, with the alias that imports them.
    pub listed: HashMap<String, Rc<str>>,
    /// Typed route literals and what reads their segments.
    pub routing: super::routes::Routing,
    /// Hover text for a field of a result with no declaration behind it, such
    /// as that of `parallel`.
    pub fields: Vec<(Span, String)>,
}

pub(crate) fn doc_comment(source: &str, at: usize) -> String {
    let prefix = &source[..at];
    let mut lines: Vec<_> = prefix
        .lines()
        .rev()
        .skip(usize::from(!prefix.ends_with(['\r', '\n'])))
        .map_while(|line| {
            line.trim()
                .strip_prefix("//")
                .map(|s| s.trim_start_matches('/').trim())
        })
        .take(32)
        .collect();
    lines.reverse();
    let text = lines.join("\n");
    text[..text.floor_char_boundary(4096)].to_owned()
}

pub(super) fn comment(token: &str) -> bool {
    token.starts_with("//") || token.starts_with("/*")
}

/// The type of a value that a function can read from a top-level `const`, as
/// the compiler allows it.
fn written_constant(value: &E) -> Option<&'static str> {
    Some(match value {
        E::Str(_) => "string",
        E::Fence { shape: None, .. } => "string",
        E::Bool(_) => "bool",
        E::Int(_) => "int",
        E::Float(_) => "float",
        E::Money(_) => "money",
        E::Duration(_) => "duration",
        E::Handle(_) => "handle",
        E::Unary(op, of) if op == "-" && matches!(of.kind, E::Int(_)) => "int",
        _ => return None,
    })
}

pub(super) fn name_span(source: &str, span: Span, name: &str) -> Option<Span> {
    let start = span.start;
    syntax::editor_tokens(source.get(span)?)
        .find(|(_, t)| *t == name)
        .map(|(i, _)| start + i..start + i + name.len())
}

/// Use complete declarations before unfinished code. Keep the lexer's
/// comment and literal boundaries even when the last token doesn't close.
pub(super) fn prefix(source: &str) -> Vec<Stmt> {
    let end = syntax::editor_tokens(source)
        .filter(|(_, token)| !comment(token))
        .last()
        .map_or(0, |(i, token)| i + token.len());
    syntax::cursor(&source[..end])
        .map(|(tree, _)| tree)
        .unwrap_or_default()
}

impl<'a> Analysis<'a> {
    pub fn new(doc: &'a Document) -> Self {
        Self::analyze(doc, None)
    }

    pub fn analyze(doc: &'a Document, project: Option<(&'a Server, &str)>) -> Self {
        let source = &doc.text;
        // Long lines must not make semantic token and reference conversion
        // rescan the entire document once per occurrence.
        let mut utf16_prefix = vec![];
        let (mut last, mut units) = (0, 0);
        for i in (0..=source.len()).step_by(CHECKPOINT) {
            let end = source.floor_char_boundary(i);
            units += source[last..end].encode_utf16().count();
            utf16_prefix.push(units);
            last = end;
        }
        let mut this = Self {
            contracts: HashMap::new(),
            utf16_prefix,
            doc,
            source,
            docs: crate::doc::index(source),
            lines: starts(source).collect(),
            tokens: syntax::editor_tokens(source).collect(),
            symbols: vec![],
            uses: vec![],
            hints: vec![],
            imports: vec![],
            bundled: vec![],
            external: vec![],
            blocks: vec![],
            links: HashMap::new(),
            fences: vec![],
            fence_tokens: vec![],
            pairs: vec![],
            locals: vec![],
            builtin: HashMap::new(),
            functions: Scope::new(),
            types: Scope::new(),
            members: HashMap::new(),
            components: HashMap::new(),
            methods: HashMap::new(),
            scopes: vec![Scope::new()],
            constants: Scope::new(),
            builder: None,
            parent: None,
            listed: HashMap::new(),
            routing: Default::default(),
            fields: vec![],
        };
        let mut tree = syntax::parse(source).unwrap_or_else(|_| prefix(source));
        if let Some((server, uri)) = project {
            this.bundles(&mut tree, server, uri);
        }
        this.declarations(&tree);
        this.export_lists();
        if let Some((server, uri)) = project
            && source.contains('{')
        {
            let mut loaded = HashMap::new();
            let mut contracts = HashMap::new();
            for (alias, path) in this.unique_imports() {
                if let Some(target) = path.and_then(|p| server.imported_uri(uri, p, alias))
                    && let Some(contract) = loaded.entry(target.clone()).or_insert_with(|| {
                        Contract::read(&server.snapshot(&target)?.text).map(Rc::new)
                    })
                {
                    contracts.insert(alias.into(), contract.clone());
                }
            }
            this.contracts = contracts;
            // `model Book { … }` also declares the type `Book`.
            let typed = |alias: &str| this.contracts.get(alias).is_some_and(|c| c.typed);
            let id = |alias: &str, word: &str| {
                let words = crate::modules::KEY_TYPES;
                let at = words.iter().position(|known| *known == word)?;
                let decl = this.contracts.get(alias)?.id[at].as_ref()?;
                Some((decl, this.listed.get(word).is_some_and(|a| &**a == alias)))
            };
            let mut declared: Vec<_> = tree
                .iter()
                .filter_map(|stmt| crate::modules::block_type(stmt, &typed, &id))
                .collect();
            for stmts in &mut declared {
                // The factory function has no source name of its own. A
                // header list's enum is not offered either.
                let own = |s: &Stmt| matches!(&s.kind, S::Type(t) if t.name.ends_with(".Id"));
                let id = stmts.iter().skip(2).any(own);
                stmts.truncate(if id { 3 } else { 2 });
                this.declarations(stmts);
                for stmt in &stmts[..2] {
                    if let S::Type(t) = &stmt.kind {
                        this.routing.models.insert(t.name.clone());
                    }
                }
            }
            this.component_blocks(&tree);
        }
        this.statements(&tree, source.len());
        this.link_segments();
        for (&(start, end), (model, text)) in &this.doc.types.paths {
            let owner = model.as_ref().and_then(|name| this.types.get(name));
            let fields = owner.and_then(|id| this.members.get(id));
            match fields.and_then(|fields| fields.get(&source[start..end])) {
                Some(&id) => this.record(start..end, id, false),
                None => this.fields.push((start..end, text.clone())),
            }
        }
        this.uses.sort_unstable_by_key(|u| u.span.start);
        this.hints.sort_by_key(|hint| hint.0);
        this
    }

    pub fn utf16(&self, at: usize) -> usize {
        let checkpoint = at / CHECKPOINT;
        let start = self.source.floor_char_boundary(checkpoint * CHECKPOINT);
        self.utf16_prefix[checkpoint] + self.source[start..at].encode_utf16().count()
    }

    pub fn position(&self, at: usize) -> Value {
        let line = self.lines.partition_point(|&i| i <= at) - 1;
        let character = self.utf16(at) - self.utf16(self.lines[line]);
        json!({"line":line,"character":character})
    }

    pub fn range(&self, span: &Span) -> Value {
        json!({"start": self.position(span.start), "end":self.position(span.end)})
    }

    pub fn selected(&self, at: usize) -> Option<&Usage> {
        self.uses
            .iter()
            .find(|u| u.span.start <= at && at <= u.span.end)
    }

    pub fn visible(&self, at: usize) -> impl Iterator<Item = (usize, &Symbol)> {
        let owner = self
            .symbols
            .iter()
            .position(|s| matches!(s.kind, "function" | "builder") && s.span.contains(&at));
        self.symbols.iter().enumerate().rev().filter(move |(_, s)| {
            s.kind == "function"
                // One that functions see is there from the top of the file.
                || (s.kind == "constant" && (s.exported || s.visible.start == 0))
                || (s.parent == owner
                    && s.visible.contains(&at)
                    && matches!(s.kind, "variable" | "constant" | "parameter"))
        })
    }

    fn declare(
        &mut self,
        span: Span,
        selection: Span,
        kind: &'static str,
        ty: &str,
        signature: String,
    ) -> usize {
        let id = self.symbols.len();
        self.symbols.push(Symbol {
            name: self.source[selection.clone()].into(),
            kind,
            // Inferred types can be reused by many aliases. Never expand a
            // malformed, arbitrarily long annotation once for every use.
            ty: if ty.len() <= 256 {
                ty.into()
            } else {
                "any".into()
            },
            signature,
            docs: if kind == "parameter" {
                String::new()
            } else {
                crate::doc::hover_in(&self.docs, span.start)
                    .unwrap_or_else(|| doc_comment(self.source, span.start))
            },
            visible: span.clone(),
            parent: self.parent,
            exported: false,
            scope_child: false,
            wire: false,
            parameters: vec![],
            span,
            selection: selection.clone(),
        });
        self.record(selection, id, true);
        id
    }

    pub(super) fn record(&mut self, span: Span, id: usize, write: bool) {
        // `names->push(x)` on its own line writes `names`.
        let write = write || self.doc.types.updates.contains(&span.start);
        self.uses.push(Usage { span, id, write });
    }

    pub(super) fn lookup(&self, name: &str) -> Option<usize> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
            .or_else(|| self.constants.get(name).copied())
    }

    /// A name in `export { … }` is a use of its declaration, for definition,
    /// references and rename. The parser keeps the lists out of the tree.
    fn export_lists(&mut self) {
        let mut found = vec![];
        for (span, name) in export_list_names(self.source) {
            let id = self
                .types
                .get(name)
                .or_else(|| self.functions.get(name))
                .or_else(|| self.constants.get(name))
                .copied()
                .or_else(|| self.symbols.iter().position(|s| s.name == name));
            if let Some(id) = id {
                self.symbols[id].exported = true;
                found.push((span, id));
            }
        }
        for (span, id) in found {
            self.record(span, id, false);
        }
    }

    /// Reads `web.view` and the block word `view` as the one alias `web.view`,
    /// as the loader does.
    fn bundles(&mut self, tree: &mut [Stmt], server: &Server, uri: &str) {
        let checked = |bundle: &str| {
            tree.iter().any(|s| match &s.kind {
                S::Import { path, alias, .. } if alias == bundle => {
                    server.workspace.imported(uri, alias, path).is_some()
                }
                _ => false,
            })
        };
        let members = server.workspace.members(uri);
        let members =
            members.filter(|(alias, _)| checked(alias.split('.').next().unwrap_or_default()));
        self.bundled = members
            .map(|(alias, id)| (alias.to_owned(), id.to_owned()))
            .collect();
        if !self.bundled.is_empty() {
            crate::modules::open::name_members(tree, &self.bundled);
        }
    }

    /// The part of a block word's alias that the source has at `start`.
    fn word_span(&self, start: usize, alias: &str) -> Span {
        let written = match self.source[start..].starts_with(alias) {
            true => alias,
            false => alias.rsplit('.').next().unwrap_or(alias),
        };
        start..start + written.len()
    }

    /// Records each member in `web.html`, which its bundle declares.
    fn member_names(&mut self, e: &Expr) {
        if let E::Name(name) = &e.kind
            && let Some((head, _)) = name.split_once('.')
        {
            let mut alias = head.to_owned();
            let mut from = e.start + head.len();
            for member in name.split('.').skip(1) {
                let Some(span) = name_span(self.source, from..e.end, member) else {
                    return;
                };
                from = span.end;
                self.member_name(span, alias.as_str().into());
                alias = format!("{alias}.{member}");
            }
        }
    }

    fn member_name(&mut self, span: Span, bundle: Rc<str>) {
        self.external.push(External {
            name: &self.source[span.clone()],
            span,
            alias: Some(bundle),
            call: false,
            scoped: false,
        });
    }

    /// Whether the file imports a library as `alias`, or as a member.
    fn imported(&self, alias: &str) -> bool {
        self.imports.iter().any(|(_, _, name)| name == alias)
            || self.bundled.iter().any(|(name, _)| name == alias)
    }

    fn declarations(&mut self, tree: &[Stmt]) {
        let block = tree.iter().find_map(|s| match &s.kind {
            S::Fn(f) if f.export && f.name == "block" => Some(f),
            _ => None,
        });
        let hoisted = &self.doc.types.constants;
        for s in tree {
            // A tagged enum's payload record is no declaration in the source.
            if matches!(&s.kind, S::Type(t) if t.name.contains('#')) {
                continue;
            }
            let span = s.start..s.end;
            let (name, kind, ty) = match &s.kind {
                S::Fn(f) if f.builder.is_some() => (
                    &f.builder.as_ref().unwrap().name,
                    "builder",
                    f.result.as_deref().unwrap_or("any"),
                ),
                S::Fn(f) => (&f.name, "function", f.result.as_deref().unwrap_or("any")),
                S::Constant { name, ty, value } => (
                    name,
                    "constant",
                    ty.as_deref()
                        .or_else(|| written_constant(&value.kind))
                        .unwrap_or(match &value.kind {
                            E::Regex(_) => "regex",
                            _ => "any",
                        }),
                ),
                // A `const` that functions see, wherever it is written.
                S::Bind {
                    mode,
                    name,
                    ty,
                    value,
                } if mode == "const"
                    && (written_constant(&value.kind).is_some()
                        || hoisted.contains(&(value.start, value.end))) =>
                {
                    // The walk over the file types a list or a struct.
                    let ty = ty.as_deref().or_else(|| written_constant(&value.kind));
                    (name, "constant", ty.unwrap_or("any"))
                }
                S::Type(t) => (
                    &t.name,
                    match t.base.as_str() {
                        "interface" => "interface",
                        "enum" => "enum",
                        _ => "type",
                    },
                    t.name.as_str(),
                ),
                S::Reexport {
                    path, member, at, ..
                } => {
                    let line = format!("export import \"{path}\" as {member}");
                    let id = self.declare(span, at.0..at.1, "module", member, line);
                    self.symbols[id].exported = true;
                    continue;
                }
                S::Expr(_) => {
                    for (at, spec, alias) in syntax::app_listing(s).into_iter().flatten() {
                        if let Some((j, t)) = syntax::editor_tokens(&self.source[at.clone()])
                            .find(|(_, t)| t.starts_with(['\'', '"']))
                        {
                            let start = at.start + j + 1;
                            self.imports.push((start..start + t.len() - 2, spec, alias));
                        }
                    }
                    continue;
                }
                S::Import { path, alias, names } => {
                    if let Some((i, t)) = syntax::editor_tokens(&self.source[span.clone()])
                        .find(|(_, t)| t.starts_with(['\'', '"']))
                    {
                        self.imports.push((
                            s.start + i + 1..s.start + i + t.len() - 1,
                            path.clone(),
                            alias.clone(),
                        ));
                    }
                    let module: Rc<str> = alias.as_str().into();
                    for (name, start, end) in names {
                        let span = *start..*end;
                        self.listed.insert(name.clone(), module.clone());
                        self.external.push(External {
                            name: &self.source[span.clone()],
                            span,
                            alias: Some(module.clone()),
                            call: true,
                            scoped: false,
                        });
                    }
                    continue;
                }
                _ => continue,
            };
            // A method of a `type` block writes only its own name, and goes
            // with the type.
            let method = match &s.kind {
                S::Fn(f) => type_method(tree, &f.name),
                _ => None,
            };
            // A nested struct writes only the last part of `Outer.Name`. Its
            // constructor is the same symbol, so a rename reaches both.
            let nested = nested_name(&s.kind);
            if let (Some(_), S::Fn(_)) = (nested, &s.kind) {
                if let Some(&id) = self.types.get(name) {
                    self.functions.insert(name.clone(), id);
                }
                continue;
            }
            let written = method.map_or_else(|| nested.unwrap_or(name), |(_, method)| method);
            let Some((offset, _)) = syntax::editor_tokens(&self.source[span.clone()])
                .filter(|(_, token)| !comment(token) && *token != "export")
                .nth(1)
                .filter(|(_, token)| *token == written)
            else {
                continue;
            };
            let selection = s.start + offset..s.start + offset + written.len();
            let header = match &s.kind {
                S::Fn(f) if f.builder.is_some() => f.params[0].end,
                _ => selection.end,
            };
            let end = syntax::editor_tokens(&self.source[header..s.end])
                .find(|(_, t)| matches!(*t, "{" | "=>"))
                .map_or(s.end, |(i, _)| i + header);
            let signature = match &s.kind {
                S::Bind { .. } => format!("const {written}: {ty}"),
                _ => self.source[s.start..end].trim_end().to_owned(),
            };
            let id = self.declare(span, selection, kind, ty, signature);
            if nested.is_some() {
                self.symbols[id].name.clone_from(name);
            }
            if let S::Fn(f) = &s.kind {
                self.symbols[id].exported = method.map_or(f.export, |(ty, _)| ty.export);
                self.symbols[id].scope_child =
                    block.is_some_and(|block| compiler::scope_child(block, f));
                self.functions.insert(f.name.clone(), id);
                if let Some(p) = f.params.first().filter(|p| p.name == "self") {
                    let form = compiler::editor_name(&f.name, &p.ty);
                    self.functions.insert(form, id);
                }
                self.parent = Some(id);
                for p in &f.params {
                    let mut ty = p.ty.clone();
                    // A `?` after `fn(..)` would read as a nullable result.
                    if (p.group.is_some() || p.optional && p.default.is_none())
                        && !ty.ends_with('?')
                        && !ty.starts_with("fn(")
                    {
                        ty.push('?');
                    }
                    let param = self.declare(
                        p.start..p.end,
                        p.start..p.end,
                        "parameter",
                        &ty,
                        format!("{}: {ty}", p.name),
                    );
                    self.symbols[param].visible = end..s.end;
                    self.symbols[id].parameters.push(param);
                }
                self.parent = None;
            } else if let S::Constant { .. } = &s.kind {
                self.symbols[id].exported = true;
                self.constants.insert(name.clone(), id);
            } else if let S::Bind { .. } = &s.kind {
                self.symbols[id].visible = 0..self.source.len() + 1;
                self.constants.insert(name.clone(), id);
            } else if let S::Type(t) = &s.kind {
                self.symbols[id].exported = t.export;
                self.types.insert(name.clone(), id);
                // An enum without payloads is checked as text.
                let text = t.base == "enum" && t.members.iter().all(|(_, m)| !m.contains('#'));
                let base = if text { "string" } else { &t.base };
                self.routing.bases.insert(name.clone(), base.to_owned());
                self.parent = Some(id);
                let mut fields = Scope::new();
                let mut tokens = syntax::editor_tokens(&self.source[end..s.end])
                    .filter(|(_, token)| !comment(token));
                for (field, ty) in &t.members {
                    let Some((index, _)) = tokens.find(|(_, token)| *token == field) else {
                        break;
                    };
                    let at = end + index..end + index + field.len();
                    // An optional field reads as nullable, as the compiler types it.
                    let nullable = format!("{ty}?");
                    let (kind, actual, signature) = if t.base == "enum" {
                        ("enumMember", &t.name, format!("{}.{field}", t.name))
                    } else {
                        let mark = if t.optional.contains(field) { "?" } else { "" };
                        let signature = format!("{}.{field}{mark}: {ty}", t.name);
                        let read = if mark.is_empty() || ty.ends_with('?') || ty.starts_with("fn(")
                        {
                            ty
                        } else {
                            &nullable
                        };
                        ("property", read, signature)
                    };
                    let member = self.declare(at.clone(), at, kind, actual, signature);
                    fields.insert(field.clone(), member);
                    if t.base == "interface" {
                        // A field and the previous field's type can have the same name.
                        tokens.next();
                        tokens.next();
                        if t.optional.contains(field) {
                            tokens.next();
                        }
                    }
                }
                self.members.insert(id, fields);
                self.parent = None;
            }
        }
    }

    fn annotations(&mut self, start: usize, end: usize) {
        self.type_names(start, end, false);
    }

    /// `annotation` says that the first word is a type.
    fn type_names(&mut self, start: usize, end: usize, mut annotation: bool) {
        let tokens: Vec<_> = syntax::editor_tokens(&self.source[start..end])
            .filter(|(_, t)| !comment(t))
            .collect();
        let text = |at: usize| tokens.get(at).map_or("", |(_, t)| *t);
        let mut at = 0;
        while at < tokens.len() {
            if annotation {
                let mut path = vec![];
                loop {
                    let (offset, token) = tokens[at];
                    path.push(start + offset..start + offset + token.len());
                    if path.len() == 4 || text(at + 1) != "." || at + 2 >= tokens.len() {
                        break;
                    }
                    at += 2;
                }
                self.type_path(&path);
            }
            // `id from User` and `id from alias.User` name a type too.
            let next = text(at + 1);
            annotation = matches!(text(at), ":" | "->" | "|")
                || text(at) == "from"
                    && (next.starts_with(char::is_uppercase)
                        || next.starts_with(char::is_alphabetic) && text(at + 2) == ".");
            at += 1;
        }
    }

    /// A written type: `Name`, `alias.Name`, `Outer.Name`,
    /// `alias.Outer.Name`, or one of them and the field it derives from.
    pub(super) fn type_path(&mut self, path: &[Span]) {
        let source = self.source;
        let word = |at: &Span| &source[at.clone()];
        let first = word(&path[0]);
        let [_, second, ..] = path else {
            self.type_name(path[0].clone(), first);
            return;
        };
        if let Some(&outer) = self.types.get(first) {
            self.record(path[0].clone(), outer, false);
            let mut owner = outer;
            for at in &path[1..] {
                let full = format!("{first}.{}", word(at));
                if let Some(&id) = self.types.get(&full).filter(|_| owner == outer) {
                    self.record(at.clone(), id, false);
                    owner = id;
                } else if let Some(&id) = self.members.get(&owner).and_then(|m| m.get(word(at))) {
                    self.record(at.clone(), id, false);
                    break;
                }
            }
        } else if let Some(alias) = self.listed.get(first).cloned() {
            self.type_name(path[0].clone(), first);
            self.imported_nested(&path[0], second, alias);
        } else {
            let mut alias: Rc<str> = first.into();
            let mut rest = &path[1..];
            // `web.html.Html`: the longest alias is the library.
            while let [member, _, ..] = rest
                && let longer = format!("{alias}.{}", word(member))
                && self.bundled.iter().any(|(name, _)| *name == longer)
            {
                self.member_name(member.clone(), alias);
                alias = longer.into();
                rest = &rest[1..];
            }
            let second = &rest[0];
            self.external.push(External {
                span: second.clone(),
                name: word(second),
                alias: Some(alias.clone()),
                call: false,
                scoped: false,
            });
            if let Some(third) = rest.get(1) {
                self.imported_nested(second, third, alias);
            }
        }
    }

    /// `Outer.Name` of an imported file, whose symbol has that whole name, or
    /// a component's `Card.add` or `Card.Action.add`.
    fn imported_nested(&mut self, outer: &Span, name: &Span, alias: Rc<str>) {
        let whole = &self.source[outer.start..name.end];
        // Only as one word: a comment or a space can sit between the two.
        if self.source[outer.clone()].starts_with(char::is_uppercase) && name.start == outer.end + 1
        {
            self.external.push(External {
                span: name.clone(),
                name: whole,
                alias: Some(alias),
                call: false,
                scoped: false,
            });
        }
    }

    /// `Card.Action.add` or `alias.Card.Action.add` of an imported file.
    fn imported_action(&mut self, card: &Expr, receiver: &Expr, at: &Span) -> bool {
        let (alias, outer) = match &card.kind {
            E::Name(name) => (self.listed.get(name).cloned(), Some(card.start..card.end)),
            E::Property(base, name, false, _) => match &base.kind {
                E::Name(alias) if self.lookup(alias).is_none() => (
                    Some(alias.as_str().into()),
                    name_span(self.source, base.end..card.end, name),
                ),
                _ => return false,
            },
            _ => return false,
        };
        if let (Some(alias), Some(outer)) = (alias, outer) {
            self.imported_nested(&(outer.start..receiver.end), at, alias);
        }
        false
    }

    /// `Outer.Name` or `alias.Outer.Name` in an expression, with `Name` at `at`.
    fn nested_struct(&mut self, receiver: &Expr, name: &str, at: &Span) -> bool {
        // `Card.Action.add` starts at `Card`.
        let receiver = match &receiver.kind {
            E::Property(card, kind, false, _)
                if kind == "Action"
                    && !name.starts_with(char::is_uppercase)
                    && match &card.kind {
                        E::Name(card) => self.listed.contains_key(card),
                        kind => matches!(kind, E::Property(..)),
                    } =>
            {
                return self.imported_action(card, receiver, at);
            }
            _ => receiver,
        };
        match &receiver.kind {
            E::Name(outer) if self.lookup(outer).is_none() => {
                if let Some(&id) = self.types.get(&format!("{outer}.{name}")) {
                    self.record(at.clone(), id, false);
                    return true;
                }
                if let Some(alias) = self.listed.get(outer).cloned() {
                    self.imported_nested(&(receiver.start..receiver.end), at, alias);
                }
            }
            E::Property(base, outer, false, _) => {
                if let E::Name(alias) = &base.kind
                    && self.lookup(alias).is_none()
                    && self.imported(alias)
                    && let Some(outer) = name_span(self.source, base.end..receiver.end, outer)
                {
                    self.imported_nested(&outer, at, alias.as_str().into());
                }
            }
            _ => {}
        }
        false
    }

    /// An unqualified type written at `span`.
    pub(super) fn type_name(&mut self, span: Span, token: &'a str) {
        if let Some(alias) = self.listed.get(token).or(self.builder.as_ref()) {
            self.external.push(External {
                span,
                name: token,
                alias: Some(alias.clone()),
                call: false,
                scoped: false,
            });
        } else if let Some(&id) = self.types.get(token) {
            self.record(span, id, false);
        } else if TYPES.contains(&token) {
            self.builtin.insert(span.start, (span, token.into()));
        } else {
            self.external.push(External {
                span,
                name: token,
                alias: None,
                call: false,
                scoped: false,
            });
        }
    }

    fn block(&mut self, tree: &[Stmt], end: usize) {
        self.scopes.push(Scope::new());
        self.statements(tree, end);
        self.scopes.pop();
    }

    fn statements(&mut self, tree: &[Stmt], end: usize) {
        for s in tree {
            let span = s.start..s.end;
            if self.parent.is_none() && self.scopes.len() == 1 {
                let label = self.source[span.clone()]
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(80)
                    .collect();
                self.blocks.push((span.clone(), label));
            }
            // A component binds no value of its own.
            if let Some((_, _, value)) = crate::modules::named_block(s)
                && self.components.contains_key(&value.start)
            {
                self.expr(value);
                continue;
            }
            match &s.kind {
                S::Fn(f) => {
                    let Some(&id) = self.functions.get(&f.name) else {
                        continue;
                    };
                    if self.symbols[id].span != span {
                        continue;
                    }
                    let header = if let Some(builder) = &f.builder {
                        self.builder = Some(builder.alias.as_str().into());
                        self.external.push(External {
                            span: self.word_span(s.start, &builder.alias),
                            name: "block",
                            alias: self.builder.clone(),
                            call: true,
                            scoped: false,
                        });
                        if let Some(parent) = &builder.parent
                            && let Some(&target) =
                                self.functions.get(&format!("#{}:{parent}", builder.alias))
                            && let Some(at) = name_span(
                                self.source,
                                self.symbols[id].selection.end..f.params[0].start,
                                parent,
                            )
                        {
                            self.record(at, target, false);
                        }
                        f.params[0].end
                    } else {
                        s.start
                    };
                    self.annotations(header, s.start + self.symbols[id].signature.len());
                    let params = self.symbols[id]
                        .parameters
                        .iter()
                        .map(|&p| (self.symbols[p].name.clone(), p))
                        .collect();
                    // No top-level captures inside a function.
                    let outside = std::mem::replace(&mut self.scopes, vec![params]);
                    self.parent = Some(id);
                    self.route_policies(id, f);
                    for p in &f.params {
                        if let Some(default) = &p.default {
                            self.expr(default);
                        }
                    }
                    self.statements(&f.body, s.end);
                    // Its slots see the `let` lines before the fence.
                    self.returned_view(f);
                    self.parent = None;
                    self.builder = None;
                    self.scopes = outside;
                }
                S::Apply(_, args) => {
                    for arg in args {
                        self.expr(&arg.value);
                    }
                }
                S::AddOn(a) => {
                    for e in a.inputs.iter().filter_map(|p| p.default.as_ref()) {
                        self.expr(e);
                    }
                    if let Some(body) = &a.body {
                        // As in a function, no top-level captures.
                        let outside = std::mem::replace(&mut self.scopes, vec![Scope::new()]);
                        self.block(body, s.end);
                        self.scopes = outside;
                    }
                }
                S::Constant { value, .. } => {
                    self.annotations(s.start, value.start);
                    self.expr(value);
                }
                // The struct around a nested one has read its types already.
                S::Type(_) if nested_name(&s.kind).is_some() => {}
                S::Type(t) if t.base == "interface" => {
                    // The status of an error is a value, not a type.
                    let status = t.choices.first().filter(|_| t.error);
                    if let Some(status) = status {
                        self.expr(status);
                    }
                    self.annotations(status.map_or(s.start, |e| e.end), s.end);
                    for ask in t.asks() {
                        let (field, at) = &ask.field;
                        let own = self.types.get(&t.name).and_then(|id| self.members.get(id));
                        if let Some(&id) = own.and_then(|fields| fields.get(field)) {
                            self.record(at.0..at.1, id, false);
                        }
                        let target = ask.target.iter().map(|(_, at)| at.0..at.1);
                        self.type_path(&target.collect::<Vec<_>>());
                    }
                }
                S::Type(t) if t.mapping.is_some() => {
                    let mapping = t.mapping.as_ref().unwrap();
                    let (target, start, end) = &mapping.target;
                    self.type_names(*start, *end, true);
                    for key in &mapping.keys {
                        let own = self.types.get(target).and_then(|id| self.members.get(id));
                        if let Some(&id) = own.and_then(|fields| fields.get(&key.field)) {
                            self.record(key.start..key.start + key.field.len(), id, false);
                        }
                        if let Some((_, start, end)) = &key.with {
                            self.type_names(*start, *end, true);
                        }
                    }
                }
                // Each struct follows the `=` or a `|`.
                S::Type(t) if t.base == syntax::UNION => {
                    let text = &self.source[s.start..s.end];
                    let equals = syntax::editor_tokens(text).find(|(_, token)| *token == "=");
                    if let Some((at, _)) = equals {
                        self.type_names(s.start + at + 1, s.end, true);
                    }
                }
                S::Bind {
                    mode,
                    name,
                    ty,
                    value,
                } => {
                    let named = match &value.kind {
                        E::Scope(_, args, _) if value.start == s.start => args
                            .first()
                            .filter(|a| a.implicit_name() == Some(name.as_str())),
                        _ => None,
                    };
                    let Some(selection) = named
                        .map(|a| a.start..a.end)
                        .or_else(|| name_span(self.source, s.start..value.start, name))
                    else {
                        continue;
                    };
                    if named.is_none() {
                        self.annotations(selection.end, value.start);
                    }
                    let inferred = self.expr(value);
                    // Declared with the other constants of the file.
                    let declared = self.constants.get(name).copied();
                    if let Some(id) = declared.filter(|&id| self.symbols[id].span == span) {
                        if ty.is_none() && written_constant(&value.kind).is_none() {
                            self.symbols[id].signature = format!("const {name}: {inferred}");
                            self.symbols[id].ty = inferred;
                        }
                        self.scopes.last_mut().unwrap().insert(name.clone(), id);
                        continue;
                    }
                    let kind = if named.is_some() {
                        "builder"
                    } else if mode == "const" {
                        "constant"
                    } else {
                        "variable"
                    };
                    let actual = ty.as_deref().unwrap_or(&inferred);
                    if ty.is_none() && !matches!(actual, "any" | "null") {
                        self.hints
                            .push((selection.end, format!(": {actual}"), "type"));
                    }
                    let id = self.declare(
                        span,
                        selection,
                        kind,
                        actual,
                        format!("{mode} {name}: {actual}"),
                    );
                    self.symbols[id].visible = s.end..end + 1;
                    self.scopes.last_mut().unwrap().insert(name.clone(), id);
                }
                S::Assign {
                    name, path, value, ..
                } => {
                    if let Some(id) = self.lookup(name) {
                        self.record(s.start..s.start + name.len(), id, true);
                    }
                    for key in path {
                        self.expr(key);
                    }
                    self.expr(value);
                }
                S::For(l) => {
                    let items = &l.items;
                    self.expr(items);
                    if let Some(step) = &l.step {
                        self.expr(step);
                    }
                    self.scopes.push(Scope::new());
                    let range =
                        matches!(&items.kind,E::Binary(_,op,_) if matches!(op.as_str(),".."|"..="));
                    let mut from = s.start;
                    for (name, ty) in [
                        (Some(&l.name), if range { "int" } else { "any" }),
                        (l.value.as_ref(), "any"),
                    ] {
                        let Some(name) = name else { continue };
                        if let Some(selection) = name_span(self.source, from..items.start, name) {
                            from = selection.end;
                            let id = self.declare(
                                span.clone(),
                                selection,
                                "variable",
                                ty,
                                format!("for {name}: {ty}"),
                            );
                            self.symbols[id].visible = items.end..s.end;
                            self.scopes.last_mut().unwrap().insert(name.clone(), id);
                        }
                    }
                    self.block(&l.body, s.end);
                    self.scopes.pop();
                }
                S::Lambda(name, f) => {
                    self.closure_body(f, s.end);
                    if let Some(selection) = name_span(self.source, span.clone(), name) {
                        let id = self.declare(
                            span,
                            selection,
                            "function",
                            f.result.as_deref().unwrap_or("any"),
                            format!("let {name} = fn"),
                        );
                        self.symbols[id].visible = s.end..end + 1;
                        self.scopes.last_mut().unwrap().insert(name.clone(), id);
                    }
                }
                S::Try(body, catches, cleanup) => {
                    let mut previous = body.last().map_or(s.start, |s| s.end);
                    self.block(body, previous);
                    for catch in catches {
                        self.scopes.push(Scope::new());
                        let first = catch
                            .filter
                            .as_ref()
                            .map(|e| e.start)
                            .or_else(|| catch.body.first().map(|s| s.start))
                            .unwrap_or(previous);
                        let last = catch.body.last().map_or(first, |s| s.end);
                        if catch.kind.is_some() {
                            self.type_names(catch.kind_at.0, catch.kind_at.1, true);
                        }
                        // One declared error gives the binding its fields.
                        let declared = catch.kind.as_deref().filter(|k| {
                            self.types
                                .get(*k)
                                .is_some_and(|id| self.members.contains_key(id))
                        });
                        if previous <= first
                            && let Some(selection) = name_span(
                                self.source,
                                if catch.kind.is_some() {
                                    catch.kind_at.1..first
                                } else {
                                    previous..first
                                },
                                &catch.name,
                            )
                        {
                            let id = self.declare(
                                selection.clone(),
                                selection,
                                "variable",
                                declared.unwrap_or("map"),
                                declared.map_or_else(
                                    || format!("catch {}", catch.name),
                                    |kind| format!("catch {kind} as {}", catch.name),
                                ),
                            );
                            self.symbols[id].visible = first..last;
                            self.scopes
                                .last_mut()
                                .unwrap()
                                .insert(catch.name.clone(), id);
                        }
                        if let Some(filter) = &catch.filter {
                            self.expr(filter);
                        }
                        self.statements(&catch.body, last);
                        self.scopes.pop();
                        previous = last;
                    }
                    self.block(cleanup, s.end);
                }
                S::If(branches, no) => {
                    for (test, yes) in branches {
                        self.expr(test);
                        self.block(yes, yes.last().map_or(s.end, |s| s.end));
                    }
                    self.block(no, s.end);
                }
                S::While(test, body) => {
                    self.expr(test);
                    self.block(body, s.end);
                }
                S::Expr(e) | S::Echo(e) | S::Return(Some(e)) => {
                    self.expr(e);
                }
                _ => {}
            }
        }
    }

    fn argument(&mut self, function: Option<usize>, position: usize, arg: &Arg) {
        let possible_flag = match &arg.value.kind {
            E::Name(n) => Some(n),
            E::Unary(op, e) if op == "not" => {
                if let E::Name(n) = &e.kind {
                    Some(n)
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(function) = function {
            let params = &self.symbols[function].parameters;
            let named = params.iter().copied().find(|&id| {
                let p = &self.symbols[id];
                arg.label.as_ref() == Some(&p.name)
                    || arg.label.is_none()
                        && possible_flag == Some(&p.name)
                        && p.ty.trim_end_matches('?') == "bool"
                        && self.lookup(&p.name).is_none()
            });
            let expected = named.or_else(|| {
                params
                    .get(position)
                    .copied()
                    .filter(|_| arg.label.is_none())
            });
            if let Some(id) = named {
                if let Some(span) =
                    name_span(self.source, arg.start..arg.end, &self.symbols[id].name)
                {
                    self.record(span, id, false);
                }
                if arg.label.is_none() {
                    return;
                }
            } else if arg.label.is_none()
                && let Some(&param) = params.get(position)
            {
                let name = &self.symbols[param].name;
                if name.len() <= 256 && !matches!(&arg.value.kind,E::Name(n) if n==name) {
                    self.hints
                        .push((arg.start, format!("{name}:"), "parameter"));
                }
            }
            if let Some(id) = expected
                && let E::Name(word) = &arg.value.kind
                && self.lookup(word).is_none()
                && let Some(&ty) = self.types.get(self.symbols[id].ty.trim_end_matches('?'))
                && self.symbols[ty].kind == "enum"
                && let Some(&member) = self.members.get(&ty).and_then(|m| m.get(word))
                && let Some(span) = name_span(self.source, arg.value.start..arg.value.end, word)
            {
                self.record(span, member, false);
                return;
            }
        }
        self.expr(&arg.value);
    }

    /// A function named without being called, as a route names its handler
    /// and guards.
    fn function_reference(&mut self, e: &Expr) {
        if let E::Name(name) = &e.kind
            && self.lookup(name).is_none()
            && let Some(&id) = self.functions.get(name)
        {
            self.record(e.start..e.end, id, false);
        } else if !self.qualified_member(e, true) {
            self.expr(e);
        }
    }

    fn qualified_member(&mut self, e: &Expr, call: bool) -> bool {
        if let E::Property(receiver, name, false, _) = &e.kind
            && let E::Name(alias) = &receiver.kind
        {
            // In a named block the alias itself is the call site. Keep the
            // real export name for references and jump-to-definition.
            let (span, name) = if call && e.block_alias().is_some() {
                (receiver.start..receiver.end, "block")
            } else if self.lookup(alias).is_none()
                && !self.types.contains_key(alias)
                && !self.listed.contains_key(alias)
                && let Some(span) = name_span(self.source, receiver.end..e.end, name)
            {
                let member = &self.source[span.clone()];
                (span, member)
            } else {
                return false;
            };
            // Of a name with forms, the one that the compiler chose here.
            let chosen = self.doc.types.deferred.get(&(e.start, e.end));
            let name = chosen.map_or(name, |(_, form)| form);
            self.external.push(External {
                span,
                name,
                alias: Some(alias.as_str().into()),
                call,
                scoped: false,
            });
            // The caller does not read the receiver of a call.
            if call {
                self.member_names(receiver);
            }
            return true;
        }
        false
    }

    fn closure_body(&mut self, f: &syntax::Function, end: usize) {
        self.scopes.push(Scope::new());
        for param in &f.params {
            let selection = param.start..param.end;
            let id = self.declare(
                selection.clone(),
                selection,
                "parameter",
                &param.ty,
                format!("{}: {}", param.name, param.ty),
            );
            self.symbols[id].visible = param.end..end;
            self.scopes
                .last_mut()
                .unwrap()
                .insert(param.name.clone(), id);
        }
        self.statements(&f.body, end);
        self.returned_view(f);
        self.scopes.pop();
    }

    fn child(&mut self, alias: &Rc<str>, contract: &Contract<'a>, child: &syntax::Child) {
        let depth = self.enter_route(child);
        self.child_body(alias, contract, child);
        self.leave_route(depth);
    }

    fn child_body(&mut self, alias: &Rc<str>, contract: &Contract<'a>, child: &syntax::Child) {
        let span = child.start..child.start + child.name.len();
        let export = if child.property.is_some() {
            contract.field.then_some("field")
        } else if child.method.is_some() {
            contract.methods.get(&child.name).copied().flatten()
        } else if child.look {
            // The name is the import that draws it.
            self.external.push(External {
                span: span.clone(),
                name: "look",
                alias: Some(child.name.as_str().into()),
                call: false,
                scoped: false,
            });
            None
        } else {
            self.source.get(span.clone())
        };
        if let Some(name) = export {
            self.external.push(External {
                span,
                name,
                alias: Some(alias.clone()),
                call: true,
                scoped: child.method.is_none() && child.property.is_none(),
            });
        }
        if let Some(method) = &child.method {
            self.closure_body(method, child.end);
            return;
        }
        // A package's route library is only read in a selected project.
        let group = contract.groups.contains(&child.name)
            || !contract.selection && super::routes::nests_routes(child);
        // Only guard hooks make a reader: `failure: http.forbidden` is none.
        self.route_readers(child, group, |name| {
            contract
                .modifiers
                .get(name)
                .is_some_and(|export| export.starts_with("guard") || export.starts_with("handle"))
        });
        for (i, arg) in child.args.iter().enumerate() {
            if contract.selection
                && !group
                && child.body.is_none()
                && i + 1 == child.args.len()
                && matches!(arg.label.as_deref(), None | Some("handler"))
            {
                if let E::Name(name) = &arg.value.kind
                    && let Some(&id) = self.functions.get(name)
                {
                    self.record(arg.value.start..arg.value.end, id, false);
                    continue;
                }
                if self.qualified_member(&arg.value, true) {
                    continue;
                }
                if let E::List(items) = &arg.value.kind {
                    for item in items {
                        self.function_reference(item);
                    }
                    continue;
                }
            }
            self.expr(&arg.value);
        }
        for modifier in &child.modifiers {
            if !group && let Some(&name) = contract.modifiers.get(&modifier.name) {
                self.external.push(External {
                    span: modifier.start..modifier.start + modifier.name.len(),
                    name,
                    alias: Some(alias.clone()),
                    call: true,
                    scoped: false,
                });
            }
            for (i, arg) in modifier.args.iter().enumerate() {
                let mapping = modifier.name == compiler::READS_MODIFIER
                    && !contract.modifiers.contains_key(&modifier.name);
                if contract.selection && i == 0 && !mapping {
                    self.function_reference(&arg.value);
                } else {
                    self.expr(&arg.value);
                }
            }
        }
        if group {
            for nested in child.children.iter().flatten() {
                self.child(alias, contract, nested);
            }
            for stmt in child.body.iter().flatten() {
                if let Some(nested) = syntax::Child::from_statement(stmt) {
                    self.child(alias, contract, &nested);
                }
            }
        } else if let Some(body) = &child.body {
            self.block(body, child.end);
        }
    }

    /// Declares every component of the file before any code is read, so that a
    /// function above one can name its methods.
    fn component_blocks(&mut self, tree: &[Stmt]) {
        for stmt in tree {
            let Some((exported, name, value)) = crate::modules::named_block(stmt) else {
                continue;
            };
            let E::Scope(target, args, children) = &value.kind else {
                continue;
            };
            let named = args.first().and_then(syntax::Arg::implicit_name) == Some(name);
            if !named
                || !matches!(&target.kind, E::Name(alias)
                    if self.contracts.get(alias).is_some_and(|c| c.component))
            {
                continue;
            }
            // A component has no value, so its type is its one symbol.
            let Some(&ty) = self.types.get(name) else {
                continue;
            };
            if exported && let Some(id) = self.functions.remove(name) {
                self.symbols[id].kind = "slot";
                self.symbols[id].exported = false;
                self.uses.retain(|u| u.id != id);
            }
            let names = self.block_names(args, children, true);
            let mut methods = Scope::new();
            for &(id, _) in &names.methods {
                let s = &mut self.symbols[id];
                s.exported = exported && names.actions.contains(&id);
                methods.insert(s.name.clone(), id);
            }
            for &id in &names.looks {
                let s = &mut self.symbols[id];
                s.exported = exported;
                // Its name is the import's, so it is not renamed here.
                s.wire = true;
                methods.insert(s.name.clone(), id);
            }
            self.methods.insert(ty, methods);
            self.components.insert(value.start, names);
        }
    }

    /// The fields a component method reads as locals. Only a computed value
    /// and a look read the others, and only a look has the methods as handlers.
    fn component_scope(&self, names: &Names, child: &syntax::Child) -> Scope {
        let method = |id: usize| names.methods.iter().any(|m| m.0 == id);
        names
            .slots
            .iter()
            .filter(|&&id| child.look || child.method.is_some() && (child.computed || !method(id)))
            .chain(names.methods.iter().filter(|_| child.look).map(|m| &m.0))
            .map(|&id| (self.symbols[id].name.clone(), id))
            .collect()
    }

    /// The types a component's field or method header names.
    fn component_types(&mut self, child: &syntax::Child) {
        let (start, end) = match (&child.property, &child.method) {
            (Some((start, ty)), _) => (*start, start + ty.len()),
            (_, Some(f)) => {
                let body = f.body.first().map_or(child.end, |s| s.start);
                (child.start, body.max(child.start))
            }
            _ => return,
        };
        if self.source.get(start..end).is_some() {
            self.type_names(start, end, child.property.is_some());
        }
    }

    /// The parameters of each method, known once its body was read.
    fn method_parameters(&mut self, names: &Names, children: &[syntax::Child], wire: bool) {
        for &(id, start) in &names.methods {
            let Some(method) = children
                .iter()
                .find(|c| c.start == start)
                .and_then(|c| c.method.as_ref())
            else {
                continue;
            };
            let parameters: Vec<usize> = method
                .params
                .iter()
                .filter_map(|p| {
                    self.symbols
                        .iter()
                        .position(|s| s.kind == "parameter" && s.selection.start == p.start)
                })
                .collect();
            for &p in &parameters {
                self.symbols[p].wire |= wire;
            }
            self.symbols[id].parameters = parameters;
        }
    }

    /// Declares what a `view` or `component` block names. A view declares
    /// parameters, a component declares fields and methods.
    fn block_names(&mut self, args: &[Arg], children: &[syntax::Child], component: bool) -> Names {
        if !component && !children.iter().any(|c| c.name == "#html") {
            return Names::default();
        }
        let mut methods = vec![];
        let mut slots = vec![];
        let mut actions = vec![];
        let mut looks = vec![];
        let declare = |this: &mut Self,
                       name: &str,
                       at: usize,
                       end: usize,
                       kind,
                       ty: &str,
                       signature: String| {
            let id = this.declare(at..end, at..at + name.len(), kind, ty, signature);
            this.symbols[id].visible = 0..0;
            id
        };
        for arg in args.iter().skip(1) {
            if let (Some(label), Some(ty)) = (&arg.label, type_text(&arg.value)) {
                let id = declare(
                    self,
                    label,
                    arg.start,
                    arg.end,
                    "slot",
                    &ty,
                    format!("{label}: {ty}"),
                );
                slots.push(id);
            }
        }
        for child in children {
            if let Some((_, ty)) = &child.property {
                let id = declare(
                    self,
                    &child.name,
                    child.start,
                    child.end,
                    "slot",
                    ty,
                    format!("{}: {ty}", child.name),
                );
                slots.push(id);
            } else if child.look {
                let signature = format!("look {}", child.name);
                let (start, end) = (child.start, child.end);
                looks.push(declare(
                    self,
                    &child.name,
                    start,
                    end,
                    "action",
                    "action",
                    signature,
                ));
            } else if let Some(method) = &child.method {
                let name_at = child.start
                    + self.source[child.start..child.end]
                        .find(&child.name)
                        .unwrap_or(0);
                let params: Vec<String> = method
                    .params
                    .iter()
                    .map(|p| format!("{}: {}", p.name, p.ty))
                    .collect();
                let result = method
                    .result
                    .as_deref()
                    .map_or(String::new(), |r| format!(": {r}"));
                let word = match (child.action, child.computed) {
                    (true, _) => "action",
                    (_, true) => "computed",
                    _ => "fn",
                };
                let signature = format!("{word} {}({}){result}", child.name, params.join(", "));
                let id = declare(
                    self,
                    &child.name,
                    name_at,
                    child.end,
                    if child.computed { "slot" } else { "action" },
                    match &method.result {
                        Some(ty) if child.computed => ty,
                        _ => "action",
                    },
                    signature,
                );
                if child.computed {
                    slots.push(id);
                }
                methods.push((id, child.start));
                // Only an action completes and resolves in `on={…}`.
                if child.action {
                    actions.push(id);
                }
            }
        }
        if component {
            for &id in slots
                .iter()
                .chain(&actions)
                .chain(methods.iter().map(|m| &m.0))
            {
                self.symbols[id].wire = true;
            }
            // Only markup and other computed values read a computed value.
            for (id, _) in methods.iter().filter(|m| slots.contains(&m.0)) {
                self.symbols[*id].wire = false;
            }
        }
        Names {
            slots,
            actions,
            methods,
            looks,
        }
    }

    /// The method `Card.add`, or the action `Card.Action.add`.
    fn component_method(&self, receiver: &Expr, name: &str) -> Option<usize> {
        let (outer, action) = match &receiver.kind {
            E::Name(outer) => (outer, false),
            E::Property(outer, kind, false, _) if kind == "Action" => match &outer.kind {
                E::Name(outer) => (outer, true),
                _ => return None,
            },
            _ => return None,
        };
        if self.lookup(outer).is_some() {
            return None;
        }
        let id = *self.methods.get(self.types.get(outer)?)?.get(name)?;
        (!action || self.symbols[id].signature.starts_with("action ")).then_some(id)
    }

    /// The type of the component whose method or look this is.
    fn component_of(&self, id: usize) -> Option<usize> {
        let mut owners = self.methods.iter();
        owners
            .find(|(_, methods)| methods.values().any(|&m| m == id))
            .map(|(&ty, _)| ty)
    }

    /// How another file writes a symbol after the import's alias.
    pub(super) fn outside_names(&self, id: usize) -> Vec<String> {
        let symbol = &self.symbols[id];
        let name = &symbol.name;
        // One of several forms is written elsewhere as the call chose it.
        let forms = symbol.kind == "function"
            && self
                .symbols
                .iter()
                .filter(|f| f.kind == "function" && f.name == *name && f.parent == symbol.parent)
                .count()
                > 1;
        if forms
            && let Some((form, _)) = self
                .functions
                .iter()
                .find(|&(key, &at)| at == id && key.contains('\0'))
        {
            return vec![form.clone()];
        }
        // Importers call a method of a `type` block by `#Type.method`.
        let method = self
            .functions
            .iter()
            .find_map(|(key, &at)| (at == id && key.starts_with('#')).then(|| key.clone()));
        self.component_of(id).map_or_else(
            || vec![method.unwrap_or_else(|| name.clone())],
            |ty| {
                let card = &self.symbols[ty].name;
                vec![format!("{card}.{name}"), format!("{card}.Action.{name}")]
            },
        )
    }

    /// An exported action written `Card.add` or `Card.Action.add` elsewhere.
    pub(super) fn exported_method(&self, name: &str) -> Option<usize> {
        let (outer, name) = name.split_once('.')?;
        let action = name.strip_prefix("Action.");
        let methods = self.methods.get(self.types.get(outer)?)?;
        let id = *methods.get(action.unwrap_or(name))?;
        let s = &self.symbols[id];
        (s.exported && (action.is_none() || s.signature.starts_with("action "))).then_some(id)
    }

    /// Reads each `{slot.path}` and `on={action}` in its html fence as the
    /// expression it stands for, so hover, definition, references and rename
    /// use the same model as code.
    fn fence(&mut self, children: &[syntax::Child], names: Names) {
        let Some(fence) = children.iter().find(|c| c.name == "#html") else {
            return;
        };
        let (mut base, mut text) = (0, "");
        for arg in &fence.args {
            match (arg.label.as_deref(), &arg.value.kind) {
                (Some("offset"), E::Int(n)) => base = *n as usize,
                (Some("source"), E::Str(t)) => text = t,
                _ => {}
            }
        }
        // The fence text must be the file's own bytes at its offset.
        if text.is_empty() || self.source.get(base..base + text.len()) != Some(text) {
            return;
        }
        let Names {
            mut slots, actions, ..
        } = names;
        let mut scope = Scope::new();
        for &id in &slots {
            scope.insert(self.symbols[id].name.clone(), id);
        }
        self.scopes.push(scope);
        for locals in children.iter().filter(|c| c.name == "#let") {
            let body = locals.body.as_deref().unwrap_or_default();
            self.statements(body, fence.start);
            slots.extend(self.scope_ids(body));
        }
        self.fence_code(base, text, &actions);
        self.scopes.pop();
        self.fences.push(Fence {
            body: base..base + text.len(),
            slots,
            actions,
            locals: std::mem::take(&mut self.locals),
        });
    }

    /// The symbols that `let` lines declared in the open scope.
    fn scope_ids(&self, body: &[Stmt]) -> Vec<usize> {
        let names = body.iter().filter_map(syntax::local);
        names.filter_map(|name| self.lookup(name)).collect()
    }

    /// A function that returns an html fence, in a file that imports a view
    /// library, names its parameters in `{…}` as a `view` block does. A nested
    /// one also names what is around it, so its slots are every open scope.
    fn returned_view(&mut self, f: &syntax::Function) {
        if !self.imported("view") && !self.bundled.iter().any(|(a, _)| a.ends_with(".view")) {
            return;
        }
        let Some(("html", base, text, _)) = syntax::returned_fence(f) else {
            return;
        };
        if f.result.as_deref().is_some_and(|t| !syntax::view_html(t))
            || self.source.get(base..base + text.len()) != Some(text)
        {
            return;
        }
        // An inner name hides an outer one.
        let names: Scope = self
            .scopes
            .iter()
            .flatten()
            .map(|(n, &id)| (n.clone(), id))
            .collect();
        let mut slots: Vec<_> = names.into_values().collect();
        slots.sort_unstable();
        self.fence_code(base, text, &[]);
        self.fences.push(Fence {
            body: base..base + text.len(),
            slots,
            actions: vec![],
            locals: std::mem::take(&mut self.locals),
        });
    }

    /// `{name.path}` and `on={action}` in fence text that starts at `base`.
    fn fence_path(&mut self, base: usize, text: &str, r: &FenceRef<'_>, actions: &[usize]) {
        let at = base + r.start;
        if let Some(action) = r.input {
            let input = actions
                .iter()
                .find(|&&id| self.symbols[id].name == action)
                .into_iter()
                .flat_map(|&id| &self.symbols[id].parameters)
                .find(|&&id| self.symbols[id].name == r.names[0]);
            if let Some(&id) = input {
                self.record(at..at + r.names[0].len(), id, false);
            }
            return;
        }
        if r.handler {
            let name = &text[r.start..r.start + r.names[0].len()];
            if let Some(&id) = actions.iter().find(|&&id| self.symbols[id].name == name) {
                self.record(at..at + name.len(), id, false);
            }
            return;
        }
        // `{a.b.c}` is the expression `a.b.c`, each part with its span.
        let mut end = at + r.names[0].len();
        let mut expr = Expr {
            kind: E::Name(r.names[0].to_owned()),
            start: at,
            end,
        };
        for name in &r.names[1..] {
            let name_at = end + 1;
            end = name_at + name.len();
            expr = Expr {
                kind: E::Property(Box::new(expr), (*name).to_owned(), false, name_at),
                start: at,
                end,
            };
        }
        self.expr(&expr);
    }

    /// Reads a view's slots and directives as code, so a name used in
    /// `{if done}` renames with its parameter. `for` and `let` names are
    /// locals of their block. A brace that does not parse is skipped.
    fn fence_code(&mut self, base: usize, text: &str, actions: &[usize]) {
        let paths: HashMap<usize, FenceRef<'_>> = fence_references(text)
            .into_iter()
            .map(|r| (r.start, r))
            .collect();
        let mut padded = " ".repeat(base);
        padded.push_str(text);
        let depth = self.scopes.len();
        let mut open: Vec<Span> = vec![];
        let mut at = 0;
        while at < text.len() {
            if text.as_bytes()[at..].starts_with(b"\\{") {
                at += 2;
                continue;
            }
            // By byte: `at` may be inside a character.
            let tag = ["<k:", "</k:"]
                .into_iter()
                .find(|open| text.as_bytes()[at..].starts_with(open.as_bytes()));
            let brace = crate::views::opens(text, at);
            if tag.is_none() && !brace {
                at += 1;
                continue;
            }
            let mut limit = text.len().min(at + 1028);
            while !text.is_char_boundary(limit) {
                limit -= 1;
            }
            // The keyword of a `k:` tag, and where its code starts and stops.
            let start = at + tag.map_or(1, str::len);
            let close = if tag.is_some() {
                syntax::closing_angle(&text[..limit], start)
            } else {
                syntax::closing_brace(&text[..limit], start)
            };
            let Some(close) = close else {
                at += 1;
                continue;
            };
            let word = if tag.is_some() {
                text[start..close]
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .next()
                    .unwrap_or_default()
            } else {
                ""
            };
            let stop = close - usize::from(tag.is_some() && text[..close].ends_with('/'));
            let (from, to) = (base + start, base + stop);
            let mut code = from + word.len();
            at = close + 1;
            // `k:name`, without the angle brackets.
            let named = base + start - 2..base + start + word.len();
            if tag != Some("</k:") {
                let tokens: Vec<_> = syntax::editor_tokens(&self.source[from..to])
                    .map(|(i, t)| (from + i, t))
                    .collect();
                self.fence_tokens.extend(tokens);
                if matches!(word, "if" | "for" | "match" | "page") {
                    open.push(named.clone());
                }
            }
            if tag == Some("</k:") {
                if let Some(start) = open.pop() {
                    self.pairs.push((start, named));
                }
                if self.scopes.len() > depth {
                    self.scopes.pop();
                }
                continue;
            }
            match word {
                "else" | "case" => {
                    if self.scopes.len() > depth {
                        self.scopes.pop();
                    }
                    self.scopes.push(Scope::new());
                    if word == "else" {
                        let Some(found) = text[start..stop].find("if") else {
                            continue;
                        };
                        code = from + found + 2;
                    }
                }
                "for" => {
                    let Ok(loops) = syntax::for_fragment(&padded[..to], from) else {
                        self.scopes.push(Scope::new());
                        continue;
                    };
                    let items = self.expr(&loops.items);
                    self.scopes.push(Scope::new());
                    // One name takes an item of a list, two take a map's keys
                    // and values.
                    let item = items
                        .strip_suffix("[]")
                        .or_else(|| items.strip_prefix("list<")?.strip_suffix('>'));
                    let mut after = code;
                    let mut ty = match (item, &loops.value, &loops.items.kind) {
                        (_, None, E::Binary(_, op, _)) if op == ".." || op == "..=" => "int",
                        (Some(item), None, _) => item,
                        _ => "any",
                    };
                    for name in [Some(&loops.name), loops.value.as_ref()]
                        .into_iter()
                        .flatten()
                    {
                        after = self.fence_local(after..loops.items.start, name, ty);
                        ty = "any";
                    }
                    continue;
                }
                "let" => {
                    if let Ok((name, value)) = syntax::let_fragment(&padded[..to], from) {
                        let ty = self.expr(&value);
                        self.fence_local(code..value.start, &name, &ty);
                    }
                    continue;
                }
                "raw" => {
                    // An unclosed body ends the scan, so it is searched once.
                    let Some(body) = text[at..].find("</k:raw>") else {
                        break;
                    };
                    at += body;
                    continue;
                }
                "if" | "match" | "layout" | "page" => {}
                _ => {
                    if let Some(path) = paths.get(&(from - base)) {
                        self.fence_path(base, text, path, actions);
                        continue;
                    }
                }
            }
            if let Ok(value) = syntax::fragment(&padded[..to], code) {
                self.expr(&value);
            }
            if matches!(word, "if" | "match" | "page") {
                self.scopes.push(Scope::new());
            }
        }
        self.scopes.truncate(depth);
    }

    /// Declares a `for` or `let` name written in `range` and returns its end.
    fn fence_local(&mut self, range: Span, name: &str, ty: &str) -> usize {
        let Some(selection) = name_span(self.source, range.clone(), name) else {
            return range.start;
        };
        let end = selection.end;
        let id = self.declare(
            selection.clone(),
            selection,
            "variable",
            ty,
            format!("{name}: {ty}"),
        );
        self.symbols[id].visible = 0..0;
        self.locals.push(id);
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned(), id);
        }
        end
    }

    fn link(
        &mut self,
        e: &Expr,
        name: Span,
        receiver: Option<(usize, usize)>,
        alias: &str,
        export: &str,
        args: &[Arg],
    ) {
        if args.len() > 32 {
            return;
        }
        let bound = |n: &str| self.lookup(n).is_some() || self.functions.contains_key(n);
        let args = args
            .iter()
            .map(|a| super::sql::Arg {
                label: a.label.clone(),
                shape: super::sql::shape(&a.value, &bound),
            })
            .collect();
        let link = Link {
            name,
            receiver,
            alias: alias.into(),
            export: export.into(),
            args,
        };
        self.links.insert((e.start, e.end), link);
    }

    /// The declared error in `throw Name` or `throw alias.Name`, which the
    /// parser reads as the `type` of a map.
    fn thrown_name(&mut self, item: &Expr) {
        if let E::Map(fields, _) = &item.kind
            && let Some((key, value)) = fields.first()
            && key == "type"
            && let E::Str(name) = &value.kind
            && name.starts_with(char::is_alphabetic)
            && self.source.get(value.start..value.end) == Some(name)
        {
            self.type_names(value.start, value.end, true);
        }
    }

    /// The name in `value catch Name => other`, written between the two.
    fn catch_kind(&mut self, start: usize, end: usize) {
        let Some(between) = self.source.get(start..end) else {
            return;
        };
        let mut tokens = syntax::editor_tokens(between)
            .filter(|(_, t)| !comment(t))
            .skip_while(|(_, t)| *t != "catch")
            .skip(1)
            .take_while(|(_, t)| *t != "=>");
        let Some((from, first)) = tokens.next() else {
            return;
        };
        let to = tokens
            .last()
            .map_or(from + first.len(), |(i, t)| i + t.len());
        self.type_names(start + from, start + to, true);
    }

    fn expr(&mut self, e: &Expr) -> String {
        let span = e.start..e.end;
        let mut ty = "any".to_owned();
        match &e.kind {
            E::Name(name) if name.contains('.') => self.member_names(e),
            E::Name(name) => {
                if let Some(at) = name_span(self.source, span, name) {
                    if let Some(id) = self.lookup(name).or_else(|| self.types.get(name).copied()) {
                        self.record(at, id, false);
                        ty = match self.symbols[id].kind {
                            "action" => "function".into(),
                            _ => self.symbols[id].ty.clone(),
                        };
                    } else {
                        self.external.push(External {
                            name: &self.source[at.clone()],
                            span: at,
                            alias: self.listed.get(name).or(self.builder.as_ref()).cloned(),
                            call: false,
                            scoped: false,
                        });
                    }
                }
            }
            E::List(items) | E::Interpolate(items) | E::Either(items) => {
                for item in items {
                    self.expr(item);
                }
            }
            E::Block(stmts) => self.block(stmts, e.end),
            // The type on the fence line of a `json` block.
            E::Fence {
                shape: Some(shape), ..
            } => {
                self.type_names(shape.1, shape.2, true);
                ty = shape.0.clone();
            }
            E::Map(items, _) => {
                for (_, item) in items {
                    self.expr(item);
                }
            }
            E::Match(input, cases, fallback) => {
                self.expr(input);
                for (key, arm) in cases {
                    self.expr(key);
                    self.expr(arm);
                }
                if let Some((_, fallback)) = fallback {
                    self.expr(fallback);
                }
            }
            E::Catch(input, kind, fallback) => {
                self.expr(input);
                if kind.is_some() {
                    self.catch_kind(input.end, fallback.start);
                }
                self.expr(fallback);
            }
            E::Throw(Some(item)) => {
                self.thrown_name(item);
                self.expr(item);
            }
            E::Unary(_, item) | E::Parallel(item) | E::Spawn(item) | E::Await(item) => {
                self.expr(item);
            }
            E::Binary(left, _, right) | E::Index(left, right) | E::Safe(left, right) => {
                self.expr(left);
                self.expr(right);
            }
            E::Ternary(test, yes, no) => {
                self.expr(test);
                self.expr(yes);
                self.expr(no);
            }
            E::Fn(f) => self.closure_body(f, e.end),
            E::Scope(target, args, children) => {
                let E::Name(name) = &target.kind else {
                    return ty;
                };
                // Children share one import even if the source contains a very
                // long alias. Each handler gets an independent lexical scope.
                let alias: Rc<str> = name.as_str().into();
                self.external.push(External {
                    span: target.start..target.end,
                    name: "block",
                    alias: Some(alias.clone()),
                    call: true,
                    scoped: false,
                });
                for arg in args {
                    self.expr(&arg.value);
                }
                let contract = self.contracts.get(name).cloned().unwrap_or_default();
                let names = self.components.remove(&e.start);
                let component = names.is_some();
                let names = names.unwrap_or_else(|| self.block_names(args, children, false));
                for child in children {
                    // Read with the fence, which sees them.
                    if child.name == "#let" {
                        continue;
                    }
                    if component {
                        self.component_types(child);
                        self.scopes.push(self.component_scope(&names, child));
                    }
                    self.child(&alias, &contract, child);
                    if component {
                        self.scopes.pop();
                    }
                }
                self.method_parameters(&names, children, component);
                self.fence(children, names);
            }
            E::Call(target, args) => {
                let mut function = None;
                if let E::Name(name) = &target.kind {
                    // A computed value of the component comes before a function,
                    // and so does a method in a look.
                    let own = self
                        .lookup(name)
                        .filter(|&id| matches!(self.symbols[id].kind, "slot" | "action"));
                    let form = self
                        .doc
                        .types
                        .deferred
                        .get(&(target.start, target.end))
                        .and_then(|(alias, form)| {
                            self.functions.get(form).filter(|_| alias.is_empty())
                        });
                    function = own.or_else(|| form.or_else(|| self.functions.get(name)).copied());
                    if let Some(at) = name_span(self.source, target.start..target.end, name) {
                        if let Some(id) = function {
                            self.record(at, id, false);
                            // A method gives the component's next state.
                            let state = match self.symbols[id].kind {
                                "action" => self.component_of(id).unwrap_or(id),
                                _ => id,
                            };
                            ty = self.symbols[state].ty.clone();
                        } else if matches!(name.as_str(), "assert" | "change") {
                            self.builtin.insert(at.start, (at, name.clone()));
                        } else if let Some(alias) = self.listed.get(name).cloned() {
                            let chosen = self.doc.types.deferred.get(&(target.start, target.end));
                            let name = chosen.map_or(&self.source[at.clone()], |(_, form)| form);
                            self.external.push(External {
                                name,
                                span: at,
                                alias: Some(alias),
                                call: true,
                                scoped: false,
                            });
                        }
                    }
                } else if !self.qualified_member(target, true) {
                    self.expr(target);
                } else if let E::Property(receiver, export, false, _) = &target.kind
                    && let E::Name(alias) = &receiver.kind
                    && let Some(name) = name_span(self.source, receiver.end..target.end, export)
                {
                    self.link(e, name, None, alias, export, args);
                }
                for (i, arg) in args.iter().enumerate() {
                    self.argument(function, i, arg);
                }
            }
            E::Property(receiver, name, _, _) | E::Method(receiver, name, _, _) => {
                self.qualified_member(e, false);
                let base = self.expr(receiver);
                let method = matches!(e.kind, E::Method(..));
                let kind = if let E::Name(n) = &receiver.kind
                    && n == "folder"
                    && name == "copy"
                {
                    "folder"
                } else {
                    compiler::receiver(&base)
                };
                if let Some(at) = name_span(self.source, receiver.end..e.end, name) {
                    if !method && let Some(id) = self.component_method(receiver, name) {
                        self.record(at, id, false);
                    } else if !method && self.nested_struct(receiver, name, &at) {
                    } else if method
                        && let Some((alias, export)) =
                            self.doc.types.deferred.get(&(e.start, e.end))
                    {
                        if alias.is_empty() {
                            if let Some(&id) = self.functions.get(export) {
                                self.record(at, id, false);
                            }
                        } else {
                            if let E::Method(_, _, args, _) = &e.kind {
                                let receiver = Some((receiver.start, receiver.end));
                                self.link(e, at.clone(), receiver, alias, export, args);
                            }
                            self.external.push(External {
                                span: at,
                                name: export,
                                alias: Some(alias.as_str().into()),
                                call: true,
                                scoped: false,
                            });
                        }
                    } else if method
                        && let Some(alias) = &self.builder
                        && base
                            .split_once('.')
                            .is_some_and(|(owner, _)| owner == alias.as_ref())
                    {
                        self.external.push(External {
                            name: &self.source[at.clone()],
                            span: at,
                            alias: Some(alias.clone()),
                            call: true,
                            scoped: true,
                        });
                    } else if !method
                        && let Some(&id) = self
                            .types
                            .get(kind)
                            .and_then(|id| self.members.get(id))
                            .and_then(|fields| fields.get(name))
                    {
                        self.record(at, id, false);
                        ty = self.symbols[id].ty.clone();
                    } else if !method && base.starts_with('{') {
                        if let Some(read) = self.doc.types.values.get(&(e.start, e.end)) {
                            self.fields.push((at, format!("{name}: {read}")));
                        }
                    } else {
                        let qualified = format!("{kind}{}{name}", if method { "->" } else { "." });
                        self.builtin.insert(at.start, (at, qualified));
                    }
                }
                if let E::Method(_, _, args, _) = &e.kind {
                    for arg in args {
                        self.expr(&arg.value);
                    }
                } else if let Some((_, _, field_ty)) =
                    FIELDS.iter().find(|(r, n, _)| *r == kind && *n == name)
                {
                    ty = (*field_ty).into();
                }
            }
            _ => {}
        }
        self.doc
            .types
            .values
            .get(&(e.start, e.end))
            .cloned()
            .unwrap_or(ty)
    }
}

/// The `Name` a nested struct `Outer.Name` or its constructor is written with.
fn nested_name(kind: &S) -> Option<&str> {
    let name = match kind {
        S::Type(t) if t.base == "interface" => &t.name,
        S::Fn(f) if f.builder.is_none() => &f.name,
        _ => return None,
    };
    let (_, last) = name.split_once('.')?;
    (!name.contains('#')).then_some(last)
}

/// A type written as a name or `alias.Name`.
fn type_text(e: &Expr) -> Option<String> {
    match &e.kind {
        E::Name(n) => Some(n.clone()),
        E::Property(base, field, false, _) => Some(format!("{}.{field}", type_text(base)?)),
        _ => None,
    }
}

/// One `{name.path}` in fence text, with offsets into that text.
pub(super) struct FenceRef<'t> {
    /// Offset of the first name.
    pub start: usize,
    pub names: Vec<&'t str>,
    /// The reference is the value of `on=` or `on:submit=`.
    pub handler: bool,
    /// The action whose input this `bind=` names.
    pub input: Option<&'t str>,
}

/// Each name in a top-level `export { … }` list, with its span.
pub(super) fn export_list_names(source: &str) -> Vec<(Span, &str)> {
    let mut found = vec![];
    let (mut depth, mut before, mut inside) = (0usize, "", false);
    for (i, token) in syntax::editor_tokens(source).filter(|(_, t)| !comment(t)) {
        match token {
            "{" if depth == 0 && before == "export" => {
                inside = true;
                depth += 1;
            }
            "{" | "(" | "[" => depth += 1,
            "}" | ")" | "]" => {
                depth = depth.saturating_sub(1);
                inside &= depth != 0;
            }
            "," => {}
            name if inside => found.push((i..i + name.len(), name)),
            _ => {}
        }
        before = token;
    }
    found
}

/// Whether fence text before a `=` ends in an attribute that takes an action.
pub(super) fn action_attribute(before: &str) -> bool {
    let name = before.trim_end();
    ["on", "on:submit", "on:click"]
        .iter()
        .any(|attribute| name.ends_with(attribute))
}

/// The action whose input a `bind` before a `=` names: that of the form open
/// at this point of the fence.
pub(super) fn bound_action(before: &str) -> Option<&str> {
    let rest = before.trim_end().strip_suffix("bind")?;
    if !rest.ends_with(|c: char| c.is_ascii_whitespace()) {
        return None;
    }
    let (_, form) = rest.rsplit_once("on:submit")?;
    let (name, inside) = form
        .trim_start()
        .strip_prefix('=')?
        .trim_start()
        .strip_prefix('{')?
        .split_once('}')?;
    (!inside.contains("</form")).then_some(name)
}

/// The references in fence text, tolerant of an unfinished document: a brace
/// that does not hold `name(.name)*}` is skipped. `\{` is literal. Script and
/// style bodies are not references (the compiler refuses declared names there).
pub(super) fn fence_references(text: &str) -> Vec<FenceRef<'_>> {
    let bytes = text.as_bytes();
    let ident = |at: usize| {
        let len = text[at..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(text.len() - at);
        (len > 0 && !bytes[at].is_ascii_digit()).then_some(len)
    };
    let mut found = vec![];
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' if bytes.get(at + 1) == Some(&b'{') => at += 2,
            b'{' => {
                let start = at + 1;
                let mut end = start;
                let mut names = vec![];
                while let Some(len) = ident(end) {
                    names.push(&text[end..end + len]);
                    end += len;
                    if bytes.get(end) == Some(&b'.') {
                        end += 1;
                    } else {
                        break;
                    }
                }
                if !names.is_empty() && bytes.get(end) == Some(&b'}') {
                    let before = text[..at].trim_end();
                    let handler = before.ends_with('=')
                        && action_attribute(&before[..before.len() - 1])
                        && names.len() == 1;
                    let input = before
                        .strip_suffix('=')
                        .filter(|_| names.len() == 1)
                        .and_then(bound_action);
                    found.push(FenceRef {
                        input,
                        start,
                        names,
                        handler,
                    });
                    at = end + 1;
                } else {
                    at += 1;
                }
            }
            _ => at += 1,
        }
    }
    found
}

/// The type and the name of a function that is a method of a `type` block.
fn type_method<'a>(
    tree: &'a [Stmt],
    function: &'a str,
) -> Option<(&'a syntax::Refinement, &'a str)> {
    let (ty, method) = function.strip_prefix('#')?.split_once('.')?;
    tree.iter().find_map(|s| match &s.kind {
        S::Type(t) if t.name == ty && t.base != "interface" => Some((t, method)),
        _ => None,
    })
}
