//! What `kscript check` warns about, at the levels that `check` in kscript.json
//! sets. Only warnings pass here, so no setting lowers a compile error.
use crate::{
    Result,
    json::json,
    modules::{self, Module},
};
#[cfg(feature = "lsp")]
use crate::{
    maps::{BTreeMap, BTreeSet},
    naming,
    syntax::{E, Expr},
};
use serde_json::Value;

#[cfg(feature = "lsp")]
#[path = "lint/banned.rs"]
mod banned;
#[cfg(feature = "lsp")]
#[path = "lint/lookalike.rs"]
mod lookalike;
#[cfg(feature = "lsp")]
#[path = "lint/mask.rs"]
mod mask;
#[cfg(feature = "lsp")]
#[path = "lint/missing_key.rs"]
mod missing_key;
#[cfg(feature = "lsp")]
#[path = "lint/uncaught.rs"]
mod uncaught;
#[cfg(feature = "lsp")]
#[path = "lint/unused.rs"]
mod unused;

/// Every warning, and whether it guards permissions or secrets. A project
/// cannot switch that one off, only the line that has it can.
pub(crate) const RULES: &[(&str, bool)] = &[
    ("KS_ALLOW", false),
    ("KS_BAD_BLOCK", false),
    ("KS_BAD_CSV", false),
    ("KS_BAD_JSON", false),
    ("KS_BAD_YAML", false),
    ("KS_BANNED", false),
    ("KS_CATCH", false),
    ("KS_CATCH_UNKNOWN", false),
    ("KS_COMMENT_DIVIDE", false),
    ("KS_DEAD_CODE", false),
    ("KS_DEPRECATED", false),
    ("KS_DOC", false),
    ("KS_DROPPED", false),
    ("KS_ELSE_RETURN", false),
    ("KS_ERROR_NAME", false),
    ("KS_EXPERIMENTAL", false),
    ("KS_KEPT_OLD", false),
    ("KS_KEY", false),
    ("KS_MASK", false),
    ("KS_MINUS", false),
    ("KS_NAMING", false),
    ("KS_NOT_CALLED", false),
    ("KS_PLAIN_BRACES", false),
    ("KS_RETURN", false),
    ("KS_RETURN_TYPE", false),
    ("KS_SKIPPED", true),
    ("KS_THROWS", false),
    ("KS_TYPE_LOST", false),
    ("KS_UNCAUGHT", false),
    ("KS_UNUSED", false),
];

const RECOMMENDED: &str = "recommended";
const STRICT: &str = "strict";
/// What only the strict standard warns about.
const STRICT_ONLY: [&str; 2] = ["KS_ELSE_RETURN", "KS_UNCAUGHT"];

/// Whether this is a `check` of kscript.json. `package` tells which names a
/// standard of a package can have.
pub(crate) fn valid(check: &Value, package: fn(&str) -> bool) -> bool {
    let entry = |(key, value): (&String, &Value)| {
        if key == "ban" {
            return bans(value, package);
        }
        let Some(value) = value.as_str() else {
            return false;
        };
        if key == "standard" {
            return matches!(value, RECOMMENDED | STRICT) || package(value);
        }
        RULES.iter().any(|&(code, guards)| {
            code == key && (matches!(value, "warning" | "error") || value == "off" && !guards)
        })
    };
    check.as_object().is_some_and(|all| all.iter().all(entry))
}

/// Whether this is `check.ban`: each import, as `owner/name`, or function of
/// one, as `owner/name.function`, with why.
fn bans(value: &Value, package: fn(&str) -> bool) -> bool {
    let entry = |(target, why): (&String, &Value)| {
        let (path, function) = match target.split_once('.') {
            Some((path, function)) => (path, Some(function)),
            None => (&**target, None),
        };
        let named = |name: &str| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        };
        package(path)
            && function.is_none_or(named)
            && why
                .as_str()
                .is_some_and(|why| !why.trim().is_empty() && why.len() <= 200)
    };
    value
        .as_object()
        .is_some_and(|all| all.len() <= 64 && all.iter().all(entry))
}

/// The levels that hold for one project.
struct Levels {
    /// `recommended`, `strict` or the package that the standard comes from.
    named: String,
    strict: bool,
    package: Value,
    own: Value,
}

impl Levels {
    fn of(entry: &Module) -> Result<Self> {
        let own = entry.check_settings().cloned().unwrap_or(Value::Null);
        let named = own["standard"].as_str().unwrap_or(RECOMMENDED).to_owned();
        let package = match &*named {
            RECOMMENDED | STRICT => Value::Null,
            name => modules::standard(&entry.project.root, name)?,
        };
        let base = match &*named {
            RECOMMENDED | STRICT => &named,
            _ => package["standard"].as_str().unwrap_or(RECOMMENDED),
        };
        Ok(Self {
            strict: base == STRICT,
            named,
            package,
            own,
        })
    }

