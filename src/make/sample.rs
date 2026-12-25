//! `kscript make type Repo --sample data/repo.json`: the structs and `json`
//! mappings that read the JSON in a file. Its values are looked at for their
//! type alone: none is kept, written or printed.
use super::words::refused;
use super::*;
use crate::codec::{self, Parser};
use crate::syntax::{self, S};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::Component;

const MOST: u64 = 1 << 20;
const DEPTH: usize = 32;
const FIELDS: usize = 4096;
/// A struct holds no more. An object with more keys is a map of its own data.
const KEYS: usize = 256;
/// How many paths one line of the output names.
const SHOWN: usize = 12;

/// Everything that stood in one place of the sample.
#[derive(Default)]
struct Seen {
    null: bool,
    /// `string`, `bool`, `int` or `float`.
    plain: Option<&'static str>,
    list: Option<Box<Seen>>,
    object: Option<Vec<Entry>>,
    /// How many objects stood here.
    objects: usize,
    /// It has more keys than a struct.
    wide: bool,
    mixed: bool,
}

struct Entry {
    key: String,
    seen: Seen,
    count: usize,
}

struct Reading<'a> {
    parser: Parser<'a>,
    text: &'a str,
    fields: usize,
}

impl Reading<'_> {
    fn wrong(&self, message: &str) -> Value {
        let before = &self.text[..self.parser.at().min(self.text.len())];
        let line = before.matches('\n').count() + 1;
        let mut e = refused(
            &format!("{message}, on line {line} of the sample"),
            "Save one answer of the other program as a file, and name that file",
        );
        e["line"] = json!(line);
        e
    }

    fn sign(&mut self, sign: u8) -> Result<()> {
        self.parser.space();
        match self.parser.eat(sign) {
            true => Ok(()),
            false => Err(self.wrong("This is no valid JSON")),
        }
    }

    /// Whether another item follows, after `first` or a comma.
    fn more(&mut self, end: u8, first: &mut bool) -> Result<bool> {
        self.parser.space();
        if self.parser.eat(end) {
            return Ok(false);
        }
        if !std::mem::take(first) {
            self.sign(b',')?;
        }
        Ok(true)
    }

    fn value(&mut self, seen: &mut Seen, depth: usize) -> Result<()> {
        self.parser.space();
        let mut first = true;
        let open = [b'[', b'{'].into_iter().find(|open| self.parser.eat(*open));
        if open.is_some() && depth > DEPTH {
            return Err(self.wrong("This nests more than 32 levels"));
        }
        if open == Some(b'[') {
            let list = seen.list.get_or_insert_default();
            while self.more(b']', &mut first)? {
                self.value(list, depth + 1)?;
            }
        } else if open.is_some() {
            seen.objects += 1;
            let entries = seen.object.get_or_insert_default();
            let mut here = BTreeSet::new();
            while self.more(b'}', &mut first)? {
                self.parser.space();
                let key = self.parser.string();
                let key = key.ok_or_else(|| self.wrong("This is no valid JSON"))?;
                if !here.insert(key.clone()) {
                    return Err(self.wrong("An object has a key twice"));
                }
                self.sign(b':')?;
                let at = entries.iter().position(|e| e.key == key);
                if seen.wide || at.is_none() && entries.len() == KEYS {
                    seen.wide = true;
                    entries.clear();
                    let fields = self.fields;
                    self.value(&mut Seen::default(), depth + 1)?;
                    self.fields = fields;
                    continue;
                }
                let at = match at {
                    Some(at) => at,
                    None => {
                        self.fields += 1;
                        if self.fields > FIELDS {
                            return Err(self.wrong("This has more than 4096 different keys"));
                        }
                        entries.push(Entry {
                            key,
                            seen: Seen::default(),
                            count: 0,
                        });
                        entries.len() - 1
                    }
                };
                entries[at].count += 1;
                self.value(&mut entries[at].seen, depth + 1)?;
            }
        } else {
            let kind = self.parser.plain();
            let kind = kind.ok_or_else(|| self.wrong("This is no value that KScript reads"))?;
            match (kind, seen.plain) {
                ("null", _) => seen.null = true,
                ("int", Some("float")) | ("float", Some("int")) => seen.plain = Some("float"),
                (kind, Some(old)) if kind != old => seen.mixed = true,
                (kind, _) => seen.plain = Some(kind),
            }
        }
        let kinds = [
            seen.plain.is_some(),
            seen.list.is_some(),
            seen.object.is_some(),
        ];
        seen.mixed |= kinds.iter().filter(|there| **there).count() > 1;
        Ok(())
    }
}

