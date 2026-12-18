//! Named environment values in a command plan.
//!
//! A plan is pure: it holds only the markers `${env:NAME}`, `${file:NAME}`,
//! `${host:NAME}` and `${folder:NAME}`.
//! `kscript deploy --exec` replaces them just before the process starts, and
//! only for names the caller granted with `--pass-env`. `env` puts the value
//! into one argument or into the JSON input. `file` writes it to a private
//! file and puts that file's path there, for a key that a program reads from
//! disk. `host` and `folder` are `env` with a checked shape, for a value that a
//! program parses itself: a DNS name or IPv4 address, and an absolute folder.
//! A missing value stops the command before it starts. Values never
//! reach plan output, errors or the child's environment.
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_VALUE: usize = 16 * 1024;
const MAX_NAMES: usize = 16;
const MAX_EXPANDED: usize = 1 << 20;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Kind {
    Env,
    File,
    Host,
    Folder,
}

fn name_ok(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= 64
        && bytes.next().is_some_and(|b| b.is_ascii_uppercase())
        && bytes.all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// Every marker in `text`, in order, as (start, end, kind, name). A marker
/// that starts like one and is malformed is an error, never literal text.
fn scan(text: &str) -> Option<Vec<(usize, usize, Kind, &str)>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(i) = text[at..].find("${") {
        let start = at + i;
        let rest = &text[start + 2..];
        let (kind, tail) = if let Some(t) = rest.strip_prefix("env:") {
            (Kind::Env, t)
        } else if let Some(t) = rest.strip_prefix("file:") {
            (Kind::File, t)
        } else if let Some(t) = rest.strip_prefix("host:") {
            (Kind::Host, t)
        } else if let Some(t) = rest.strip_prefix("folder:") {
            (Kind::Folder, t)
        } else {
            at = start + 2;
            continue;
        };
        let end = tail.find('}')?;
        let name = &tail[..end];
        if !name_ok(name) {
            return None;
        }
        let stop = text.len() - tail.len() + end + 1;
        found.push((start, stop, kind, name));
        at = stop;
    }
    Some(found)
}

/// The names a request refers to, or None when a marker is malformed or the
/// request uses too many.
pub(crate) fn names(request: &Value) -> Option<BTreeMap<String, BTreeSet<Kind>>> {
    let mut out: BTreeMap<String, BTreeSet<Kind>> = BTreeMap::new();
    let mut texts: Vec<&str> = request["args"]
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<_>>()?;
    texts.push(request["input"].as_str()?);
    texts.extend(required_templates(request)?);
    for text in texts {
        for (_, _, kind, name) in scan(text)? {
            out.entry(name.to_owned()).or_default().insert(kind);
        }
    }
    (out.len() <= MAX_NAMES).then_some(out)
}

/// The plan's optional `files` list, or None when it is not a list of strings.
fn required_templates(request: &Value) -> Option<Vec<&str>> {
    match &request["files"] {
        Value::Null => Some(Vec::new()),
        files => files.as_array()?.iter().map(Value::as_str).collect(),
    }
}

/// Checks that each of the plan's `files` is a regular file with content, not a
/// link or a folder, before the program starts. A program that deletes, such as
/// an upload, can then refuse an incomplete build.
pub(crate) fn required_files(
    request: &Value,
    lookup: impl Fn(&str) -> Option<OsString>,
) -> Result<(), &'static str> {
    for template in required_templates(request).ok_or("KS_GRANT")? {
        let mut path = String::new();
        let mut at = 0;
        for (start, stop, kind, name) in scan(template).ok_or("KS_GRANT")? {
            // A private file has no place in a path to check.
            if kind == Kind::File {
                return Err("KS_GRANT");
            }
            let value = lookup(name)
                .filter(|v| !v.is_empty())
                .ok_or("KS_ENV_MISSING")?
                .into_string()
                .map_err(|_| "KS_GRANT")?;
            if !value_ok(&value, kind) {
                return Err("KS_GRANT");
            }
            path.push_str(&template[at..start]);
            path.push_str(&value);
            at = stop;
        }
        path.push_str(&template[at..]);
        if !Path::new(&path).is_absolute() {
            return Err("KS_GRANT");
        }
        let meta = fs::symlink_metadata(&path).map_err(|_| "KS_IO")?;
        if !meta.is_file() || meta.len() == 0 {
            return Err("KS_IO");
        }
    }
    Ok(())
}

