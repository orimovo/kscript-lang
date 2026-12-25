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
//! `part` is one path component or image tag. A missing value stops the command
//! before it starts. Values never reach plan output, errors or the child's
//! environment.
//!
//! Two markers name something the run itself makes, so they need no grant:
//! `${temp:NAME}` is an empty private folder that the steps of one plan share
//! and that is removed at the end, and `${digest:NAME}` is the SHA-256 digest an
//! earlier step printed.
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_VALUE: usize = 16 * 1024;
pub(crate) const MAX_NAMES: usize = 16;
const MAX_EXPANDED: usize = 1 << 20;
/// Longer than one step can take: each step marks the folder as in use.
const STALE_SECONDS: u64 = 1200;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Kind {
    Env,
    File,
    Host,
    Folder,
    Part,
    Temp,
    Digest,
}

impl Kind {
    const PREFIXES: [(&'static str, Kind); 7] = [
        ("env:", Kind::Env),
        ("file:", Kind::File),
        ("host:", Kind::Host),
        ("folder:", Kind::Folder),
        ("part:", Kind::Part),
        ("temp:", Kind::Temp),
        ("digest:", Kind::Digest),
    ];

    /// Made by the run, not read from the caller's environment.
    fn internal(self) -> bool {
        matches!(self, Kind::Temp | Kind::Digest)
    }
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
        let Some((kind, tail)) = Kind::PREFIXES
            .iter()
            .find_map(|(prefix, kind)| Some((*kind, rest.strip_prefix(prefix)?)))
        else {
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

/// Every marker of one request, or None when one is malformed.
fn markers(request: &Value) -> Option<Vec<(Kind, &str)>> {
    let mut texts: Vec<&str> = request["args"]
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<_>>()?;
    texts.push(request["input"].as_str()?);
    texts.extend(required_templates(request)?);
    let mut out = Vec::new();
    for text in texts {
        out.extend(
            scan(text)?
                .into_iter()
                .map(|(_, _, kind, name)| (kind, name)),
        );
    }
    Some(out)
}

/// The caller's variables a request refers to, or None when a marker is
/// malformed or the request uses too many.
pub(crate) fn names(request: &Value) -> Option<BTreeMap<String, BTreeSet<Kind>>> {
    let mut out: BTreeMap<String, BTreeSet<Kind>> = BTreeMap::new();
    for (kind, name) in markers(request)? {
        if !kind.internal() {
            out.entry(name.to_owned()).or_default().insert(kind);
        }
    }
    (out.len() <= MAX_NAMES).then_some(out)
}

/// The digest this step hands on, if any. `known` holds the earlier ones: a
/// step can only use those, and a name is given once.
pub(crate) fn digest_order(request: &Value, known: &mut BTreeSet<String>) -> bool {
    let Some(used) = markers(request) else {
        return false;
    };
    if used
        .iter()
        .any(|(kind, name)| *kind == Kind::Digest && !known.contains(*name))
    {
        return false;
    }
    match &request["digest"] {
        Value::Null => true,
        Value::String(name) => name_ok(name) && known.insert(name.clone()),
        _ => false,
    }
}

/// A program's whole output as a digest: `sha256:`, 64 lowercase hexadecimal
/// digits and at most one line break. Nothing else is handed on.
pub(crate) fn digest_of(output: &str) -> Option<&str> {
    let text = output.strip_suffix('\n').unwrap_or(output);
    let text = text.strip_suffix('\r').unwrap_or(text);
    text.strip_prefix("sha256:")
        .is_some_and(|hex| {
            hex.len() == 64
                && hex
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
        .then_some(text)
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
    for path in required_paths(request, lookup)? {
        let meta = fs::symlink_metadata(&path).map_err(|_| "KS_IO")?;
        if !meta.is_file() || meta.len() == 0 {
            return Err("KS_IO");
        }
    }
    Ok(())
}

/// The same paths without a look at the disk, as an earlier step can make them.
pub(crate) fn required_paths(
    request: &Value,
    lookup: impl Fn(&str) -> Option<OsString>,
) -> Result<Vec<String>, &'static str> {
    let mut paths = Vec::new();
    for template in required_templates(request).ok_or("KS_GRANT")? {
        let mut path = String::new();
        let mut at = 0;
        for (start, stop, kind, name) in scan(template).ok_or("KS_GRANT")? {
            // A private file or folder has no place in a path to check.
            if kind == Kind::File || kind.internal() {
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
        if !Path::new(&path).is_absolute() || path.contains('\0') {
            return Err("KS_GRANT");
        }
        paths.push(path);
    }
    Ok(paths)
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

/// Private files holding `file:` values, and `temp:` folders, for every step of
/// one plan. Removed when dropped.
pub(crate) struct Files {
    dir: Option<PathBuf>,
    paths: BTreeMap<String, PathBuf>,
    temps: BTreeMap<String, PathBuf>,
}

impl Files {
    pub(crate) fn none() -> Self {
        Self {
            dir: None,
            paths: BTreeMap::new(),
            temps: BTreeMap::new(),
        }
    }

    fn folder(&mut self) -> Result<PathBuf, &'static str> {
        if let Some(dir) = &self.dir {
            return Ok(dir.clone());
        }
        let dir = private_dir()?;
        self.dir = Some(dir.clone());
        Ok(dir)
    }

    /// Marks the folder as in use, so another run's `sweep` leaves it.
    pub(crate) fn touch(&self) {
        if let Some(dir) = &self.dir {
            let mut open = fs::OpenOptions::new();
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                // Windows opens a folder only when asked for one
                // (FILE_FLAG_BACKUP_SEMANTICS), here to change its times
                // (FILE_WRITE_ATTRIBUTES).
                open.access_mode(0x100).custom_flags(0x0200_0000);
            }
            #[cfg(not(windows))]
            open.read(true);
            let now = std::time::SystemTime::now();
            let _ = open.open(dir).and_then(|f| f.set_modified(now));
        }
    }

    fn temp(&mut self, name: &str) -> Result<(), &'static str> {
        if self.temps.contains_key(name) {
            return Ok(());
        }
        // The hyphen keeps it apart from a `file:` value of the same name.
        let path = self
            .folder()?
            .join(format!("temp-{}", name.to_ascii_lowercase()));
        create_private(&path)?;
        self.temps.insert(name.to_owned(), path);
        Ok(())
    }

    /// A file that a container of another user reads. Its folder lets nobody
    /// of this machine in.
    pub(crate) fn mounted(&mut self, name: &str, value: &str) -> Result<PathBuf, &'static str> {
        use std::io::Write;
        let path = self.folder()?.join(name);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o444);
        let mut file = options.open(&path).map_err(|_| "KS_IO")?;
        // The mode above passes through the umask of the shell.
        #[cfg(unix)]
        file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o444))
            .map_err(|_| "KS_IO")?;
        file.write_all(value.as_bytes()).map_err(|_| "KS_IO")?;
        // Docker takes no link in the path of a mount on a Mac.
        path.canonicalize().map_err(|_| "KS_IO")
    }