/// `stargazers_count` as `stargazersCount`, and `HTMLUrl` as `htmlUrl`.
fn camel(key: &str) -> String {
    let mut name = String::new();
    for part in key.split(|c: char| !c.is_ascii_alphanumeric()) {
        let Some(first) = part.chars().next() else {
            continue;
        };
        if !name.is_empty() {
            name.push(first.to_ascii_uppercase());
            name.push_str(&part[1..]);
            continue;
        }
        let capitals = part.bytes().take_while(u8::is_ascii_uppercase).count();
        let small = match capitals {
            0 | 1 => capitals,
            _ if part[capitals..].starts_with(|c: char| c.is_ascii_lowercase()) => capitals - 1,
            _ => capitals,
        };
        name.push_str(&part[..small].to_ascii_lowercase());
        name.push_str(&part[small..]);
    }
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        name.insert_str(0, "field");
    }
    name.truncate(64);
    name
}

/// The line of a mapping for this key, if a mapping can name it.
fn line(name: &str, key: &str) -> Option<String> {
    let mut text = String::new();
    for c in key.chars() {
        // It would make the line read otherwise than it is.
        if matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            return None;
        }
        if matches!(c, '"' | '\\' | '{' | '}') {
            text.push('\\');
        }
        text.push(c);
    }
    let written = match key.contains(['.', '[', ']']) {
        true => format!("[\"{text}\"]"),
        false => format!("\"{text}\""),
    };
    let source = format!("json X for Y {{\n    {name}: {written}\n}}\n");
    let tree = syntax::parse_source(&source, false).ok()?;
    let S::Type(found) = &tree.first()?.kind else {
        return None;
    };
    let keys = &found.mapping.as_ref()?.keys;
    let exact = matches!(keys.as_slice(), [one] if one.path == key && one.field == name);
    exact.then_some(written)
}

/// Whether a struct may have a field of this name.
fn allowed(name: &str) -> bool {
    syntax::parse_source(&format!("struct X {{\n    {name}: string\n}}\n"), false).is_ok()
}

#[derive(Default)]
struct Writing {
    /// Each struct and mapping, the ones that others need first.
    blocks: Vec<String>,
    types: BTreeSet<String>,
    /// Places that say nothing about their type.
    open: Vec<String>,
    /// Names with a number, because two keys gave the same one.
    numbered: Vec<(String, String)>,
    /// Keys that no field can have.
    left: Vec<String>,
}

/// A type, and the mapping that its struct needs.
type Kind = (String, Option<String>);

impl Writing {
    fn title(&mut self, wanted: String, path: &str) -> String {
        let mut name = wanted.clone();
        let mut n = 1;
        while self.types.contains(&name) || self.types.contains(&format!("{name}Api")) {
            n += 1;
            name = format!("{wanted}{n}");
        }
        if n > 1 {
            self.numbered.push((path.to_owned(), name.clone()));
        }
        self.types.insert(name.clone());
        self.types.insert(format!("{name}Api"));
        name
    }

    fn kind(&mut self, seen: &Seen, title: &str, path: &str) -> Kind {
        let (kind, mapping) = if seen.mixed {
            self.open.push(path.to_owned());
            return ("any".into(), None);
        } else if let Some(item) = &seen.list {
            let (item, mapping) = self.kind(item, title, &format!("{path}[]"));
            (format!("list<{item}>"), mapping)
        } else if let Some(entries) = &seen.object {
            if seen.wide {
                self.open.push(path.to_owned());
            }
            if entries.is_empty() {
                ("map".into(), None)
            } else {
                let title = self.title(title.to_owned(), path);
                match self.object(entries, seen.objects, &title, path, false) {
                    Some(mapped) => {
                        let mapping = mapped.then(|| format!("{title}Api"));
                        (title, mapping)
                    }
                    None => ("map".into(), None),
                }
            }
        } else if let Some(kind) = seen.plain {
            (kind.to_owned(), None)
        } else {
            self.open.push(path.to_owned());
            return ("any".into(), None);
        };
        let mark = if seen.null { "?" } else { "" };
        (format!("{kind}{mark}"), mapping)
    }

