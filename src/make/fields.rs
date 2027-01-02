//! One typed word is one field. The parser of the language reads it, so a
//! word means here what the same text means in a file.
use super::words::{bad_word, example, refused};
use super::*;
use crate::syntax::{self, Child, E, S, Stmt};

const LIMIT: usize = 64;
/// What kscript/orm stores, beside the types of the project.
const COLUMNS: [&str; 9] = [
    "string", "int", "float", "bool", "email", "uuid", "slug", "date", "datetime",
];

/// A field of a struct, a model or a block, as it was written.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Field {
    pub name: String,
    /// Written `name?:type`.
    pub optional: bool,
    pub ty: String,
    /// `(unique, cascade)`, with the brackets.
    pub flags: String,
    pub default: Option<String>,
    pub hidden: bool,
    pub private: bool,
}

impl Field {
    pub fn nullable(&self) -> bool {
        self.ty.ends_with('?')
    }

    /// The type without `?` and the words before it.
    pub fn plain(&self) -> &str {
        let ty = self.ty.trim_end_matches('?');
        ty.rsplit_once(' ').map_or(ty, |(_, ty)| {
            if self.hidden || self.private {
                ty
            } else {
                self.ty.trim_end_matches('?')
            }
        })
    }

    pub fn line(&self) -> String {
        let mark = if self.optional { "?" } else { "" };
        let value = self.default.as_ref().map(|v| format!(" = {v}"));
        format!(
            "{}{mark}: {}{}{}",
            self.name,
            self.ty,
            self.flags,
            value.unwrap_or_default()
        )
    }
}

/// The fields of a block, each with its text in the source.
pub(super) fn of_block(source: &str, children: &[Child]) -> Vec<Field> {
    let mut fields = vec![];
    for child in children {
        let Some((start, _)) = child.property else {
            continue;
        };
        let end = child.end.min(source.len());
        let (mut stop, mut default) = (end, None);
        if let Some(value) = child.args.first() {
            default = Some(source[value.start..value.end].to_owned());
            stop = source[..value.start].rfind('=').unwrap_or(end);
        }
        let mut flags = String::new();
        if let Some(first) = child.modifiers.first() {
            let open = source[..first.start].rfind('(').unwrap_or(stop);
            flags = source[open..stop].trim().to_owned();
            stop = open;
        }
        let ty = source.get(start..stop).unwrap_or_default().trim();
        let ty = ty.trim_end_matches(',').trim_end().to_owned();
        fields.push(Field {
            name: child.name.clone(),
            optional: false,
            hidden: ty.starts_with("hidden "),
            private: ty.starts_with("private "),
            ty,
            flags,
            default,
        });
    }
    fields
}

/// The declaration that a type of file puts its fields in.
fn holder(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "model" => ("orm X {\n", "\n}"),
        "error" => ("error X {\n", "\n}"),
        "component" => ("component X {\n", "\n}"),
        "view" => ("fn x(\n", "\n) {}"),
        _ => ("struct X {\n", "\n}"),
    }
}

fn parse(kind: &str, word: &str) -> Result<Field> {
    let wrong = |message: &str| {
        let help = match kind {
            "model" => {
                "Write name:type, \"name:type?\", \"name:type = value\" or \"name:type(unique)\""
            }
            _ => "Write name:type, \"name?:type\" or \"name:type = value\"",
        };
        let mut e = bad_word(
            word,
            message,
            &format!("{help}. Example: {}", example(kind)),
        );
        e["example"] = json!(example(kind));
        e
    };
    let unread = || wrong(text!("This is no field"));
    let word = word.trim();
    let marks = [':', ' ', '?'];
    let name = &word[..word.find(marks).unwrap_or(word.len())];
    let rest = word[name.len()..].trim_start();
    let (optional, rest) = match rest.strip_prefix('?') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, rest),
    };
    let rest = rest.strip_prefix(':').ok_or_else(unread)?.trim();
    if word.len() > 1000
        || word.chars().any(char::is_control)
        || !name.starts_with(|c: char| c.is_ascii_alphabetic())
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(unread());
    }
    if optional && kind == "model" {
        let help = format!(
            "Write \"{name}:{}?\" for a field that may be null",
            rest.trim_end_matches('?')
        );
        return Err(bad_word(word, "A field of a model is always there", &help));
    }
    // The declaration it goes into must accept it, and hold this one field.
    let (open, close) = holder(kind);
    syntax::parse_source(&format!("{open}{word}{close}"), false).map_err(|_| unread())?;
    // Only a struct has these words, and the declaration above allowed them.
    let access = ["private set ", "private "];
    let access = access.iter().find(|a| rest.starts_with(**a));
    let access = access.copied().unwrap_or_default();
    let rest = rest[access.len()..].trim_start();
    let source = format!("orm X {{\n{name}: {rest}\n}}");
    let stmts = syntax::parse_source(&source, false).map_err(|_| unread())?;
    let children = match stmts.as_slice() {
        [stmt] => modules::named_block(stmt).and_then(|(_, _, value)| match &value.kind {
            E::Scope(_, _, children) => Some(children.clone()),
            _ => None,
        }),
        _ => None,
    };
    let children = children.ok_or_else(unread)?;
    let whole = matches!(children.as_slice(), [child] if child.end == source.len() - 2);
    let [field] = &of_block(&source, &children)[..] else {
        return Err(unread());
    };
    if !whole || field.ty.is_empty() || field.ty.contains("//") {
        return Err(unread());
    }
    Ok(Field {
        optional,
        private: access == "private ",
        ty: format!("{access}{}", field.ty),
        ..field.clone()
    })
}

