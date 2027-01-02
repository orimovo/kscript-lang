//! The text of each file, from the fields that were typed or those of a model.
use super::edit::{Import, RESOURCE, Source, covers};
use super::fields::{
    Declared, Field, Model, Role, View, absolute, parse_all, relative, type_names,
};
use super::plan::Plan;
use super::words::{Words, bad_word, example, refused, takes_fields};
use super::*;

const API: &str = "routes/api.kscript";
/// How a program gets its database, in a command to type.
const SERVICE: &str = "--service local";
const WEB: &str = "routes/web.kscript";
/// The abilities of a policy, by the handler that each guards.
const ABILITIES: [(&str, &str); 4] = [
    ("show", "view"),
    ("store", "create"),
    ("update", "update"),
    ("destroy", "delete"),
];

/// One command, with the files that it has made so far.
struct Build<'a> {
    view: View<'a>,
    plan: Plan,
    words: &'a Words,
}

/// The policy that a file of the project declares for a model.
struct Guards {
    file: String,
    /// Its functions. Routes ask for one of them by name.
    abilities: Vec<String>,
    /// It asks who is signed in.
    signed: bool,
    /// Nobody adds a row, as this command writes it without sign-in.
    closed: bool,
    /// Adding a row has another answer than changing or deleting one.
    mixed: bool,
}

/// The imports of one new file.
#[derive(Default)]
struct Imports {
    packages: BTreeMap<String, String>,
    files: BTreeMap<String, Vec<String>>,
}

impl Imports {
    fn package(mut self, names: &[&str]) -> Self {
        for name in names {
            let alias = if *name == "test-app" { "app" } else { name };
            self.packages
                .insert(format!("kscript/{name}"), alias.to_owned());
        }
        self
    }

    fn name(&mut self, path: String, name: &str) {
        let names = self.files.entry(path).or_default();
        if !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
            names.sort();
        }
    }

    fn text(&self) -> String {
        let packages = self.packages.iter();
        let mut text: String = packages
            .map(|(path, alias)| format!("import \"{path}\" as {alias}\n"))
            .collect();
        for (path, names) in &self.files {
            text.push_str(&format!("import \"{path}\" {{ {} }}\n", names.join(", ")));
        }
        if !text.is_empty() {
            text.push('\n');
        }
        text
    }
}

/// A value to try something with: as JSON, as source, and the rows it needs.
struct Sample {
    json: String,
    source: String,
}

/// The rows other tables need first.
#[derive(Default)]
struct Rows {
    lines: Vec<String>,
    models: Vec<(String, String)>,
}

/// `Book` to `books`, `Category` to `categories`.
fn plural(word: &str) -> String {
    let vowel = |c: Option<char>| c.is_some_and(|c| "aeiou".contains(c));
    let ends = |list: &[&str]| list.iter().any(|end| word.ends_with(end));
    match word.strip_suffix('y') {
        Some(stem) if !vowel(stem.chars().last()) => format!("{stem}ies"),
        _ if ends(&["s", "x", "z", "ch", "sh"]) => format!("{word}es"),
        _ => format!("{word}s"),
    }
}

fn lines(fields: &[String]) -> String {
    fields.iter().map(|line| format!("    {line}\n")).collect()
}

fn list(kind: &str, flag: &str, value: &str) -> Result<Vec<String>> {
    let names: Vec<_> = value.split(',').map(|n| n.trim().to_owned()).collect();
    for (i, name) in names.iter().enumerate() {
        let word = name.starts_with(|c: char| c.is_ascii_lowercase())
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        let help = format!("Example: {}", example(kind));
        if !word || name.len() > 64 {
            let mut e = bad_word(
                name,
                "Write names in small letters with a comma between",
                &help,
            );
            e["flag"] = json!(flag);
            return Err(e);
        }
        if names[..i].contains(name) {
            return Err(bad_word(name, "This name is used twice", &help));
        }
    }
    if names.len() > 64 {
        return Err(refused(
            "Too many names",
            "Write at most 64 names in one command",
        ));
    }
    Ok(names)
}

/// What the words ask for, or `None` where the plain sample is meant.
pub(super) fn plan(root: &Path, words: &Words) -> Result<Option<Plan>> {
    let kind = words.kind.as_str();
    let Some(name) = words.name.as_deref() else {
        return Err(invalid());
    };
    let path = kind == "route" && name.starts_with('/');
    // `--force` and `--dir` say where a file goes, not what is in it.
    let asked = words.flags.keys().any(|flag| {
        !matches!(
            flag.as_str(),
            "--add"
                | "--force"
                | "--dir"
                | "--title"
                | "--layout"
                | "--template"
                | "--subject"
                | "--vars"
        )
    });
    if words.fields.is_empty() && !asked && !path && kind != "policy" {
        return Ok(None);
    }
    if !takes_fields(kind)
        && let Some(word) = words.fields.first()
    {
        let help = format!("Example: {}", example(kind));
        return Err(bad_word(word, "This type takes no fields", &help));
    }
    if kind == "route" && !path {
        let help = format!("Example: {}", example(kind));
        return Err(bad_word(name, "Write a path that begins with /", &help));
    }
    let mut build = Build {
        view: View::new(root)?,
        plan: Plan::default(),
        words,
    };
    if path {
        build.route(name)?;
        return Ok(Some(build.plan));
    }
    let (title, camel, file) = names(name)?;
    let fields = parse_all(kind, &words.fields)?;
    build.plan.alone = true;
    // A policy of a model that is there is a block of its own.
    if kind == "policy" && !asked && fields.is_empty() {
        let Ok(model) = build.view.model(&title) else {
            return Ok(None);
        };
        build.policy(&model, &file)?;
        return Ok(Some(build.plan));
    }
    if let Some(model) = words.value("--model") {
        if !fields.is_empty() {
            let help = "The fields come from the model. Leave them out, or leave out --model";
            return Err(bad_word(
                "--model",
                "Fields and a model contradict each other",
                help,
            ));
        }
        let model = build.view.model(&names(model)?.0)?;
        words.one_of(&["--model", "--functions"])?;
        match kind {
            "controller" => build.controller(&model, &camel, &file)?,
            "policy" => {
                build.policy(&model, &file)?;
                let name = format!("{}Policy", lower(&model.name));
                build.plan.notes.push(format!(
                    "This policy guards nothing until a route asks it: ->can({name}.{}.update)",
                    model.name
                ));
            }
            "seeder" => build.seeder(&model, &file)?,
            _ if words.has("--form") => build.form(&model, &title, &file)?,
            _ => build.shown(&model, &title, &file)?,
        }
        return Ok(Some(build.plan));
    }
    if let Some(sample) = words.value("--sample") {
        if !fields.is_empty() {
            let help = "The fields come from the sample. Leave them out, or leave out --sample";
            let text = "Fields and a sample contradict each other";
            return Err(bad_word("--sample", text, help));
        }
        let made = super::sample::written(root, &title, sample)?;
        build
            .plan
            .new
            .insert(place(root, kind, &file, words)?, made.source);
        build.plan.notes = made.notes;
        build.plan.sample = Some(made.found);
        return Ok(Some(build.plan));
    }
    match kind {
        "model" => build.model(&title, &file, fields)?,
        "enum" => {
            let values = list(
                kind,
                "--values",
                words.value("--values").unwrap_or_default(),
            )?;
            let text = format!(
                "export enum {title} {{\n{}}}\n",
                lines(&with_commas(&values))
            );
            build.put("enum", &file, &title, &camel, text)?;
        }
        "module" | "extension" | "controller" => {
            let Some(value) = words.value("--functions") else {
                let help = format!("Example: {}", example(kind));
                return Err(refused("Say what goes into the file", &help));
            };
            let functions = list(kind, "--functions", value)?;
            let one = |f: &String| match kind {
                "module" => format!("export fn {f}(value: string): string => value\n"),
                "extension" => format!("export fn {f}(self: string): string => self\n"),
                _ => format!("export fn {f}(): string => \"{f}\"\n"),
            };
            let text = functions.iter().map(one).collect::<Vec<_>>().join("\n");
            build.put(kind, &file, &title, &camel, text)?;
        }
        "job" => build.job(&title, &camel, &file, &fields)?,
        "const" => {
            let mut text = String::new();
            for field in &fields {
                let Some(value) = &field.default else {
                    let help = format!("Example: {}", example(kind));
                    return Err(refused("A constant needs a value", &help));
                };
                let name = &field.name;
                text.push_str(&format!("export const {name}: {} = {value}\n", field.ty));
            }
            build.put(kind, &file, &title, &camel, text)?;
        }
        "native" => {
            let number = |flag: &str, usual: i64| match words.value(flag) {
                Some(text) => text
                    .parse::<i64>()
                    .map_err(|_| bad_word(text, "This is no number", "Write a whole number")),
                None => Ok(usual),
            };
            let (min, max) = (number("--min", 1)?, number("--max", 80)?);
            let text = format!(
                "export type {title} with [string] {{\n    min: {min}\n    max: {max}\n}}\n"
            );
            build.put(kind, &file, &title, &camel, text)?;
        }
        "mail" | "markdown" | "document" => {
            let help = format!("Example: {}", example(kind));
            return Err(refused("This type takes no fields and no model", &help));
        }
        _ => build.record(kind, &title, &camel, &file, &fields)?,
    }
    Ok(Some(build.plan))
}