    fn write(&mut self, name: &str, value: &str) -> Result<(), &'static str> {
        use std::io::Write;
        if self.paths.contains_key(name) {
            return Ok(());
        }
        let dir = self.folder()?;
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
/// folders no step has used for twenty minutes, and never through a link.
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
            .is_some_and(|age| age > Duration::from_secs(STALE_SECONDS));
        if ours && old && meta.is_dir() && !meta.file_type().is_symlink() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn private_dir() -> Result<PathBuf, &'static str> {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    // The clock can give two threads the same time.
    static NEXT: AtomicU32 = AtomicU32::new(0);
    sweep();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "kscript-{}-{nanos:x}{next:08x}",
        std::process::id()
    ));
    create_private(&dir)?;
    Ok(dir)
}

fn create_private(dir: &Path) -> Result<(), &'static str> {
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        let mut builder = builder;
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
    };
    builder.create(dir).map_err(|_| "KS_IO")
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
        // A path component or an image tag: never "..", hidden or an option.
        Kind::Part => {
            value.len() <= 128
                && value.starts_with(|c: char| c.is_ascii_alphanumeric())
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        }
        Kind::Temp | Kind::Digest => false,
        Kind::Folder => value.strip_prefix('/').is_some_and(|rest| {
            !value.chars().any(char::is_control)
                && rest.split('/').all(|part| !matches!(part, "" | "." | ".."))
        }),
    };
    !value.is_empty() && value.len() <= MAX_VALUE && !value.contains('\0') && shaped
}