/// Reads every word. A relation and a type of the project are still names.
pub(super) fn parse_all(kind: &str, words: &[String]) -> Result<Vec<Field>> {
    if words.len() > LIMIT {
        let mut e = refused("Too many fields", "Write at most 64 fields in one command");
        e["limit"] = json!(LIMIT);
        return Err(e);
    }
    let mut fields: Vec<Field> = vec![];
    for word in words {
        let field = parse(kind, word)?;
        if kind == "model" && !column(&field.name) {
            let help = "Use small letters, digits and _, such as per_page, and at most 60 of them";
            return Err(bad_word(
                word,
                "A table takes no column with this name",
                help,
            ));
        }
        if kind == "model" && field.name == "id" {
            let help = "Every model gets id: orm.Id. Leave this field out";
            return Err(bad_word(word, "The model has this field already", help));
        }
        if fields.iter().any(|f| f.name == field.name) {
            let help = "Give each field its own name";
            return Err(bad_word(word, "This name is used twice", help));
        }
        if type_names(&field).is_empty() && !field.ty.contains("orm.") {
            known(kind, word, &field)?;
            let base: String = field
                .plain()
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect();
            if kind == "model"
                && (!COLUMNS.contains(&base.as_str()) || field.ty.contains(['|', '<']))
            {
                let help = format!("Use {} or an enum of the project", COLUMNS.join(", "));
                return Err(bad_word(word, "A table does not store this type", &help));
            }
        }
        fields.push(field);
    }
    Ok(fields)
}

/// The names that kscript/orm takes, with room for `_id`.
fn column(name: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_';
    name.len() <= 60 && name.bytes().all(plain) && !name.starts_with("sqlite_")
}

/// The compiler knows the type, and the default fits it.
fn known(kind: &str, word: &str, field: &Field) -> Result<()> {
    let default = field.default.as_ref().map(|v| format!(" = {v}"));
    let source = format!(
        "struct X {{\n    x: {}{}\n}}\n",
        field.ty,
        default.unwrap_or_default()
    );
    let checked = modules::memory(&source).and_then(|module| crate::compiler::compile(&[module]));
    checked.map(|_| ()).map_err(|e| {
        let why = e["message"].as_str().unwrap_or_default();
        let help = format!("{why}. Example: {}", example(kind));
        bad_word(word, "The type or the default does not fit", &help)
    })
}

/// The capitalised names in the type and the default: types of the project.
pub(super) fn type_names(field: &Field) -> Vec<String> {
    let mut found: Vec<String> = vec![];
    let text = format!(
        "{} {}",
        field.ty,
        field.default.as_deref().unwrap_or_default()
    );
    let mut quote = None;
    let mut word = String::new();
    let mut before = ' ';
    for c in text.chars().chain([' ']) {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        if c.is_ascii_alphanumeric() || c == '_' || c == '.' {
            if word.is_empty() && before == '.' {
                word.push('.');
            }
            word.push(c);
        } else {
            let name = word.split('.').next().unwrap_or_default();
            if name.starts_with(|c: char| c.is_ascii_uppercase())
                && !found.iter().any(|f| f == name)
            {
                found.push(name.to_owned());
            }
            word.clear();
            if matches!(c, '"' | '\'' | '`') {
                quote = Some(c);
            }
        }
        before = c;
    }
    found
}