/// True when the plan's `values` list names exactly the names it uses, once.
pub(crate) fn declares(request: &Value) -> bool {
    let Some(used) = names(request) else {
        return false;
    };
    let listed: Vec<&str> = request["values"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let set: BTreeSet<&str> = listed.iter().copied().collect();
    request["values"].as_array().map_or(0, Vec::len) == listed.len()
        && set.len() == listed.len()
        && set == used.keys().map(String::as_str).collect::<BTreeSet<_>>()
}

/// Private files holding `file:` values. Removed when dropped.
pub(crate) struct Files {
    dir: Option<PathBuf>,
    paths: BTreeMap<String, PathBuf>,
}

impl Files {
    pub(crate) fn none() -> Self {
        Self {
            dir: None,
            paths: BTreeMap::new(),
        }
    }

    fn write(&mut self, name: &str, value: &str) -> Result<(), &'static str> {
        use std::io::Write;
        let dir = match &self.dir {
            Some(dir) => dir.clone(),
            None => {
                let dir = private_dir()?;
                self.dir = Some(dir.clone());
                dir
            }
        };
        let path = dir.join(name.to_ascii_lowercase());
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&path).map_err(|_| "KS_IO")?;
        let mut data = value.to_owned();
        if !data.ends_with('\n') {
            data.push('\n');
        }
        file.write_all(data.as_bytes()).map_err(|_| "KS_IO")?;
        self.paths.insert(name.to_owned(), path);
        Ok(())
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        if let Some(dir) = &self.dir {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// Removes private folders that an earlier kscript left behind when it was
/// killed (a signal or an abort skips Drop). Only our own naming pattern, only
/// folders older than ten minutes, and never through a link.
fn sweep() {
    use std::time::{Duration, SystemTime};
    let Ok(entries) = fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let mut parts = name.splitn(3, '-');
        let ours = parts.next() == Some("kscript")
            && parts
                .next()
                .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            && parts
                .next()
                .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_hexdigit()));
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        let old = meta
            .modified()
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age > Duration::from_secs(600));
        if ours && old && meta.is_dir() && !meta.file_type().is_symlink() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn private_dir() -> Result<PathBuf, &'static str> {
    use std::time::{SystemTime, UNIX_EPOCH};
    sweep();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kscript-{}-{nanos:x}", std::process::id()));
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        let mut builder = builder;
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
    };
    builder.create(&dir).map_err(|_| "KS_IO")?;
    Ok(dir)
}

fn value_ok(value: &str, kind: Kind) -> bool {
    let shaped = match kind {
        Kind::File => true,
        Kind::Env => !value.contains(['\n', '\r']),
        // No ':', '/', '@' or space: nothing a program could split or run.
        Kind::Host => {
            value.len() <= 253
                && value.starts_with(|c: char| c.is_ascii_alphanumeric())
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        }
        Kind::Folder => value.strip_prefix('/').is_some_and(|rest| {
            !value.chars().any(char::is_control)
                && rest.split('/').all(|part| !matches!(part, "" | "." | ".."))
        }),
    };
    !value.is_empty() && value.len() <= MAX_VALUE && !value.contains('\0') && shaped
}