    /// Writes the struct, and a mapping if a key needs one or `always`. None
    /// when no key fits a field.
    fn object(
        &mut self,
        entries: &[Entry],
        objects: usize,
        title: &str,
        path: &str,
        always: bool,
    ) -> Option<bool> {
        let mut names: Vec<Option<String>> = vec![None; entries.len()];
        let mut taken = BTreeSet::new();
        // A key that is a name already keeps it, wherever it stands.
        for own in [true, false] {
            for (entry, name) in entries.iter().zip(&mut names) {
                let mut wanted = camel(&entry.key);
                if (wanted == entry.key) != own {
                    continue;
                }
                if !allowed(&wanted) {
                    wanted.push_str("Value");
                }
                let mut free = wanted.clone();
                let mut n = 1;
                while taken.contains(&free) {
                    n += 1;
                    free = format!("{wanted}{n}");
                }
                if n > 1 {
                    self.numbered.push((below(path, &entry.key), free.clone()));
                }
                taken.insert(free.clone());
                *name = Some(free);
            }
        }
        let (mut fields, mut keys) = (String::new(), String::new());
        for (entry, name) in entries.iter().zip(names) {
            let name = name.unwrap_or_default();
            let at = below(path, &entry.key);
            let key = match name == entry.key {
                true => None,
                false => match line(&name, &entry.key) {
                    Some(key) => Some(key),
                    None => {
                        self.left.push(at);
                        continue;
                    }
                },
            };
            let mut inner = name.clone();
            inner[..1].make_ascii_uppercase();
            let (kind, mapping) = self.kind(&entry.seen, &format!("{title}{inner}"), &at);
            // Null reads as nothing sent, so one mark says both.
            let (mark, kind) = match entry.count < objects {
                true => ("?", kind.strip_suffix('?').unwrap_or(&kind)),
                false => ("", kind.as_str()),
            };
            fields.push_str(&format!("    {name}{mark}: {kind}\n"));
            let value = match (key, mapping) {
                (None, None) => continue,
                (Some(key), None) => key,
                (None, Some(mapping)) => mapping,
                (Some(key), Some(mapping)) => format!("{key} with {mapping}"),
            };
            keys.push_str(&format!("    {name}: {value}\n"));
        }
        if fields.is_empty() {
            return None;
        }
        self.blocks
            .push(format!("export struct {title} {{\n{fields}}}\n"));
        let mapped = always || !keys.is_empty();
        if mapped {
            self.blocks
                .push(format!("export json {title}Api for {title} {{\n{keys}}}\n"));
        }
        Some(mapped)
    }
}

fn below(path: &str, key: &str) -> String {
    match path {
        "" => key.to_owned(),
        _ => format!("{path}.{key}"),
    }
}