/// The files of the project, with those that this command is about to write.
pub(super) struct View<'a> {
    pub root: &'a Path,
    pub made: BTreeMap<String, String>,
    files: Vec<String>,
}

/// What a file of the project declares under a name.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Declared {
    Model,
    Type,
    View,
}

/// A model of the project, read from its file.
#[derive(Clone, Debug)]
pub(super) struct Model {
    pub name: String,
    pub file: String,
    pub fields: Vec<Field>,
    pub composed: bool,
    /// The names its file imports or declares, each with the file it is from.
    pub from: BTreeMap<String, String>,
    /// The alias of `kscript/orm` in its file.
    pub orm: String,
}

/// What a field of a model is to the code that is written for it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Role {
    Key,
    Relation,
    /// Another row's ID, with the name of its model.
    Points(String),
    /// The library fills it in.
    Filled,
    Value,
}

impl<'a> View<'a> {
    pub fn new(root: &'a Path) -> Result<Self> {
        let mut files = vec![];
        sources(root, root, &mut files)?;
        files.sort();
        Ok(Self {
            root,
            made: BTreeMap::new(),
            files,
        })
    }

    pub fn add(&mut self, file: &str, source: String) {
        if !self.files.iter().any(|f| f == file) {
            self.files.push(file.to_owned());
        }
        self.made.insert(file.to_owned(), source);
    }

    pub fn read(&self, file: &str) -> Option<String> {
        if let Some(source) = self.made.get(file) {
            return Some(source.clone());
        }
        let path = self.root.join(file);
        modules::regular(&path).ok()?.is_file().then_some(())?;
        fs::read_to_string(path).ok()
    }

    pub fn has(&self, file: &str) -> bool {
        self.files.iter().any(|f| f == file)
    }

    pub fn files(&self) -> &[String] {
        &self.files
    }

    /// Every file that exports `name`, and what it is there.
    pub fn declaring(&self, name: &str) -> Vec<(String, Declared)> {
        let mut found = vec![];
        for file in &self.files {
            let Some(source) = self.read(file).filter(|s| s.contains(name)) else {
                continue;
            };
            let Ok(stmts) = syntax::parse_source(&source, true) else {
                continue;
            };
            if let Some(kind) = stmts.iter().find_map(|s| exported(&stmts, s, name)) {
                found.push((file.clone(), kind));
            }
        }
        found
    }

    /// The one file that exports the type or model `name`.
    pub fn find(&self, name: &str) -> Result<Option<(String, Declared)>> {
        let mut found = self.declaring(name);
        found.retain(|(_, kind)| *kind != Declared::View);
        if found.len() > 1 {
            let files: Vec<_> = found.iter().map(|(file, _)| file.clone()).collect();
            let help = format!(
                "It is in {}. Import the one you mean by hand",
                files.join(" and ")
            );
            let mut e = refused(&format!("More than one file exports {name}"), &help);
            e["files"] = json!(files);
            return Err(e);
        }
        Ok(found.pop())
    }

    /// Reads the model `name` of the project.
    pub fn model(&self, name: &str) -> Result<Model> {
        let missing = || {
            let help = format!("Run kscript make model {name} name:string first");
            bad_word(name, "The project has no such model", &help)
        };
        let Some((file, Declared::Model)) = self.find(name)? else {
            return Err(missing());
        };
        let source = self.read(&file).ok_or_else(missing)?;
        let stmts = syntax::parse_source(&source, true)?;
        let mut from = BTreeMap::new();
        for stmt in &stmts {
            match &stmt.kind {
                S::Import { path, names, .. } if path.starts_with('.') => {
                    let target = resolve(&file, path);
                    for (name, ..) in names {
                        from.insert(name.clone(), target.clone());
                    }
                }
                S::Type(ty) => {
                    let place = if ty.export {
                        file.clone()
                    } else {
                        String::new()
                    };
                    from.insert(ty.name.clone(), place);
                }
                _ => {}
            }
        }
        from.insert(name.to_owned(), file.clone());
        let block = stmts.iter().find_map(|stmt| {
            let (_, found, value) = modules::named_block(stmt).filter(|b| b.1 == name)?;
            let E::Scope(target, _, children) = &value.kind else {
                return None;
            };
            let E::Name(orm) = &target.kind else {
                return None;
            };
            let composed = children.iter().any(|c| c.name == "#with");
            Some((found, orm.clone(), composed, children))
        });
        let (_, orm, composed, children) = block.ok_or_else(missing)?;
        Ok(Model {
            name: name.to_owned(),
            fields: of_block(&source, children),
            composed,
            file,
            from,
            orm,
        })
    }
}