fn with_commas(values: &[String]) -> Vec<String> {
    let last = values.len() - 1;
    let comma = |(i, v): (usize, &String)| {
        if i == last {
            v.clone()
        } else {
            format!("{v},")
        }
    };
    values.iter().enumerate().map(comma).collect()
}

fn lower(name: &str) -> String {
    let mut name = name.to_owned();
    name[..1].make_ascii_lowercase();
    name
}

fn place(root: &Path, kind: &str, file: &str, words: &Words) -> Result<String> {
    let found = TEMPLATES.iter().find(|t| t.0 == kind).ok_or_else(invalid)?;
    // `--dir` is for what was asked for, not for what comes with it.
    let dir = words.value("--dir").filter(|_| words.kind == kind);
    placed(root, found.1, file, dir)
}

/// `kscript db seed` imports every seeder, so a seeder is a block where the
/// database library runs blocks. With an older library the file runs. The
/// installed library says which, else the one that would be added.
fn seeder_blocks(root: &Path) -> bool {
    let read = |path: std::path::PathBuf| std::fs::read_to_string(path).ok();
    let installed = read(root.join("kscript.json")).and_then(|text| {
        let project: serde_json::Value = serde_json::from_str(&text).ok()?;
        let path = project["dependencies"]["kscript/database"]["path"].as_str()?;
        read(root.join(path).join("kscript.json"))
    });
    let manifest = installed.or_else(|| {
        let catalogue = crate::catalogue::Catalogue::load().ok()?;
        let manifest = catalogue.file("kscript-database/kscript.json").ok()?;
        Some(manifest.to_owned())
    });
    manifest.is_some_and(|text| text.contains("\"database/seeders\""))
}

