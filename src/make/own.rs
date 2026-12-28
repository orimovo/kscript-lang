//! Kinds of file that a project adds: `_templates/report.kscript` makes
//! `kscript make report NAME`. Its first line says where the file goes, and
//! each `{{word}}` is a name or a flag of the command. Nothing in it runs.
use super::words::{bad_word, refused};
use super::*;

const MARK: &str = "// make:";

fn template(root: &Path, kind: &str) -> Result<Option<String>> {
    let word = kind.len() <= 32
        && kind.starts_with(|c: char| c.is_ascii_lowercase())
        && kind.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
    if !word {
        return Ok(None);
    }
    custom(root, kind)
}

/// Where the template says its files go.
fn pattern(text: &str) -> Option<(&str, &str)> {
    let (first, body) = text.split_once('\n')?;
    Some((first.strip_prefix(MARK)?.trim(), body))
}

/// A path below the project, written with `{{file}}` for the name.
fn inside(path: &str) -> bool {
    let plain = |part: &str| {
        let part = part.replace("{{file}}", "x");
        !part.is_empty()
            && !part.starts_with('.')
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    path.len() <= 200
        && path.split('/').all(plain)
        && (path.ends_with(".kscript") || path.ends_with(".md"))
}

/// The kinds of this project, with where each writes.
pub(super) fn listed(root: &Path) -> Vec<(String, String)> {
    let entries = fs::read_dir(root.join("_templates")).into_iter().flatten();
    let mut found: Vec<_> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter_map(|name| {
            let kind = name.strip_suffix(".kscript")?.to_owned();
            if TEMPLATES.iter().any(|t| t.0 == kind) {
                return None;
            }
            let text = template(root, &kind).ok().flatten()?;
            let path = pattern(&text).filter(|(path, _)| inside(path))?.0;
            Some((kind, path.to_owned()))
        })
        .collect();
    found.sort();
    found
}

/// `None` when the project has no template of this name.
pub(super) fn run(root: &Path, kind: &str, args: &[String]) -> Result<Option<Value>> {
    let Some(text) = template(root, kind)? else {
        return Ok(None);
    };
    let help = format!("Begin it with a line such as {MARK} reports/{{{{file}}}}.kscript");
    let (path, body) = pattern(&text)
        .filter(|(path, _)| inside(path))
        .ok_or_else(|| refused("The template does not say where its files go", &help))?;
    let (mut name, mut dry, mut force) = (None, false, false);
    let mut words = BTreeMap::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dry-run" => dry = true,
            "--force" => force = true,
            flag if flag.starts_with("--") => {
                let value = args.next().filter(|v| !v.chars().any(char::is_control));
                let help = "Write a value after each flag of your own";
                let value = value.ok_or_else(|| bad_word(flag, "No value", help))?;
                words.insert(flag[2..].to_owned(), value.clone());
            }
            word if name.is_none() => name = Some(word.to_owned()),
            word => {
                let help = "Write one name, and --word value for each placeholder";
                return Err(bad_word(word, "This word is not used", help));
            }
        }
    }
    let example = format!("Example: kscript make {kind} Monthly");
    let name = name.ok_or_else(|| refused("Write a name after the type", &example))?;
    let (title, camel, file) = names(&name)?;
    let fill = |text: &str| {
        let mut text = text
            .replace("{{Name}}", &title)
            .replace("{{name}}", &camel)
            .replace("{{file}}", leaf(&file));
        for (word, value) in &words {
            text = text.replace(&format!("{{{{{word}}}}}"), value);
        }
        text
    };
    // A word that no flag fills stays in the file, so the person is told.
    let mut open: Vec<_> = body
        .split("{{")
        .skip(1)
        .filter_map(|rest| rest.split_once("}}"))
        .map(|(word, _)| word)
        .filter(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_alphabetic()))
        .filter(|w| !matches!(*w, "Name" | "name" | "file") && !words.contains_key(*w))
        .collect();
    open.sort_unstable();
    open.dedup();
    if let Some(word) = open.first() {
        let help = format!("Add --{word} VALUE");
        return Err(bad_word(word, "The template needs a value", &help));
    }
    let target = path.replace("{{file}}", &file);
    let files = BTreeMap::from([(target.clone(), fill(body))]);
    parents(root, &target, false)?;
    if exists(&root.join(&target))? && !(force && modules::regular(&root.join(&target))?.is_file())
    {
        return Err(conflict());
    }
    if !dry {
        write_over(root, &files, force)?;
    }
    let mut result = json!({"directory":root,"files":[target],"dryRun":dry});
    if dry {
        result["preview"] = json!(files);
    }
    Ok(Some(result))
}