/// The text of a file inside the project, without following a link.
fn text(root: &Path, file: &str) -> Result<String> {
    let outside = || {
        refused(
            "The sample must be a file of this project",
            "Copy it into the project first. A link does not count",
        )
    };
    let here = env::current_dir().map_err(|_| outside())?;
    let mut inside = PathBuf::new();
    // Windows has a longer way to write a whole path, and a short name for a folder.
    let plain = |path: &Path| {
        let text = path.to_string_lossy();
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
    };
    let path = plain(&here.join(file));
    let real = root.canonicalize().map_err(|_| outside())?;
    let rest = path.strip_prefix(plain(root));
    let rest = rest.or_else(|_| path.strip_prefix(plain(&real)));
    for part in rest.map_err(|_| outside())?.components() {
        match part {
            Component::Normal(name) => inside.push(name),
            Component::CurDir => {}
            _ => return Err(outside()),
        }
    }
    let name = inside.to_str().ok_or_else(outside)?;
    parents(root, name, false).map_err(|_| outside())?;
    let path = root.join(&inside);
    let missing = |_| refused("Cannot read the sample", "Check the path after --sample");
    if !exists(&path).map_err(|_| outside())? {
        return Err(missing(()));
    }
    let meta = modules::regular(&path).map_err(|_| outside())?;
    if !meta.is_file() {
        return Err(outside());
    }
    let mut bytes = vec![];
    let open = fs::File::open(&path).map_err(|_| missing(()))?;
    let read = open.take(MOST + 1).read_to_end(&mut bytes);
    read.map_err(|_| missing(()))?;
    if bytes.len() as u64 > MOST {
        let help = "Keep a few items of the answer. They only have to show each key";
        return Err(refused("The sample is larger than 1 MiB", help));
    }
    String::from_utf8(bytes).map_err(|_| refused("The sample is no UTF-8 text", "Save it as UTF-8"))
}

fn listed(paths: &[String]) -> String {
    let mut text = paths[..paths.len().min(SHOWN)].join(", ");
    if paths.len() > SHOWN {
        text.push_str(&format!(" and {} more", paths.len() - SHOWN));
    }
    text
}

/// What a sample becomes.
pub(super) struct Written {
    pub source: String,
    pub notes: Vec<String>,
    /// The same for a program, as paths and names.
    pub found: Value,
}

pub(super) fn written(root: &Path, title: &str, file: &str) -> Result<Written> {
    let text = text(root, file)?;
    let text = text.trim_start_matches('\u{feff}');
    let mut reading = Reading {
        parser: Parser::new(text),
        text,
        fields: 0,
    };
    let mut seen = Seen::default();
    reading.value(&mut seen, 1)?;
    reading.parser.space();
    if reading.parser.at() != text.len() {
        return Err(reading.wrong("Something follows the JSON"));
    }
    // The limits of `parseJson` hold too, for the number of items for example.
    if codec::parse(text).is_none() {
        let help = "parseJson takes 10000 items in one list and 100000 values";
        return Err(refused("The sample holds more than KScript reads", help));
    }
    let (list, top) = match &seen.list {
        Some(item) if !seen.mixed => (true, &**item),
        _ => (false, &seen),
    };
    let entries = top.object.as_ref().filter(|all| !all.is_empty());
    let Some(entries) = entries.filter(|_| !top.mixed && !top.null) else {
        let help = "A sample is one object with keys, or a list of such objects";
        return Err(refused("The sample shows no object", help));
    };
    let mut writing = Writing::default();
    let start = if list { "[]" } else { "" };
    let title = writing.title(title.to_owned(), start);
    let fits = writing.object(entries, top.objects, &title, start, true);
    if fits.is_none() {
        let help = "Rename the keys in the sample, or write the struct yourself";
        return Err(refused("No key of the sample fits a field", help));
    }
    let read = match list {
        true => format!("parseJson([{title}Api])"),
        false => format!("parseJson({title}Api)"),
    };
    let mut notes = vec![];
    if !writing.open.is_empty() {
        notes.push(format!(
            "The sample does not say what these hold, so they are any or a map: {}",
            listed(&writing.open)
        ));
    }
    if !writing.numbered.is_empty() {
        let names: Vec<_> = writing
            .numbered
            .iter()
            .map(|(path, name)| format!("{path} is {name}"))
            .collect();
        notes.push(format!("Two keys gave one name: {}", listed(&names)));
    }
    if !writing.left.is_empty() {
        notes.push(format!(
            "No field can have these keys, so they are left out: {}",
            listed(&writing.left)
        ));
    }
    notes.push(format!("Read it with text->{read}"));
    Ok(Written {
        source: writing.blocks.join("\n"),
        notes,
        found: json!({
            "read":read,"any":writing.open,"leftOut":writing.left,
            "numbered":writing.numbered.iter().map(|(_, name)| name).collect::<Vec<_>>()
        }),
    })
}