impl Build<'_> {
    /// Adds a file. A template of the project takes the place of `text`.
    fn put(
        &mut self,
        kind: &str,
        file: &str,
        title: &str,
        camel: &str,
        text: String,
    ) -> Result<String> {
        self.put_with(kind, file, title, camel, text, "")
    }

    fn put_with(
        &mut self,
        kind: &str,
        file: &str,
        title: &str,
        camel: &str,
        mut text: String,
        fields: &str,
    ) -> Result<String> {
        let path = place(self.view.root, kind, file, self.words)?;
        if let Some(own) = custom(self.view.root, kind)? {
            if !fields.is_empty() && !own.contains("{{fields}}") {
                let help =
                    format!("Write {{{{fields}}}} in _templates/{kind}.kscript where they go");
                return Err(refused("Your template has no place for the fields", &help));
            }
            text = own
                .replace("{{fields}}", fields.trim_end().trim_start())
                .replace("{{Name}}", title)
                .replace("{{name}}", camel)
                .replace("{{file}}", leaf(file));
            self.plan.written.push(path.clone());
        }
        self.view.add(&path, text.clone());
        if self.plan.new.insert(path.clone(), text).is_some() {
            return Err(refused(
                "Two parts need the same file",
                text!("Choose another name"),
            ));
        }
        Ok(path)
    }

    /// Imports the types of the project that a field names.
    fn types(&self, field: &Field, file: &str, own: &str, imports: &mut Imports) -> Result<()> {
        for name in type_names(field).iter().filter(|n| *n != own) {
            match self.view.find(name)? {
                Some((found, _)) => imports.name(relative(file, &found), name),
                None => {
                    let help = format!(
                        "Make it first: kscript make model {name} name:string, or kscript make enum {name} --values one,two"
                    );
                    return Err(bad_word(
                        name,
                        "No file of the project exports this type",
                        &help,
                    ));
                }
            }
        }
        Ok(())
    }

    /// A struct, an error, a component or a view with the fields.
    fn record(
        &mut self,
        kind: &str,
        title: &str,
        camel: &str,
        file: &str,
        fields: &[Field],
    ) -> Result<()> {
        let path = place(self.view.root, kind, file, self.words)?;
        let mut imports = Imports::default();
        for field in fields {
            self.types(field, &path, title, &mut imports)?;
        }
        let rows: Vec<_> = fields.iter().map(Field::line).collect();
        let inside = lines(&rows);
        let text = match kind {
            "error" => {
                let mut said = vec![];
                if let Some(text) = self.words.value("--message") {
                    if text.len() > 200
                        || text.chars().any(|c| c.is_control() || "\"\\{}".contains(c))
                    {
                        let help = "Write plain text without quotes or braces";
                        return Err(bad_word(text, "This is no message", help));
                    }
                    said.push(format!("message: \"{text}\""));
                }
                if let Some(text) = self.words.value("--status") {
                    said.push(format!("status: {}", status(text)?));
                }
                let mut head = match said.is_empty() {
                    true => title.to_owned(),
                    false => format!("{title}({})", said.join(", ")),
                };
                if let Some(parent) = self.words.value("--extends") {
                    let parent = names(parent)?.0;
                    // A built-in error needs no import.
                    if let Some((found, _)) = self.view.find(&parent)? {
                        imports.name(relative(&path, &found), &parent);
                    }
                    head = format!("{head} extends {parent}");
                }
                match inside.is_empty() {
                    true => format!("export error {head}\n"),
                    false => format!("export error {head} {{\n{inside}}}\n"),
                }
            }
            "component" => {
                imports = imports.package(&["component", "html", "view"]);
                format!(
                    "export component {title} {{\n{inside}\n{}}}\n",
                    markup(file, fields)
                )
            }
            "view" => {
                imports = imports.package(&["html", "view"]);
                let first = fields.iter().find(|f| f.name == "title");
                let head = first.map_or(title.to_owned(), |_| "{title}".into());
                let rest: Vec<_> = fields
                    .iter()
                    .filter(|f| f.name != "title")
                    .cloned()
                    .collect();
                format!(
                    "export view {title}({}) {{\n    ```html\n    <h1>{head}</h1>\n{}    ```\n}}\n",
                    rows.join(", "),
                    paragraphs(&rest, "    ")
                )
            }
            "config" if modules::selected_pin(self.view.root, "kscript/settings")? => {
                imports = imports.package(&["settings"]);
                format!("export settings {title} {{\n{inside}}}\n")
            }
            "config" => {
                let free = |f: &Field| f.default.is_some() || f.optional;
                let own = if fields.iter().all(free) {
                    format!("\nexport fn defaults(): {title} => {title}()\n")
                } else {
                    String::new()
                };
                format!("export struct {title} {{\n{inside}}}\n{own}")
            }
            _ => format!("export struct {title} {{\n{inside}}}\n"),
        };
        // Blocks of a library compile with the packages of the project.
        self.plan.alone = true;
        self.put_with(kind, file, title, camel, imports.text() + &text, &inside)?;
        Ok(())
    }

    fn model(&mut self, title: &str, file: &str, fields: Vec<Field>) -> Result<()> {
        let path = place(self.view.root, "model", file, self.words)?;
        let mut imports = Imports::default().package(&["orm"]);
        let mut rows = vec!["id: orm.Id".to_owned()];
        let mut names = vec![];
        for field in &fields {
            let base = field.plain().to_owned();
            let own = base == title;
            let of = |ty: &str| -> Result<bool> {
                Ok(ty == title || matches!(self.view.find(ty)?, Some((_, Declared::Model))))
            };
            if let Some(item) = base.strip_prefix("list<").and_then(|t| t.strip_suffix('>'))
                && item.starts_with(|c: char| c.is_ascii_uppercase())
                && of(item)?
            {
                let help = format!(
                    "The other table holds the ID: kscript make model {item} {}:{title}. To read both ways, write both models in one file",
                    lower(title)
                );
                return Err(bad_word(
                    &field.line(),
                    "A list of rows is no column",
                    &help,
                ));
            }
            let capital = base.starts_with(|c: char| c.is_ascii_uppercase());
            let plain = base.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
            if capital && plain && of(&base)? {
                if field.default.is_some() || field.hidden || field.private {
                    let help = format!("Write {}:{base} or \"{}:{base}?\"", field.name, field.name);
                    return Err(bad_word(
                        &field.line(),
                        "A relation has no default and is not hidden",
                        &help,
                    ));
                }
                let mark = if field.nullable() { "?" } else { "" };
                rows.push(format!("{}_id: {base}.Id{mark}{}", field.name, field.flags));
                rows.push(format!("{}: orm.BelongsTo<{base}>{mark}", field.name));
                names.push(format!("{}_id", field.name));
                if own && !field.nullable() {
                    let help = format!(
                        "Write \"{}:{base}?\", as the first row has no other",
                        field.name
                    );
                    return Err(bad_word(
                        &field.line(),
                        "No first row could be saved",
                        &help,
                    ));
                }
            } else {
                rows.push(field.line());
            }
            names.push(field.name.clone());
            self.types(field, &path, title, &mut imports)?;
        }
        if let Some(name) = names
            .iter()
            .enumerate()
            .find(|(i, n)| names[..*i].contains(n))
        {
            let help = "The relation writes this column itself. Leave the field out";
            return Err(bad_word(name.1, "This name is used twice", help));
        }
        if fields.is_empty() {
            rows.push("name: string".into());
        }
        let inside = lines(&rows);
        let mut with = vec![];
        if self.words.has("--timestamps") {
            with.push("orm.Timestamps");
        }
        if self.words.has("--soft-deletes") {
            with.push("orm.SoftDeletes");
        }
        let with = match with.is_empty() {
            true => String::new(),
            false => format!(" with [{}]", with.join(", ")),
        };
        let text = format!(
            "{}export orm {title}(exposed){with} {{\n{inside}}}\n",
            imports.text()
        );
        self.put_with("model", file, title, &lower(title), text, &inside)?;
        let parts = [
            "--migration",
            "--policy",
            "--controller",
            "--seeder",
            "--component",
        ];
        if !parts.iter().any(|flag| self.words.wants(flag)) {
            return Ok(());
        }
        let model = self.view.model(title)?;
        let many = plural(file);
        self.plan.migration = self.words.wants("--migration");
        if self.plan.migration {
            self.plan.next.push(format!("kscript db migrate {SERVICE}"));
        }
        if self.words.wants("--policy") {
            self.policy(&model, file)?;
            if !self.words.wants("--controller") {
                self.plan
                    .notes
                    .push("The policy guards nothing until a route asks it with ->can(...)".into());
            }
        }
        if self.words.wants("--controller") {
            self.controller(&model, &plural(&lower(title)), &many)?;
        }
        if self.words.wants("--seeder") {
            self.seeder(&model, &many)?;
        }
        if self.words.wants("--component") {
            self.shown(&model, &format!("{title}Card"), &format!("{file}-card"))?;
        }
        self.plan.alone = !self.plan.migration && !self.words.wants("--controller");
        if self.words.has("--migration") && !self.words.has("--controller") {
            self.plan.notes.push(format!(
                "Import {path} in your program, or kscript db make sees a table without a model"
            ));
        }
        Ok(())
    }

    /// Whether files of the project ask who is signed in.
    fn signs_in(&self) -> bool {
        let files = self
            .view
            .files()
            .iter()
            .filter(|f| !f.starts_with("tests/"));
        files
            .filter_map(|f| self.view.read(f))
            .any(|text| text.contains("\"kscript/auth\""))
    }

    fn policy(&mut self, model: &Model, file: &str) -> Result<()> {
        let path = place(self.view.root, "policy", file, self.words)?;
        let (name, camel) = (&model.name, lower(&model.name));
        let signed = self.signs_in();
        let mut imports = Imports::default().package(&["policy"]);
        if signed {
            imports = imports.package(&["auth"]);
        }
        imports.name(relative(&path, &model.file), name);
        let (who, note) = if signed {
            (
                "user: auth.User",
                "// Everyone who is signed in may change every row. Nothing here checks an owner.",
            )
        } else {
            (
                "",
                "// Nobody signs in yet, so nobody may change a row. Write => true where a guest may.",
            )
        };
        let comma = if signed { ", " } else { "" };
        let text = format!(
            "{}{note}\n// The list of all rows asks nothing here.\npolicy {name}(strict: true) {{\n    fn view({camel}: {name}): bool => true\n    fn create({who}): bool => {signed}\n    fn update({who}{comma}{camel}: {name}): bool => {signed}\n    fn delete({who}{comma}{camel}: {name}): bool => {signed}\n}}\n",
            imports.text()
        );
        self.put("policy", file, name, &camel, text)?;
        let who = if signed {
            "Everyone who is signed in"
        } else {
            "Nobody yet"
        };
        self.plan.notes.push(format!(
            "{who} can add, change and delete {}. Decide who may in {path}.",
            plural(file).replace('-', " ")
        ));
        Ok(())
    }

    /// The policy of a model, read by the parser.
    fn guards(&self, model: &Model) -> Option<Guards> {
        let files = self.view.files().iter();
        files
            .filter(|f| f.starts_with(&format!("{}/", folder(self.view.root, "policies"))))
            .find_map(|file| {
                let text = self.view.read(file)?;
                let closed = text.contains("fn create(): bool => false");
                let no = |name: &str| {
                    let mut lines = text.lines().map(str::trim);
                    lines.any(|l| l.starts_with(name) && l.ends_with("bool => false"))
                };
                let mixed = [no("fn update("), no("fn delete(")] != [closed; 2];
                let source = Source::read(file, text).ok()?;
                Some(Guards {
                    abilities: source.abilities(&model.name)?,
                    signed: source.alias("kscript/auth").is_some(),
                    closed,
                    mixed,
                    file: file.clone(),
                })
            })
    }

    /// The models that a controller imports by name and that have a policy.
    fn guarded(&self, controller: &str) -> Vec<(Model, Guards)> {
        let source = self
            .view
            .read(controller)
            .and_then(|text| Source::read(controller, text).ok());
        let names = source.map(|s| s.names()).unwrap_or_default();
        let models = names.iter().filter_map(|n| self.view.model(n).ok());
        models
            .filter_map(|m| self.guards(&m).map(|g| (m, g)))
            .collect()
    }

    fn controller(&mut self, model: &Model, alias: &str, file: &str) -> Result<()> {
        let path = place(self.view.root, "controller", file, self.words)?;
        let (name, one) = (model.name.clone(), lower(&model.name));
        let input = format!("{name}Input");
        let mut imports = Imports::default().package(&["http", "orm", "routes", "web"]);
        imports.name(relative(&path, &model.file), &name);
        let mut rows = vec![];
        for field in &model.fields {
            match model.role(field) {
                Role::Key | Role::Relation | Role::Filled => continue,
                Role::Points(_) | Role::Value => {}
            }
            let free = field.default.is_some() || field.nullable();
            if field.hidden || field.private {
                if !free {
                    let help = format!(
                        "Write a default for {} in {}, or write the controller by hand",
                        field.name, model.file
                    );
                    return Err(bad_word(
                        &field.name,
                        "A request never sets this field",
                        &help,
                    ));
                }
                continue;
            }
            for ty in type_names(field) {
                // A default stays in the model.
                if !field.ty.contains(&ty) {
                    continue;
                }
                imports.name(relative(&path, &model.place(&ty)?), &ty);
            }
            let mark = if free { "?" } else { "" };
            rows.push(format!("{}{mark}: {}", field.name, field.ty));
        }
        if model.composed {
            self.plan.notes.push(format!(
                "{name} takes fields of another struct. Add those that a request may set to {input}."
            ));
        }
        let inside = lines(&rows);
        let made = match rows.is_empty() {
            true => "()",
            false => "(input)",
        };
        let (takes, changes) = match rows.is_empty() {
            true => (String::new(), String::new()),
            false => (format!("input: {input}"), format!(", input: {input}")),
        };
        let body = match rows.is_empty() {
            true => String::new(),
            false => format!(
                "// Whoever may add or change a row sets all of these. Take out what only you decide.\nexport struct {input} {{\n{inside}}}\n\n"
            ),
        };
        let update = match rows.is_empty() {
            true => one.clone(),
            false => format!("{name}->update({one}.id, input)"),
        };
        let text = format!(
            "{}{body}export fn index(page: string?): orm.Paged<{name}> => {name}->latest()->paginate(20, page: page)\n\nexport fn show({one}: {name}): {name} => {one}\n\nexport fn store({takes}): web.Response => routes.json({name}->create{made}->toJson(), http.created)\n\nexport fn update({one}: {name}{changes}): {name} => {update}\n\n// Another table may still point to this row.\nexport fn destroy({one}: {name}): web.Response {{\n    let gone = {name}->delete({one}.id) catch Conflict => false\n    if not gone => return routes.text(\"\", http.conflict)\n    return routes.text(\"\", http.noContent)\n}}\n",
            imports.text()
        );
        let title = names(&camel(file))?.0;
        self.put_with("controller", file, &title, alias, text, &inside)?;
        self.plan.alone = false;
        let address = format!("/{file}");
        let guards = self.guards(model);
        if let Some(guards) = &guards {
            for (_, ability) in ABILITIES {
                guards.decides(model, ability)?;
            }
        }
        let target = self.target(true)?;
        let source = self.source(&target)?;
        let mut added = vec![];
        let books = source.import(&Import::Alias(
            relative(&target.file, &path),
            alias.to_owned(),
        ))?;
        let mut before = vec![];
        added.extend(books.1);
        let mut policy = String::new();
        if let Some(guards) = &guards {
            let wanted =
                Import::Alias(relative(&target.file, &guards.file), format!("{one}Policy"));
            let (found, line) = source.import(&wanted)?;
            policy = format!("{found}.{name}");
            before.extend(line);
            if guards.signed {
                let auth = Import::Alias("kscript/auth".into(), "auth".into());
                before.extend(source.import(&auth)?.1);
            }
        }
        added.extend(before);
        let books = books.0;
        let (mut routes, mut written) = (vec![], vec![]);
        for (method, end, handler) in [
            ("get", String::new(), "index"),
            ("get", format!("/:{one}"), "show"),
            ("post", String::new(), "store"),
            ("put", format!("/:{one}"), "update"),
            ("delete", format!("/:{one}"), "destroy"),
        ] {
            let ability = ABILITIES
                .iter()
                .find(|(h, _)| *h == handler)
                .map(|(_, a)| a);
            let guard = match ability {
                Some(ability) if !policy.is_empty() => format!("->can({policy}.{ability})"),
                _ => String::new(),
            };
            written.push(format!(
                "{method}(\"{address}{end}\", {books}.{handler}){guard}"
            ));
            routes.push((method.to_owned(), format!("{address}{end}")));
        }
        self.append(&target, &source, &added, &routes, &written)?;
        self.test(model, file, &format!("{}{address}", target.prefix), &rows)?;
        if !guards
            .as_ref()
            .is_some_and(|g| g.signed || (g.closed && !g.mixed))
        {
            let place = guards.map_or(path, |g| g.file);
            self.plan.notes.push(format!(
                "Anyone can add, change and delete {}. Decide who may in {place}.",
                file.replace('-', " ")
            ));
        }
        self.plan.next.push(format!("kscript serve {SERVICE}"));
        Ok(())
    }

    /// A value for each field that has to be there.
    fn sample(
        &self,
        model: &Model,
        field: &Field,
        rows: &mut Rows,
        depth: usize,
    ) -> Result<Option<Sample>> {
        let both = |text: &str| {
            Ok(Some(Sample {
                json: text.to_owned(),
                source: text.to_owned(),
            }))
        };
        if let Role::Points(name) = model.role(field) {
            if depth > 4 || name == model.name {
                return Ok(None);
            }
            let other = self.view.model(&name)?;
            let variable = lower(&name);
            if !rows.models.iter().any(|(n, _)| *n == name) {
                let Some(values) = self.values(&other, rows, depth + 1)? else {
                    return Ok(None);
                };
                rows.models.push((name.clone(), other.file.clone()));
                rows.lines.push(format!(
                    "let {variable} = {name}->rows(1)->first() ?? {name}->create({values})"
                ));
            }
            return both(&format!("{variable}.id"));
        }
        match field.plain() {
            "string" => return both("\"Example\""),
            "int" => return both("1"),
            "float" => return both("1.5"),
            "bool" => return both("true"),
            "email" => return both("\"ada@example.com\""),
            "slug" => return both("\"example\""),
            "date" => return both("\"2026-12-25\""),
            "datetime" => return both("\"2026-12-25T10:00:00Z\""),
            "uuid" => return both("\"0f8fad5b-d9cb-469f-a165-70867728950e\""),
            _ => {}
        }
        let name = field.plain();
        if !name.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Ok(None);
        }
        let file = model.from.get(name).filter(|f| !f.is_empty());
        let Some(source) = file.and_then(|f| self.view.read(f)) else {
            return Ok(None);
        };
        let stmts = crate::syntax::parse_source(&source, true)?;
        let ty = stmts.iter().find_map(|s| match &s.kind {
            crate::syntax::S::Type(ty) if ty.name == name => Some((ty, &source[s.start..])),
            _ => None,
        });
        let Some((ty, text)) = ty else {
            return Ok(None);
        };
        if text.trim_start_matches("export ").starts_with("enum ") {
            let Some((value, _)) = ty.members.first() else {
                return Ok(None);
            };
            return Ok(Some(Sample {
                json: format!("\"{value}\""),
                source: format!("{name}.{value}"),
            }));
        }
        // A rule may name a const. One of this file is read here. No sample
        // is made from one of another file.
        use crate::syntax::{E, Expr, S};
        let constant = |name: &str| {
            stmts.iter().find_map(|s| match &s.kind {
                S::Bind {
                    mode,
                    name: n,
                    value,
                    ..
                } if mode == "const" && n == name => Some(value),
                S::Constant { name: n, value, .. } if n == name => Some(value),
                _ => None,
            })
        };
        let text_of = |value: &Expr| both(&source[value.start..value.end]);
        match ty.choices.first().map(|value| (value, &value.kind)) {
            Some((_, E::Name(name))) => {
                return match constant(name).map(|value| &value.kind) {
                    Some(E::List(items)) => items.first().map_or(Ok(None), text_of),
                    _ => Ok(None),
                };
            }
            Some((_, E::Property(..))) if !text.starts_with("enum ") => return Ok(None),
            Some((value, _)) => return text_of(value),
            None => {}
        }
        let mut bounds = [ty.min, ty.max];
        for (bound, written) in bounds.iter_mut().zip(&ty.written) {
            if let Some(name) = written.as_deref().and_then(|t| t.strip_prefix('@')) {
                let Some(E::Int(n)) = constant(name).map(|value| &value.kind) else {
                    return Ok(None);
                };
                *bound = Some(*n);
            }
        }
        let (min, max) = (bounds[0].unwrap_or(1), bounds[1].unwrap_or(i64::MAX));
        match ty.base.as_str() {
            "int" => both(&1.max(min).min(max).to_string()),
            "string" if ty.pattern.is_none() && min <= 1000 => {
                let mut word = "Example".repeat(1 + min.max(0) as usize / 7);
                word.truncate(max.clamp(0, 7.max(min)) as usize);
                both(&format!("\"{word}\""))
            }
            _ => Ok(None),
        }
    }

    /// `title: "Example", price: null`, for a row that is created by name.
    fn values(&self, model: &Model, rows: &mut Rows, depth: usize) -> Result<Option<String>> {
        let mut values = vec![];
        for field in &model.fields {
            if matches!(model.role(field), Role::Key | Role::Relation | Role::Filled)
                || field.default.is_some()
            {
                continue;
            }
            if field.nullable() {
                values.push(format!("{}: null", field.name));
                continue;
            }
            if field.private || field.hidden {
                return Ok(None);
            }
            let Some(sample) = self.sample(model, field, rows, depth)? else {
                return Ok(None);
            };
            if let Some((name, _)) = sample.source.split_once('.')
                && name.starts_with(|c: char| c.is_ascii_uppercase())
            {
                rows.models.push((name.to_owned(), model.place(name)?));
            }
            values.push(format!("{}: {}", field.name, sample.source));
        }
        Ok((!model.composed).then(|| values.join(", ")))
    }

    fn seeder(&mut self, model: &Model, file: &str) -> Result<()> {
        let path = place(self.view.root, "seeder", file, self.words)?;
        let mut rows = Rows::default();
        let name = &model.name;
        let mut imports = Imports::default().package(&["orm"]);
        imports.name(relative(&path, &model.file), name);
        let Some(values) = self.values(model, &mut rows, 0)? else {
            let help = format!(
                "Give the fields of {name} that need a value a default, or write the seeder by hand"
            );
            return Err(refused("No example row can be made for this model", &help));
        };
        for (name, file) in &rows.models {
            imports.name(relative(&path, file), name);
        }
        let blocks = seeder_blocks(self.view.root);
        let mut body = rows.lines.clone();
        body.push(format!("{name}->create({values})"));
        let guard = format!("if {name}->count() == 0 {{\n{}}}\n", lines(&body));
        let (text, run) = if blocks {
            // The block's name is the import of the library.
            imports
                .packages
                .insert("kscript/database".to_owned(), "seeder".to_owned());
            let inner: Vec<_> = guard.lines().map(str::to_owned).collect();
            let run = format!("fn run() {{\n{}}}\n", lines(&inner));
            let run: Vec<_> = run.lines().map(str::to_owned).collect();
            let text = format!(
                "{}// Run it with: kscript db seed {file}\n// It adds nothing to a table with rows.\nexport seeder {} {{\n{}}}\n",
                imports.text(),
                camel(file),
                lines(&run)
            );
            (text, format!("kscript db seed {file} {SERVICE}"))
        } else {
            let again = "Run this again whenever you like. It adds nothing to a table with rows.";
            let text = format!("{}// {again}\n{guard}", imports.text());
            (text, format!("kscript {path} {SERVICE}"))
        };
        self.put("seeder", file, name, &lower(name), text)?;
        self.plan.next.push(run);
        Ok(())
    }

    /// The component that shows one row.
    fn shown(&mut self, model: &Model, title: &str, file: &str) -> Result<()> {
        let path = place(self.view.root, "component", file, self.words)?;
        let mut imports = Imports::default().package(&["component", "html", "view"]);
        let mut fields = vec![];
        for field in &model.fields {
            if model.role(field) != Role::Value || field.hidden || field.private {
                continue;
            }
            for ty in type_names(field) {
                imports.name(relative(&path, &model.place(&ty)?), &ty);
            }
            fields.push(Field {
                flags: String::new(),
                ..field.clone()
            });
        }
        let rows: Vec<_> = fields.iter().map(Field::line).collect();
        let inside = lines(&rows);
        let text = format!(
            "{}export component {title} {{\n{inside}\n{}}}\n",
            imports.text(),
            markup(leaf(file), &fields)
        );
        self.put_with("component", file, title, &lower(title), text, &inside)?;
        Ok(())
    }

    /// A component that changes one row: a form with each field of the model.
    fn form(&mut self, model: &Model, title: &str, file: &str) -> Result<()> {
        let path = place(self.view.root, "component", file, self.words)?;
        let mut imports = Imports::default().package(&["component", "html", "orm", "view"]);
        let name = &model.name;
        imports.name(relative(&path, &model.file), name);
        let fields: Vec<_> = model
            .fields
            .iter()
            .filter(|f| model.role(f) == Role::Value && !f.hidden && !f.private)
            .filter(|f| matches!(f.plain(), "string" | "int" | "float" | "email" | "slug"))
            .collect();
        if fields.is_empty() {
            let help = "The form takes text and number fields. Write it by hand";
            return Err(refused("The model has no field for a form", help));
        }
        let mut state = vec![format!("id: {name}.Id")];
        let (mut takes, mut sets, mut inputs) = (vec![], vec![], String::new());
        for field in &fields {
            let (key, ty) = (&field.name, field.plain());
            let (usual, kind) = match ty {
                "int" => ("0", "number"),
                "float" => ("0.0", "number"),
                _ => ("\"\"", "text"),
            };
            let ty = if matches!(ty, "int" | "float") {
                ty
            } else {
                "string"
            };
            state.push(format!("{key}: {ty} = {usual}"));
            takes.push(format!("{key}: {ty}"));
            sets.push(format!("{key}: {key}"));
            let mut label = key.replace('_', " ");
            label[..1].make_ascii_uppercase();
            inputs.push_str(&format!(
                "      <label>{label} <input type=\"{kind}\" bind={{{key}}}></label>\n"
            ));
        }
        let back: Vec<_> = sets.clone();
        let text = format!(
            "{}// Whoever sees this can change the row. Ask a policy before the update.\nexport component {title} {{\n{}\n    action save({}) {{\n        {name}->update(id, {})\n        return {{{}}}\n    }}\n\n    ```html\n    <form on:submit={{save}}>\n{inputs}      <button>Save</button>\n    </form>\n```\n}}\n",
            imports.text(),
            lines(&state),
            takes.join(", "),
            sets.join(", "),
            back.join(", "),
        );
        self.put("component", file, title, &lower(title), text)?;
        self.plan
            .notes
            .push("The form asks no policy. Add one before others use it".into());
        Ok(())
    }

    /// A queue and its job, with the fields that were typed.
    fn job(&mut self, title: &str, camel: &str, file: &str, fields: &[Field]) -> Result<()> {
        let mut imports = Imports::default().package(&["job", "queue"]);
        let path = place(self.view.root, "job", file, self.words)?;
        for field in fields {
            self.types(field, &path, title, &mut imports)?;
        }
        let rows: Vec<_> = fields.iter().map(Field::line).collect();
        let inside = lines(&rows);
        let text = format!(
            "{}export queue {title}Jobs(retries: 3, backoff: 30s) {{}}\n\nexport job {title}(queues: [{title}Jobs]) {{\n{inside}\n    fn handle(item: {title}): bool {{\n        echo \"{title} {{item}}\"\n        return true\n    }}\n}}\n",
            imports.text()
        );
        self.plan.alone = true;
        self.put_with("job", file, title, camel, text, &inside)?;
        Ok(())
    }

    /// A test of the whole controller, on a database of its own.
    fn test(&mut self, model: &Model, file: &str, address: &str, input: &[String]) -> Result<()> {
        let path = place(self.view.root, "test", file, self.words)?;
        let mut rows = Rows::default();
        let mut imports = Imports::default().package(&["database", "test", "test-app"]);
        let mut values = vec![];
        let mut whole = !model.composed;
        for field in &model.fields {
            let free = field.default.is_some() || field.nullable() || field.hidden || field.private;
            if free || matches!(model.role(field), Role::Key | Role::Relation | Role::Filled) {
                continue;
            }
            match self.sample(model, field, &mut rows, 0)? {
                Some(sample) => values.push(format!("{}: {}", field.name, sample.json)),
                None => whole = false,
            }
        }
        let guards = self.guards(model);
        let closed = guards.as_ref().is_some_and(|g| g.closed);
        let mixed = guards.as_ref().is_some_and(|g| g.mixed);
        let guarded = guards.is_some_and(|g| g.signed);
        // Nobody may send a row, so the test writes one itself.
        let row = match closed && whole {
            true => self.values(model, &mut rows, 0)?,
            false => None,
        };
        let mut body = vec![];
        let mut tables: Vec<_> = rows.models.clone();
        tables.retain(|(name, _)| matches!(self.view.model(name), Ok(m) if m.name == *name));
        tables.push((model.name.clone(), model.file.clone()));
        if self.plan.migration || self.migrated(&tables) {
            body.push("database.migrate()".to_owned());
        } else {
            // An imported model is a function that gives the model.
            let names: Vec<_> = tables.iter().map(|(n, _)| format!("{n}()")).collect();
            body.push(format!(
                "database.migrate([database.tables([{}])])",
                names.join(", ")
            ));
            for (name, file) in &tables {
                imports.name(relative(&path, file), name);
            }
        }
        if whole {
            for (name, file) in &rows.models {
                imports.name(relative(&path, file), name);
            }
            if !rows.lines.is_empty() {
                imports = imports.package(&["orm"]);
            }
            body.extend(rows.lines.iter().map(|line| {
                // The database of a test is empty.
                line.split_once(" ?? ")
                    .map_or(line.clone(), |(head, create)| {
                        let name = head.split(" = ").next().unwrap_or_default();
                        format!("{name} = {create}")
                    })
            }));
        }
        let json = format!("{{{}}}", values.join(", "));
        if let Some(row) = &row {
            imports = imports.package(&["orm"]);
            imports.name(relative(&path, &model.file), &model.name);
            body.push(format!("{}->create({row})", model.name));
        }
        let mut expect = |call: String, status: u16| {
            body.push(format!("test.equal(app.{call}.status, {status})"));
        };
        expect(format!("get(\"{address}\")"), 200);
        if closed {
            // A guest reads, and changes nothing.
            expect(format!("post(\"{address}\", json: {json})"), 403);
            if row.is_some() {
                expect(format!("get(\"{address}/1\")"), 200);
                if !mixed {
                    expect(format!("put(\"{address}/1\", json: {json})"), 403);
                    expect(format!("delete(\"{address}/1\")"), 403);
                }
            }
        } else if whole && !guarded {
            let sent = if input.is_empty() {
                String::new()
            } else {
                format!(", json: {json}")
            };
            expect(format!("post(\"{address}\"{sent})"), 201);
            expect(format!("get(\"{address}/1\")"), 200);
            if !mixed {
                expect(format!("put(\"{address}/1\"{sent})"), 200);
                expect(format!("delete(\"{address}/1\")"), 204);
            }
        }
        // A row stays when the test may not delete the one that it sent.
        let stays = row.is_some() || (mixed && whole && !closed && !guarded);
        let missing = if stays { 2 } else { 1 };
        expect(format!("get(\"{address}/{missing}\")"), 404);
        if closed {
            // The policy is asked before the input is read.
        } else if guarded {
            expect(format!("post(\"{address}\", json: {json})"), 401);
        } else if !values.is_empty() || !whole {
            expect(format!("post(\"{address}\", json: {{}})"), 422);
        }
        let title = names(&camel(file))?.0;
        let text = format!(
            "{}fn test{title}() {{\n{}}}\n",
            imports.text(),
            lines(&body)
        );
        self.put("test", file, &title, &lower(&title), text)?;
        Ok(())
    }

    /// Whether the migrations of the project make each of these tables.
    fn migrated(&self, tables: &[(String, String)]) -> bool {
        let files = self.view.files().iter();
        let texts: Vec<_> = files
            .filter(|f| {
                f.starts_with(&format!(
                    "{}/",
                    folder(self.view.root, "database/migrations")
                ))
            })
            .filter_map(|f| self.view.read(f))
            .collect();
        tables.iter().all(|(name, _)| {
            let Ok((.., file)) = names(name) else {
                return false;
            };
            let create = format!("create(\"{}s\")", file.replace('-', "_"));
            texts.iter().any(|t| t.contains(&create))
        })
    }
}