/// The expanded arguments and input. `lookup` returns a variable's value.
/// The error is a diagnostic code: KS_ENV_MISSING for an absent or empty
/// value, KS_GRANT for anything else.
pub(crate) fn expand(
    request: &Value,
    lookup: impl Fn(&str) -> Option<OsString>,
) -> Result<(Vec<String>, String, Files), &'static str> {
    let used = names(request).ok_or("KS_GRANT")?;
    let mut values = BTreeMap::new();
    for name in used.keys() {
        let value = lookup(name)
            .filter(|v| !v.is_empty())
            .ok_or("KS_ENV_MISSING")?
            .into_string()
            .map_err(|_| "KS_GRANT")?;
        for kind in &used[name] {
            if !value_ok(&value, *kind) {
                return Err("KS_GRANT");
            }
        }
        values.insert(name.clone(), value);
    }
    let mut files = Files::none();
    for (name, kinds) in &used {
        if kinds.contains(&Kind::File) {
            files.write(name, &values[name])?;
        }
    }
    let substitute = |text: &str, json: bool| -> Result<String, &'static str> {
        let mut out = String::new();
        let mut at = 0;
        for (start, stop, kind, name) in scan(text).ok_or("KS_GRANT")? {
            out.push_str(&text[at..start]);
            let piece = match kind {
                Kind::Env | Kind::Host | Kind::Folder => values[name].clone(),
                Kind::File => files.paths[name].to_str().ok_or("KS_GRANT")?.to_owned(),
            };
            if json {
                let quoted = serde_json::to_string(&piece).map_err(|_| "KS_GRANT")?;
                out.push_str(&quoted[1..quoted.len() - 1]);
            } else {
                out.push_str(&piece);
            }
            if out.len() > MAX_EXPANDED {
                return Err("KS_GRANT");
            }
            at = stop;
        }
        out.push_str(&text[at..]);
        if out.len() > MAX_EXPANDED {
            return Err("KS_GRANT");
        }
        Ok(out)
    };
    let mut args = Vec::new();
    for item in request["args"].as_array().ok_or("KS_GRANT")? {
        let template = item.as_str().ok_or("KS_GRANT")?;
        let text = substitute(template, false)?;
        // A value must never turn into an option.
        if text.starts_with('-') && !template.starts_with('-') {
            return Err("KS_GRANT");
        }
        args.push(text);
    }
    let template = request["input"].as_str().ok_or("KS_GRANT")?;
    if !scan(template).ok_or("KS_GRANT")?.is_empty() {
        serde_json::from_str::<Value>(template).map_err(|_| "KS_GRANT")?;
    }
    let input = substitute(template, true)?;
    Ok((args, input, files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lookup(name: &str) -> Option<OsString> {
        match name {
            "HOST" => Some("stage.example.org".into()),
            "KEY" => Some("-----KEY-----".into()),
            "EVIL" => Some("-oProxyCommand=x".into()),
            "QUOTE" => Some("a\"b\\c".into()),
            "MULTI" => Some("a\nb".into()),
            _ => None,
        }
    }

    #[test]
    fn markers_expand_and_files_are_private_and_removed() {
        let request = json!({"args":["-i","${file:KEY}","--","${env:HOST}"],"input":"{\"h\":\"${env:HOST}\"}"});
        let path;
        {
            let (args, input, files) = expand(&request, lookup).unwrap();
            assert_eq!(args[3], "stage.example.org");
            assert_eq!(input, "{\"h\":\"stage.example.org\"}");
            path = PathBuf::from(&args[1]);
            assert_eq!(fs::read_to_string(&path).unwrap(), "-----KEY-----\n");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                    0o600
                );
                assert_eq!(
                    fs::metadata(path.parent().unwrap())
                        .unwrap()
                        .permissions()
                        .mode()
                        & 0o777,
                    0o700
                );
            }
            drop(files);
        }
        assert!(!path.exists());
    }

    #[test]
    fn a_value_is_escaped_in_json_and_never_becomes_an_option() {
        let request = json!({"args":[],"input":"{\"q\":\"${env:QUOTE}\"}"});
        let (_, input, _) = expand(&request, lookup).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&input).unwrap()["q"],
            "a\"b\\c"
        );
        let request = json!({"args":["${env:EVIL}"],"input":""});
        assert_eq!(expand(&request, lookup).err(), Some("KS_GRANT"));
        let request = json!({"args":["${env:MULTI}"],"input":""});
        assert_eq!(expand(&request, lookup).err(), Some("KS_GRANT"));
    }

    #[test]
    fn a_plan_must_declare_exactly_the_names_it_uses() {
        let args = json!(["${env:HOST}", "${file:KEY}"]);
        for (values, ok) in [
            (json!(["HOST", "KEY"]), true),
            (json!(["KEY", "HOST"]), true),
            (json!(["HOST"]), false),
            (json!(["HOST", "KEY", "EXTRA"]), false),
            (json!(["HOST", "HOST", "KEY"]), false),
            (json!([1, "HOST", "KEY"]), false),
            (json!(null), false),
        ] {
            let request = json!({"args":args,"input":"","values":values});
            assert_eq!(declares(&request), ok, "{request}");
        }
        assert!(declares(&json!({"args":["x"],"input":"","values":[]})));
    }

    #[test]
    fn expansion_is_capped() {
        let many = "${env:HOST}".repeat(100_000);
        let request = json!({"args":[many],"input":""});
        assert_eq!(expand(&request, lookup).err(), Some("KS_GRANT"));
    }

    #[test]
    fn host_and_dir_values_are_checked_before_they_reach_an_argument() {
        for (marker, value, ok) in [
            ("host", "stage-1.example.org", true),
            ("host", "10.0.0.1", true),
            ("host", "h:;touch x;#", false),
            ("host", "h/path", false),
            ("host", "user@h", false),
            ("host", "2001:db8::1", false),
            ("host", "a b", false),
            ("host", ".example", false),
            ("folder", "/home/runner/work/site", true),
            ("folder", "/tmp/a b", true),
            ("folder", "/", false),
            ("folder", "..", false),
            ("folder", "relative/path", false),
            ("folder", "/a/../b", false),
            ("folder", "/a/./b", false),
            ("folder", "/a//b", false),
            ("folder", "/a/", false),
            ("folder", "/a\nb", false),
            ("folder", "C:\\site", false),
        ] {
            let request = json!({"args":[format!("x@${{{marker}:VALUE}}:/srv")],"input":""});
            let result = expand(&request, |_| Some(value.into()));
            assert_eq!(result.is_ok(), ok, "{marker} {value:?}");
        }
    }

    // `${folder:}` takes `/` paths only.
    #[cfg(unix)]
    #[test]
    fn required_files_must_be_regular_and_not_empty() {
        let root = std::env::temp_dir().join(format!("ks-required-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let _guard = Files {
            dir: Some(root.clone()),
            paths: BTreeMap::new(),
        };
        fs::write(root.join("index.html"), "x").unwrap();
        fs::write(root.join("empty"), "").unwrap();
        fs::create_dir(root.join("folder")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("index.html"), root.join("link")).unwrap();
        let at = root.to_str().unwrap().to_owned();
        let check = |files: Value| {
            let request = json!({"args":[],"input":"","files":files});
            required_files(&request, |_| Some(at.clone().into()))
        };
        assert_eq!(check(json!(null)), Ok(()));
        assert_eq!(check(json!(["${folder:ROOT}/index.html"])), Ok(()));
        for name in ["absent", "empty", "folder", "link"] {
            let files = json!([
                "${folder:ROOT}/index.html",
                format!("${{folder:ROOT}}/{name}")
            ]);
            assert_eq!(check(files), Err("KS_IO"), "{name}");
        }
        for files in [
            json!("x"),
            json!([1]),
            json!(["relative"]),
            json!(["${file:ROOT}"]),
        ] {
            assert_eq!(check(files.clone()), Err("KS_GRANT"), "{files}");
        }
        // A name used only by a required file is still part of the grant.
        let request = json!({"args":[],"input":"","files":["${folder:ROOT}/a"],"values":[]});
        assert!(!declares(&request));
    }

    #[test]
    fn missing_and_malformed_fail_closed() {
        for (args, input, code) in [
            (json!(["${env:ABSENT}"]), "", "KS_ENV_MISSING"),
            (json!(["${env:lower}"]), "", "KS_GRANT"),
            (json!(["${env:HOST"]), "", "KS_GRANT"),
            (json!([]), "not json ${env:HOST}", "KS_GRANT"),
        ] {
            let request = json!({"args":args,"input":input});
            assert_eq!(expand(&request, lookup).err(), Some(code), "{request}");
        }
        assert!(
            names(&json!({"args":["${SECRET:?required}","$HOME"],"input":""}))
                .unwrap()
                .is_empty()
        );
    }
}