/// The expanded arguments and input. `lookup` returns a variable's value,
/// `files` holds what the steps of a plan share and `digests` what earlier steps
/// printed.
/// The error is a diagnostic code: KS_ENV_MISSING for an absent or empty
/// value, KS_GRANT for anything else.
pub(crate) fn expand(
    request: &Value,
    lookup: impl Fn(&str) -> Option<OsString>,
    files: &mut Files,
    digests: &BTreeMap<String, String>,
) -> Result<(Vec<String>, String), &'static str> {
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
    for (kind, name) in markers(request).ok_or("KS_GRANT")? {
        if kind == Kind::Temp {
            files.temp(name)?;
        }
    }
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
                Kind::Env | Kind::Host | Kind::Folder | Kind::Part => values[name].clone(),
                Kind::File => files.paths[name].to_str().ok_or("KS_GRANT")?.to_owned(),
                Kind::Temp => files.temps[name].to_str().ok_or("KS_GRANT")?.to_owned(),
                Kind::Digest => digests.get(name).ok_or("KS_GRANT")?.clone(),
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
    // One value alone, such as a registry token: there is no text around it that
    // it could change, so it is sent as it is.
    if let [(0, stop, Kind::Env, name)] = scan(template).ok_or("KS_GRANT")?[..]
        && stop == template.len()
    {
        return Ok((args, values[name].clone()));
    }
    if !scan(template).ok_or("KS_GRANT")?.is_empty() {
        serde_json::from_str::<Value>(template).map_err(|_| "KS_GRANT")?;
    }
    let input = substitute(template, true)?;
    Ok((args, input))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::json;

    fn expand(
        request: &Value,
        lookup: impl Fn(&str) -> Option<OsString>,
    ) -> Result<(Vec<String>, String, Files), &'static str> {
        let mut files = Files::none();
        let digests = BTreeMap::from([("BUILT".to_owned(), format!("sha256:{}", "a".repeat(64)))]);
        super::expand(request, lookup, &mut files, &digests)
            .map(|(args, input)| (args, input, files))
    }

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
            ("part", "0.65.3", true),
            ("part", "3f9ab_c-1", true),
            ("part", "..", false),
            ("part", ".env", false),
            ("part", "-rf", false),
            ("part", "a/b", false),
            ("part", "a b", false),
            ("part", "a\n", false),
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
        let mut _guard = Files::none();
        _guard.dir = Some(root.clone());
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
    fn a_value_alone_is_sent_as_it_is_and_only_from_env() {
        let raw = |input: &str| expand(&json!({"args":[],"input":input}), lookup).map(|r| r.1);
        assert_eq!(raw("${env:QUOTE}").unwrap(), "a\"b\\c");
        for input in ["${env:QUOTE} ", "${env:QUOTE}${env:QUOTE}", "${file:QUOTE}"] {
            assert_eq!(raw(input).err(), Some("KS_GRANT"), "{input}");
        }
        assert_eq!(raw("${env:MULTI}").err(), Some("KS_GRANT"));
    }

    #[test]
    fn a_temporary_folder_is_private_shared_and_needs_no_grant() {
        let request = json!({"args":["${temp:STATE}/a","${temp:STATE}"],"input":"","values":[]});
        assert!(names(&request).unwrap().is_empty() && declares(&request));
        let mut files = Files::none();
        let none = BTreeMap::new();
        let (args, _) = super::expand(&request, lookup, &mut files, &none).unwrap();
        assert_eq!(args[0], format!("{}/a", args[1]));
        fs::write(&args[0], "kept between steps").unwrap();
        // The next step sees the same folder.
        let (again, _) = super::expand(&request, lookup, &mut files, &none).unwrap();
        assert_eq!(args, again);
        assert!(Path::new(&args[0]).is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&args[1]).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        drop(files);
        assert!(!Path::new(&args[1]).exists());
    }

    #[test]
    fn only_a_whole_digest_is_handed_on_and_only_to_later_steps() {
        let hex = "0123456789abcdef".repeat(4);
        for (output, ok) in [
            (format!("sha256:{hex}"), true),
            (format!("sha256:{hex}\n"), true),
            (format!("sha256:{hex}\r\n"), true),
            (format!("sha256:{hex}\n\n"), false),
            (format!(" sha256:{hex}"), false),
            (format!("sha256:{hex}sha256:{hex}"), false),
            (format!("sha256:{}", hex.to_uppercase()), false),
            (hex.clone(), false),
            (String::new(), false),
        ] {
            assert_eq!(digest_of(&output).is_some(), ok, "{output:?}");
        }
        let order = |steps: Value| {
            let mut known = BTreeSet::new();
            steps
                .as_array()
                .unwrap()
                .iter()
                .all(|step| digest_order(step, &mut known))
        };
        let gives = json!({"args":[],"input":"","digest":"BUILT"});
        let uses = json!({"args":["x@${digest:BUILT}"],"input":""});
        assert!(order(json!([gives, uses])));
        assert!(!order(json!([uses, gives])));
        assert!(!order(json!([gives, gives])));
        assert!(!order(json!([{"args":[],"input":"","digest":"built"}])));
        assert!(!order(json!([{"args":[],"input":"","digest":1}])));
        // A step cannot use the digest it gives.
        assert!(!order(
            json!([{"args":["${digest:A}"],"input":"","digest":"A"}])
        ));
        let (args, _, _) = expand(&uses, lookup).unwrap();
        assert_eq!(args[0], format!("x@sha256:{}", "a".repeat(64)));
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