/// Where a new route goes.
struct Target {
    file: String,
    /// The word of its block.
    word: String,
    prefix: String,
    /// The entry file, when the route file has to be listed there first.
    list: Option<String>,
}

impl Build<'_> {
    fn main(&self) -> Result<Source> {
        let main = modules::app_main(self.view.root)?;
        let name = main
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|n| n.to_str());
        let help = "Routes belong to a program. Write a main.kscript with a bootstrap block";
        let name = name.ok_or_else(|| refused("The project has no main.kscript", help))?;
        Source::read(name, self.view.read(name).ok_or_else(conflict)?)
    }

    fn target(&self, api: bool) -> Result<Target> {
        let main = self.main()?;
        let wanted = if api { API } else { WEB };
        if !main.holds("bootstrap") {
            if let Some(word) = main.alias("kscript/routes")
                && main.holds(word)
            {
                return Ok(Target {
                    file: main.file.clone(),
                    word: word.to_owned(),
                    prefix: if api { "/api".into() } else { String::new() },
                    list: None,
                });
            }
            let help = format!(
                "Add to {}: bootstrap {{ routes(\"{wanted}\"{}) }}",
                main.file,
                if api { ", prefix: \"/api\"" } else { "" }
            );
            let mut e = refused("The program lists no route files", &help);
            e["file"] = json!(main.file);
            return Err(e);
        }
        let listed = main.listed()?;
        let found = listed.iter().find(|(file, _)| file == wanted);
        // Asked for by name, an address never moves to pages without a prefix.
        let named = |prefix: &str| !self.words.has("--api") || !prefix.is_empty();
        let only = listed
            .first()
            .filter(|(_, prefix)| listed.len() == 1 && named(prefix));
        if let Some((file, prefix)) = found.or(only) {
            let text = self.view.read(file).ok_or_else(conflict)?;
            let source = Source::read(file, text)?;
            let word = source
                .alias("kscript/routes")
                .unwrap_or("routes")
                .to_owned();
            return Ok(Target {
                file: file.clone(),
                word,
                prefix: prefix.clone(),
                list: None,
            });
        }
        Ok(Target {
            file: wanted.to_owned(),
            word: "routes".into(),
            prefix: if api { "/api".into() } else { String::new() },
            list: Some(main.file.clone()),
        })
    }

    fn source(&self, target: &Target) -> Result<Source> {
        if target.list.is_none() {
            return Source::read(
                &target.file,
                self.view.read(&target.file).ok_or_else(conflict)?,
            );
        }
        if self.view.has(&target.file) {
            let help = "List it in the bootstrap block of the program first";
            return Err(refused(
                "A route file is there that the program does not use",
                help,
            ));
        }
        Source::read(&target.file, "import \"kscript/routes\" as routes\n".into())
    }

    /// Adds routes to a file and lists it, after a look at every other route.
    fn append(
        &mut self,
        target: &Target,
        source: &Source,
        imports: &[String],
        routes: &[(String, String)],
        lines: &[String],
    ) -> Result<()> {
        let main = self.main()?;
        let mut there = vec![];
        if target.list.is_none() {
            let routes = source.routes(&target.word, &target.prefix);
            let by_hand = |e: Value| {
                let mut all = source.unchanged(imports, Some((&target.word, lines)));
                all["message"] = e["message"].clone();
                all
            };
            for route in routes.map_err(by_hand)? {
                there.push((target.file.clone(), route, true));
            }
        }
        if main.holds("bootstrap") {
            let mut before = true;
            for (file, prefix) in main.listed()? {
                if file == target.file {
                    before = false;
                    continue;
                }
                let Some(text) = self.view.read(&file) else {
                    continue;
                };
                let other = Source::read(&file, text)?;
                let word = other.alias("kscript/routes").unwrap_or("routes");
                for route in other.routes(word, &prefix).unwrap_or_default() {
                    there.push((file.clone(), route, before || target.list.is_some()));
                }
            }
        }
        for (method, path) in routes {
            let full = format!("{}{path}", target.prefix);
            let full = full.trim_end_matches('/');
            for (file, route, before) in &there {
                if route.method != *method && route.method != "any" && method != "any" {
                    continue;
                }
                if let Some((module, handler)) = &route.needs {
                    let module = absolute(file, module);
                    let source = self.view.read(&module).map(|t| Source::read(&module, t));
                    if let Some(Ok(source)) = source
                        && !source.declares(handler)
                    {
                        continue;
                    }
                }
                let first = *before && covers(&route.path, full);
                if first || covers(full, &route.path) && covers(&route.path, full) {
                    let help = format!(
                        "Line {} of {file} answers {} {}. Remove it or choose another path",
                        route.line,
                        method.to_uppercase(),
                        if route.path.is_empty() {
                            "/"
                        } else {
                            &route.path
                        }
                    );
                    let mut e = refused("Another route answers this already", &help);
                    e["file"] = json!(file);
                    e["line"] = json!(route.line);
                    e["path"] = json!(full);
                    return Err(e);
                }
            }
        }
        if self.words.kind == "route" && !target.prefix.is_empty() {
            let note = format!("It answers at {}{}", target.prefix, routes[0].1);
            self.plan.notes.push(note);
        }
        let text = match &target.list {
            Some(_) => format!(
                "{}{}\n\nroutes {{\n{}}}\n",
                source.text,
                imports.join("\n"),
                self::lines(lines)
            ),
            None => source.with(imports, Some((&target.word, lines)), "")?,
        };
        self.plan.routes.insert(target.file.clone(), lines.len());
        self.plan.alone = false;
        match &target.list {
            Some(_) => {
                self.view.add(&target.file, text.clone());
                self.plan.new.insert(target.file.clone(), text);
                let prefix = match target.prefix.as_str() {
                    "" => String::new(),
                    prefix => format!(", prefix: \"{prefix}\""),
                };
                let line = format!("routes(\"{}\"{prefix})", target.file);
                let new = main.with(&[], Some(("bootstrap", &[line])), "")?;
                self.change(&main, new);
            }
            None => self.change(source, text),
        }
        Ok(())
    }

    fn change(&mut self, source: &Source, new: String) {
        self.view.add(&source.file, new.clone());
        let old = source.text.clone();
        self.plan
            .changed
            .entry(source.file.clone())
            .or_insert((old, String::new()))
            .1 = new;
    }

    fn route(&mut self, path: &str) -> Result<()> {
        let help = format!("Example: {}", example("route"));
        self.words.one_of(&["--to", "--resource", "--view"])?;
        let path = if path.len() > 1 {
            path.strip_suffix('/').unwrap_or(path)
        } else {
            path
        };
        let segments = segments(path)?;
        let method = self.words.value("--method").unwrap_or("get").to_lowercase();
        if !["get", "post", "put", "patch", "delete", "options", "any"].contains(&method.as_str()) {
            let help = "Use get, post, put, patch, delete, options or any";
            return Err(bad_word(&method, "Unknown method", help));
        }
        let name = match self.words.value("--name") {
            Some(name) => format!("->name({})", list("route", "--name", name)?.join("")),
            None => String::new(),
        };
        let target = self.target(self.words.has("--api"))?;
        let source = self.source(&target)?;
        let mut types = vec![];
        for ty in segments.iter().filter_map(|(_, ty)| ty.as_deref()) {
            if ty.starts_with(|c: char| c.is_ascii_uppercase()) {
                let Some((file, _)) = self.view.find(ty)? else {
                    return Err(bad_word(
                        ty,
                        "No file of the project exports this type",
                        &help,
                    ));
                };
                let wanted = Import::Name(relative(&target.file, &file), ty.to_owned());
                types.extend(source.import(&wanted)?.1);
            }
        }
        // A path with types is written without quotes.
        let written = match segments.iter().any(|(_, ty)| ty.is_some()) {
            true => path.to_owned(),
            false => format!("\"{path}\""),
        };
        if let Some(view) = self.words.value("--view") {
            let title = names(view)?.0;
            let found = self.view.declaring(&title);
            let Some((file, _)) = found.iter().find(|(_, kind)| *kind == Declared::View) else {
                let help = format!("Make it first: kscript make view {title} title:string");
                return Err(bad_word(view, "The project has no such view", &help));
            };
            let wanted = Import::Alias(
                relative(&target.file, file),
                format!("{}View", lower(&title)),
            );
            let (alias, line) = source.import(&wanted)?;
            let text = format!("{method}({written}, {alias}.{title}){name}");
            types.extend(line);
            return self.append(
                &target,
                &source,
                &types,
                &[(method, path.to_owned())],
                &[text],
            );
        }
        if let Some(resource) = self.words.value("--resource") {
            self.words.one_of(&["--resource", "--name"])?;
            self.words.one_of(&["--resource", "--method"])?;
            if segments.iter().any(|(_, ty)| ty.is_some()) {
                let help = "Write the segments without a type, or add each route with --to";
                return Err(bad_word(path, "A resource has no typed path", help));
            }
            let file = self.handlers(resource)?;
            if !self.view.has(&file) {
                let help =
                    format!("Make it first: kscript make controller {resource} --model Book");
                return Err(bad_word(
                    resource,
                    "The project has no such controller",
                    &help,
                ));
            }
            let wanted = Import::Alias(relative(&target.file, &file), camel(resource));
            let (alias, line) = source.import(&wanted)?;
            let text = format!("resource(\"{path}\", {alias})");
            let line: Vec<_> = line.into_iter().collect();
            let there = Source::read(&file, self.view.read(&file).ok_or_else(conflict)?)?;
            let all: Vec<_> = RESOURCE
                .iter()
                .filter(|(handler, ..)| there.declares(handler))
                .map(|(_, method, end)| ((*method).to_owned(), format!("{path}{end}")))
                .collect();
            if let Some((model, guards)) = self.guarded(&file).first() {
                let help = format!(
                    "Add each route with --to, or write kscript make controller NAME --model {}. Those ask {}",
                    model.name, guards.file
                );
                return Err(bad_word(
                    resource,
                    "A resource route asks no policy, and this controller has one",
                    &help,
                ));
            }
            if all.is_empty() {
                let help = "It needs index, show, store, update or destroy";
                return Err(bad_word(
                    resource,
                    "This controller answers no resource",
                    help,
                ));
            }
            if all.iter().any(|(method, _)| method != "get") {
                self.open(&file);
            }
            return self.append(&target, &source, &line, &all, &[text]);
        }
        // Without a word about it, the path says who answers.
        let by_path = action(path, &method);
        let to = self.words.value("--to").unwrap_or(&by_path);
        let Some((controller, handler)) = to.split_once('.') else {
            return Err(bad_word(to, "Write the controller and its function", &help));
        };
        let handler = list("route", "--to", handler)?.join("");
        let file = self.handlers(controller)?;
        let guard = self.handler(&file, &handler, &segments, &method, &target, &source)?;
        let wanted = Import::Alias(relative(&target.file, &file), camel(controller));
        let (alias, line) = source.import(&wanted)?;
        types.extend(line);
        types.extend(guard.1);
        if guard.0.is_empty() && method != "get" {
            self.open(&file);
        }
        let text = format!("{method}({written}, {alias}.{handler}){}{name}", guard.0);
        self.append(
            &target,
            &source,
            &types,
            &[(method, path.to_owned())],
            &[text],
        )
    }

    /// Says that nothing asks who sends this request.
    fn open(&mut self, controller: &str) {
        self.plan.notes.push(format!(
            "Anyone can send this request. Ask a policy with ->can(...), or decide who may in {controller}."
        ));
    }

    fn handlers(&self, name: &str) -> Result<String> {
        if !name.split('/').all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }) {
            let help = "Write the name of a file in controllers/, such as books";
            return Err(bad_word(name, "This is no controller", help));
        }
        let direct = format!("{}/{name}.kscript", folder(self.view.root, "controllers"));
        if self.view.has(&direct) {
            return Ok(direct);
        }
        place(
            self.view.root,
            "controller",
            &names(&camel(name))?.2,
            self.words,
        )
    }

    /// Makes the handler if it is missing. Gives the guard its route needs,
    /// with the imports of that.
    fn handler(
        &mut self,
        file: &str,
        handler: &str,
        path: &[(String, Option<String>)],
        method: &str,
        target: &Target,
        routes: &Source,
    ) -> Result<(String, Vec<String>)> {
        let mut params = vec![];
        let mut imports = vec![];
        let mut guard = (String::new(), vec![]);
        let mut asked = vec![];
        for (name, ty) in path {
            let title = match ty {
                Some(ty) => ty.clone(),
                None => names(name).map(|n| n.0).unwrap_or_default(),
            };
            let model = match ty {
                Some(ty) if ty.starts_with(|c: char| c.is_ascii_lowercase()) => None,
                Some(ty) => {
                    if let Some((found, _)) = self.view.find(ty)? {
                        imports.push(Import::Name(relative(file, &found), ty.clone()));
                    }
                    self.view.model(ty).ok()
                }
                None => self.view.model(&title).ok(),
            };
            let ty = match (&model, ty) {
                (_, Some(ty)) => ty,
                (Some(model), None) => {
                    imports.push(Import::Name(relative(file, &model.file), title.clone()));
                    &title
                }
                (None, None) => "string",
            };
            params.push(format!("{name}: {ty}"));
            let Some(model) = model else { continue };
            if let Some(policy) = self.guards(&model) {
                let ability = match method {
                    "get" => "view",
                    "delete" => "delete",
                    _ => "update",
                };
                asked.push((name.clone(), model, policy, ability));
            }
        }
        // A new row has no record in the path to ask about.
        if asked.is_empty() && handler == "store" {
            let models = self.guarded(file).into_iter();
            asked.extend(models.map(|(m, g)| (lower(&m.name), m, g, "create")));
        }
        for (name, model, policy, ability) in asked {
            policy.decides(&model, ability)?;
            let wanted = Import::Alias(
                relative(&target.file, &policy.file),
                format!("{name}Policy"),
            );
            let (alias, line) = routes.import(&wanted)?;
            guard
                .0
                .push_str(&format!("->can({alias}.{}.{ability})", model.name));
            guard.1.extend(line);
            if ability != "view" && policy.signed {
                let auth = Import::Alias("kscript/auth".into(), "auth".into());
                guard.1.extend(routes.import(&auth)?.1);
            }
        }
        let code = format!(
            "export fn {handler}({}): string => \"{handler}\"\n",
            params.join(", ")
        );
        if !self.view.has(file) {
            let mut all = Imports::default();
            for import in &imports {
                if let Import::Name(path, name) = import {
                    all.name(path.clone(), name);
                }
            }
            let text = all.text() + &code;
            self.view.add(file, text.clone());
            self.plan.new.insert(file.to_owned(), text);
            return Ok(guard);
        }
        let source = Source::read(file, self.view.read(file).ok_or_else(conflict)?)?;
        if source.declares(handler) {
            return Ok(guard);
        }
        let mut lines = vec![];
        for import in &imports {
            lines.extend(source.import(import)?.1);
        }
        let new = source.with(&lines, None, &code)?;
        self.change(&source, new);
        Ok(guard)
    }
}