impl Model {
    pub fn role(&self, field: &Field) -> Role {
        let ty = field.plain();
        if ty == format!("{}.Id", self.orm) || ty == "Id" {
            return Role::Key;
        }
        if let Some(rest) = ty.strip_prefix(&format!("{}.", self.orm)) {
            return if rest.contains('<') {
                Role::Relation
            } else {
                Role::Filled
            };
        }
        match ty.strip_suffix(".Id") {
            Some(model) => Role::Points(model.to_owned()),
            None => Role::Value,
        }
    }

    /// The file a type in one of its fields comes from.
    pub fn place(&self, name: &str) -> Result<String> {
        match self.from.get(name) {
            Some(file) if !file.is_empty() => Ok(file.clone()),
            found => {
                let help = match found {
                    Some(_) => format!("Write export before {name} in {}", self.file),
                    None => format!("Import {name} by name in {}", self.file),
                };
                Err(bad_word(name, "Another file cannot use this type", &help))
            }
        }
    }
}

/// `../models/book.kscript`, written in `file`, from the root.
pub(super) fn resolve(file: &str, path: &str) -> String {
    let mut dirs: Vec<&str> = file.split('/').collect();
    dirs.pop();
    for part in path.split('/') {
        match part {
            "." => {}
            ".." => {
                dirs.pop();
            }
            part => dirs.push(part),
        }
    }
    dirs.join("/")
}

/// How `file` writes the path of `target`.
pub(super) fn relative(file: &str, target: &str) -> String {
    let from: Vec<&str> = file.split('/').collect();
    let to: Vec<&str> = target.split('/').collect();
    let dirs = from.len() - 1;
    let same = from[..dirs]
        .iter()
        .zip(&to[..to.len() - 1])
        .take_while(|(a, b)| a == b)
        .count();
    let up = "../".repeat(dirs - same);
    let up = if up.is_empty() { "./" } else { &up };
    format!("{up}{}", to[same..].join("/"))
}

/// The file that `path` means in `file`, or `path` itself for a package.
pub(super) fn absolute(file: &str, path: &str) -> String {
    if !path.starts_with('.') {
        return path.to_owned();
    }
    let mut parts: Vec<&str> = file.split('/').collect();
    parts.pop();
    for part in path.split('/') {
        match part {
            "." => {}
            ".." => _ = parts.pop(),
            part => parts.push(part),
        }
    }
    parts.join("/")
}

fn exported(stmts: &[Stmt], stmt: &Stmt, name: &str) -> Option<Declared> {
    match &stmt.kind {
        // A block with fields makes a type beside its factory.
        S::Type(ty) if ty.export && ty.name == name => Some(Declared::Type),
        S::Fn(f) if f.export && f.name == name => {
            let block = modules::named_block(stmt).and_then(|(_, _, value)| match &value.kind {
                E::Scope(target, ..) => match &target.kind {
                    E::Name(alias) => Some(alias),
                    _ => None,
                },
                _ => None,
            });
            let from = |path: &str| {
                let alias = block?;
                stmts.iter().find(|s| {
                    matches!(&s.kind, S::Import { path: p, alias: a, .. } if a == alias && p == path)
                })
            };
            if from("kscript/orm").is_some() {
                Some(Declared::Model)
            } else {
                from("kscript/view").map(|_| Declared::View)
            }
        }
        _ => None,
    }
}

/// The source files of the application itself. A link is not followed.
fn sources(root: &Path, dir: &Path, files: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|_| conflict())? {
        let path = entry.map_err(|_| conflict())?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Ok(meta) = modules::regular(&path) else {
            continue;
        };
        if name.starts_with(['.', '_']) && name != "_components"
            || matches!(name, "libraries" | "node_modules" | "target")
        {
            continue;
        }
        if meta.is_dir() {
            // A package beside the application keeps its names to itself.
            if modules::has_manifest(&path)? {
                continue;
            }
            sources(root, &path, files)?;
        } else if name.ends_with(".kscript") && meta.len() <= 1 << 20 {
            if files.len() >= 4096 {
                return Err(refused(
                    "The project has too many files",
                    "Write this file by hand",
                ));
            }
            let path = path.strip_prefix(root).map_err(|_| conflict())?;
            let parts: Option<Vec<_>> = path.iter().map(|p| p.to_str()).collect();
            files.extend(parts.map(|p| p.join("/")));
        }
    }
    Ok(())
}