    /// The level of a rule and who says it.
    fn level<'a>(&'a self, code: &str) -> (&'a str, &'a str) {
        if let Some(level) = self.own[code].as_str() {
            return (level, "kscript.json");
        }
        // A standard does not switch off what the project itself bans.
        let banned = |level: &&str| !(code == "KS_BANNED" && *level == "off");
        let level = self.package[code]
            .as_str()
            .filter(banned)
            .unwrap_or(match code {
                code if !self.strict && STRICT_ONLY.contains(&code) => "off",
                "KS_EXPERIMENTAL" => "information",
                _ => "warning",
            });
        (level, &self.named)
    }
}

/// `check --print-config`.
pub(crate) fn config(entry: &Module) -> Result<Value> {
    let levels = Levels::of(entry)?;
    // Inserted one by one: `collect` brings a sort of its own.
    let mut rules = serde_json::Map::new();
    for &(code, _) in RULES {
        let (level, from) = levels.level(code);
        rules.insert(code.to_owned(), json!({"level": level, "from": from}));
    }
    let mut config = json!({"standard": levels.named, "rules": rules});
    for check in [&levels.package, &levels.own] {
        for (target, why) in check["ban"].as_object().into_iter().flatten() {
            if config["ban"][target].is_null() || check == &levels.package {
                config["ban"][target] = why.clone();
            }
        }
    }
    Ok(config)
}

/// Whether kscript.json asks for a warning to fail the check, which only the
/// developer build can tell. A standard of a package may do so too.
#[cfg(not(feature = "lsp"))]
pub(crate) fn asks_to_fail(entry: &Module) -> bool {
    entry.check_settings().is_some_and(|own| {
        own.as_object().is_some_and(|own| {
            own.iter().any(|(key, value)| match key.as_str() {
                "standard" => !matches!(value.as_str(), Some(RECOMMENDED | STRICT)),
                _ => value == "error",
            })
        })
    })
}

/// The warnings of the production command: what a response leaves out, and a
/// method that callers without its type do not get. Both are about what a
/// request does, so only a comment on the line takes one away.
#[cfg(not(feature = "lsp"))]
pub(crate) fn guarding(graph: &[Module], notes: &[Value]) -> Vec<Value> {
    let mut found: Vec<_> = notes
        .iter()
        .filter(|note| {
            matches!(
                note["code"].as_str(),
                Some("KS_SKIPPED" | "KS_BUILT_IN_NAME")
            )
        })
        .cloned()
        .collect();
    found.retain(|note| {
        let at = note["start"].as_u64().unwrap_or_default() as usize;
        let file = note["file"].as_str().unwrap_or_default();
        let Some(module) = graph.iter().find(|m| m.path.to_string_lossy() == file) else {
            return true;
        };
        let starts = starts(&module.source);
        let line = line_of(&starts, at);
        !allows(&module.source, &starts)
            .iter()
            .any(|allow| allow.line == line && note["code"] == allow.code)
    });
    found
}

/// Every warning of the file that was checked. `notes` are the compiler's.
#[cfg(feature = "lsp")]
pub(crate) fn warnings(graph: &[Module], notes: &[Value]) -> Result<Vec<Value>> {
    let Some(entry) = graph.first() else {
        return Ok(vec![]);
    };
    let levels = Levels::of(entry)?;
    let mut found = naming::warnings(graph);
    found.extend(
        notes
            .iter()
            .filter(|note| !read_later(graph, note))
            .cloned(),
    );
    found.extend(crate::doc::warnings(graph));
    found.extend(banned::warnings(graph, &levels));
    found.extend(unused::warnings(graph));
    found.extend(lookalike::warnings(graph));
    // Its search covers every function, so it is not made for a rule that is off.
    if levels.level("KS_UNCAUGHT").0 != "off" {
        found.extend(uncaught::warnings(graph));
    }
    found.extend(mask::warnings(graph));
    found.extend(missing_key::warnings(graph));
    let file = entry.path.to_string_lossy();
    for warning in &mut found {
        if warning.get("file").is_none() {
            warning["file"] = json!(file);
        }
    }
    let mut found = allowed(graph, &levels, found);
    found.retain_mut(|warning| {
        let Some(code) = warning["code"].as_str() else {
            return true;
        };
        match levels.level(code).0 {
            "off" => return false,
            "information" => {}
            level => warning["severity"] = json!(level),
        }
        true
    });
    Ok(found)
}