impl Guards {
    /// A policy without an ability would leave its route open without a word.
    fn decides(&self, model: &Model, ability: &str) -> Result<()> {
        if self.abilities.iter().any(|a| a == ability) {
            return Ok(());
        }
        let help = format!("Write fn {ability}(...): bool in {}", self.file);
        let text = format!("The policy of {} does not decide this", model.name);
        let mut e = bad_word(ability, &text, &help);
        e["file"] = json!(self.file);
        Err(e)
    }
}

/// `/books/:book/cover` is answered by `books.cover`, `GET /books` by
/// `books.index` and `DELETE /books/:book` by `books.destroy`.
fn action(path: &str, method: &str) -> String {
    let parts: Vec<_> = path.split('/').filter(|p| !p.is_empty()).collect();
    let mut plain = parts.iter().filter(|p| !p.starts_with(':'));
    let controller = plain.next().copied().unwrap_or("home");
    let usual = match method {
        "post" => "store",
        "put" | "patch" => "update",
        "delete" => "destroy",
        _ if parts.last().is_some_and(|p| p.starts_with(':')) => "show",
        _ => "index",
    };
    let handler = plain
        .next_back()
        .map_or(usual.to_owned(), |last| camel(last));
    format!("{controller}.{handler}")
}

/// The named segments of a path, each with its type if it has one.
fn segments(path: &str) -> Result<Vec<(String, Option<String>)>> {
    let help = format!("Example: {}", example("route"));
    let bad = |text: &str| Err(bad_word(path, text, &help));
    let mut found: Vec<(String, Option<String>)> = vec![];
    let parts: Vec<_> = path[1..].split('/').collect();
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    for (i, part) in parts.iter().enumerate().filter(|_| path != "/") {
        let Some(part) = part.strip_prefix(':') else {
            let plain = |c: char| c.is_ascii_alphanumeric() || "-._~".contains(c);
            if matches!(*part, "" | "." | "..") || !part.chars().all(plain) {
                return bad("This is no path");
            }
            continue;
        };
        let (name, ty) = match part.split_once('<') {
            Some((name, ty)) => (name, Some(ty.strip_suffix('>').unwrap_or(""))),
            None => (part, None),
        };
        let name = match name.strip_suffix('*') {
            Some(name) if i + 1 == parts.len() => name,
            _ => name,
        };
        if !name.starts_with(|c: char| c.is_ascii_alphabetic())
            || !name.chars().all(word)
            || name.len() > 64
            || ty.is_some_and(|ty| ty.is_empty() || !ty.chars().all(word))
            || found.iter().any(|(n, _)| n == name)
        {
            return bad("This is no path");
        }
        found.push((name.to_owned(), ty.map(str::to_owned)));
    }
    if path.len() > 1000 || parts.len() > 32 {
        return bad("This path is too long");
    }
    if found.iter().any(|(_, ty)| ty.is_some()) && found.iter().any(|(_, ty)| ty.is_none()) {
        return bad("Give every segment a type, or none");
    }
    Ok(found)
}

/// `line-items` to `lineItems`.
fn camel(name: &str) -> String {
    let mut parts = name.split('-');
    let mut text = lower_first(parts.next().unwrap_or_default());
    for part in parts.filter(|p| !p.is_empty()) {
        text.push_str(&part[..1].to_ascii_uppercase());
        text.push_str(&part[1..]);
    }
    text
}

fn lower_first(text: &str) -> String {
    match text.is_empty() {
        true => String::new(),
        false => lower(text),
    }
}

fn status(text: &str) -> Result<u16> {
    let status = text.parse().ok();
    let status = status.filter(|s| (400..600).contains(s) && !matches!(s, 405 | 500));
    status.ok_or_else(|| {
        let help = "Write a number from 400 to 599. 405 and 500 have their own meaning";
        bad_word(text, "This is no status of an error", help)
    })
}

/// The fields that a page can show, each on a line of its own.
fn paragraphs(fields: &[Field], indent: &str) -> String {
    let shows = |f: &&Field| {
        let ty = f.plain();
        !f.hidden
            && !f.private
            && !ty.contains(['<', '|'])
            && !matches!(ty, "any" | "map" | "list" | "bytes")
    };
    let line = |f: &Field| {
        let mut label = f.name.replace('_', " ");
        label[..1].make_ascii_uppercase();
        format!("{indent}<p>{label}: {{{}}}</p>\n", f.name)
    };
    fields.iter().filter(shows).map(line).collect()
}

fn markup(file: &str, fields: &[Field]) -> String {
    format!(
        "    ```html\n    <article class=\"{file}\">\n{}    </article>\n```\n",
        paragraphs(fields, "      ")
    )
}