#[cfg(feature = "lsp")]
/// Whether the field that a `KS_KEPT_OLD` note names is read after all, or the
/// whole value goes somewhere.
fn read_later(graph: &[Module], note: &Value) -> bool {
    let (Some(binding), Some(field)) = (note["binding"].as_str(), note["field"].as_str()) else {
        return false;
    };
    let file = note["file"].as_str().unwrap_or_default();
    let Some(module) = graph.iter().find(|m| m.path.to_string_lossy() == file) else {
        return true;
    };
    let named = |e: &Expr| matches!(&e.kind, E::Name(name) if name == binding);
    let (mut uses, mut fields, mut read) = (0, 0, false);
    naming::visit(&module.stmts, &mut |item| {
        if let naming::Item::Expr(e) = item {
            uses += usize::from(named(e));
            if let E::Property(base, name, ..) = &e.kind
                && named(base)
            {
                fields += 1;
                read |= name == field;
            }
        }
    });
    // A use that is not of a field hands the whole value on.
    read || uses > fields
}

/// One code of a `// kscript: allow` comment.
#[cfg_attr(not(feature = "lsp"), allow(dead_code))] // Only the developer build warns of an unused one.
struct Allow<'a> {
    /// The line that it is about, counted from zero.
    line: usize,
    code: &'a str,
    at: usize,
}

/// Where each line after the first one starts.
fn starts(source: &str) -> Vec<usize> {
    source.match_indices('\n').map(|(at, _)| at + 1).collect()
}

/// The line of a place, counted from zero.
fn line_of(starts: &[usize], at: usize) -> usize {
    starts.partition_point(|&from| from <= at)
}

/// The comments that allow a warning on the next line of code, in the order of
/// those lines.
fn allows<'a>(source: &'a str, starts: &[usize]) -> Vec<Allow<'a>> {
    let mut found = vec![];
    if !source.contains("kscript: allow") {
        return found;
    }
    for (start, token) in crate::syntax::editor_tokens(source) {
        let Some(codes) = token
            .strip_prefix("//")
            .and_then(|text| text.trim_start().strip_prefix("kscript: allow"))
        else {
            continue;
        };
        let comment = line_of(starts, start);
        let mut below = (comment + 1..).zip(starts.iter().skip(comment));
        let Some((line, _)) = below.find(|&(_, &from)| {
            let text = source[from..].split('\n').next().unwrap_or_default().trim();
            !text.is_empty() && !text.starts_with("//")
        }) else {
            continue;
        };
        for word in codes
            .split([' ', ',', '\t'])
            .filter(|word| !word.is_empty())
        {
            // What follows the codes says why.
            if !word.starts_with("KS") {
                break;
            }
            let at = start + (word.as_ptr() as usize - token.as_ptr() as usize);
            found.push(Allow {
                line,
                code: word,
                at,
            });
        }
    }
    found
}

#[cfg(feature = "lsp")]
/// Takes out what a comment allows, and warns about a comment that nothing
/// needs.
fn allowed(graph: &[Module], levels: &Levels, mut found: Vec<Value>) -> Vec<Value> {
    let mut used = BTreeSet::new();
    // Each file is read through once, however many warnings it has.
    let mut files: BTreeMap<String, (Vec<usize>, Vec<Allow<'_>>)> = BTreeMap::new();
    found.retain(|warning| {
        let (Some(file), Some(start)) = (warning["file"].as_str(), warning["start"].as_u64())
        else {
            return true;
        };
        let Some(module) = graph.iter().find(|m| m.path.to_string_lossy() == file) else {
            return true;
        };
        let (starts, list) = files.entry(file.to_owned()).or_insert_with(|| {
            let starts = starts(&module.source);
            let list = allows(&module.source, &starts);
            (starts, list)
        });
        if list.is_empty() {
            return true;
        }
        let line = line_of(starts, start as usize);
        let first = list.partition_point(|allow| allow.line < line);
        let mut kept = true;
        for allow in list[first..].iter().take_while(|allow| allow.line == line) {
            if warning["code"] == allow.code {
                used.insert((file.to_owned(), allow.at));
                kept = false;
            }
        }
        kept
    });
    let Some(entry) = graph.first() else {
        return found;
    };
    let file = entry.path.to_string_lossy().into_owned();
    for allow in allows(&entry.source, &starts(&entry.source)) {
        // A build without the editor does not look for these.
        let unseen = !cfg!(feature = "lsp")
            && matches!(
                allow.code,
                "KS_DEPRECATED" | "KS_EXPERIMENTAL" | "KS_THROWS"
            );
        // Another standard can want the comment of a rule that is off here.
        let off =
            RULES.iter().any(|rule| rule.0 == allow.code) && levels.level(allow.code).0 == "off";
        if unseen || off || used.contains(&(file.clone(), allow.at)) {
            continue;
        }
        found.push(json!({
            "code":"KS_ALLOW","severity":"warning",
            "message":["Nothing here needs allow ", allow.code].concat(),
            "start":allow.at,"end":allow.at + allow.code.len(),"file":file
        }));
    }
    found
}
