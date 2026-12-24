//! Resolve local source imports once, before binding. The entry's directory is
//! the project root. Like the copy prototype, this assumes a stationary tree.
#[cfg(feature = "host")]
use crate::syntax::E;
use crate::{
    syntax::{self, S, Stmt},
    values::{distinct, ordered},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    rc::Rc,
};

#[cfg(feature = "host")]
pub(crate) mod environment;
#[cfg(feature = "host")]
mod grants;
pub(crate) mod index;
mod manifest;
#[cfg(feature = "host")]
pub(crate) use manifest::nearest;
mod members;
mod named;
#[cfg(feature = "host")]
pub(crate) use grants::Grants;
use members::Loader;
pub(crate) use members::{Member, word};
#[cfg(feature = "lsp")]
#[path = "modules/open.rs"]
pub(crate) mod open;

#[derive(Debug)]
#[cfg_attr(feature = "lsp", derive(Clone))]
pub struct Module {
    pub path: PathBuf,
    #[cfg(feature = "lsp")]
    pub(crate) parts: Vec<(PathBuf, String)>,
    // The file sits inside a dependency the application pins, so its bytes
    // are fixed by that pin and no editor refactor may write to them.
    #[cfg(feature = "lsp")]
    pub(crate) pinned: bool,
    // F17: the literal path and hidden alias of each file an `app` block lists.
    #[cfg(feature = "lsp")]
    pub(crate) listed: Vec<(String, String)>,
    manifest: Option<Rc<Value>>,
    // The resolver placed this file in the application package itself, not
    // in a dependency. Never derived from a path or the lockfile.
    local: bool,
    dev: bool,
    pub source: String,
    pub imports: BTreeMap<String, usize>,
    /// Each listed name and the alias of the import that lists it.
    pub(crate) named: BTreeMap<String, String>,
    /// The libraries a bundle offers, by the name it gives each.
    pub(crate) members: Vec<Member>,
    /// Where the file first names each member of a bundle, by its alias.
    #[cfg(feature = "host")]
    pub(crate) brought: Vec<(String, (usize, usize))>,
    pub stmts: Vec<Stmt>,
    // Statement offsets are relative to each part, not the package entry.
    part_starts: Vec<(usize, PathBuf)>,
    #[cfg(feature = "host")]
    pub(crate) service_access: bool,
    #[cfg(feature = "host")]
    pub(crate) listen_access: bool,
    #[cfg(feature = "host")]
    pub(crate) grants: Grants,
}

impl Module {
    /// Whether a method lookup sees `name` through the import `alias`.
    pub(crate) fn exposes(&self, alias: &str, name: &str) -> bool {
        !syntax::is_hidden_alias(alias) || self.named.get(name).is_some_and(|a| a == alias)
    }

    /// The module and the rest of a name written after an import alias. The
    /// alias of a bundle's member has a dot of its own, so the longest wins.
    pub(crate) fn qualified<'a>(&self, name: &'a str) -> Option<(usize, &'a str)> {
        let mut dots = name.rmatch_indices('.');
        dots.find_map(|(at, _)| Some((*self.imports.get(&name[..at])?, &name[at + 1..])))
    }

    /// The identity of the package the file belongs to.
    pub(crate) fn package(&self) -> Option<&str> {
        self.manifest.as_ref()?["name"].as_str()
    }
}

/// Test status belongs to the defining file, never a directory, import
/// alias, command-line profile or the caller's suite.
pub(crate) fn is_test_source(path: &Path) -> bool {
    path.as_os_str()
        .as_encoded_bytes()
        .ends_with(b".test.kscript")
}

// A case-insensitive file system opens a test module under any spelling of
// its suffix. Production imports refuse every such spelling on all hosts.
fn test_spelling(path: &Path) -> bool {
    const SUFFIX: &[u8] = b".test.kscript";
    let name = path.as_os_str().as_encoded_bytes();
    name.len() >= SUFFIX.len() && name[name.len() - SUFFIX.len()..].eq_ignore_ascii_case(SUFFIX)
}

impl Module {
    /// A digest of everything this module was read from. The manifest holds
    /// the digests of its contract files.
    pub(crate) fn fingerprint(&self) -> String {
        let manifest = self.manifest.as_ref().map(|m| m.to_string());
        let source = digest(&self.source);
        digest(&format!("{source} {}", manifest.unwrap_or_default()))
    }

    /// What a lock records of the manifest. Its digest covers the settings, so
    /// no lock repeats a value.
    fn pinned_manifest(&self) -> Option<Value> {
        let mut manifest = self.manifest.as_deref()?.clone();
        if let Some(fields) = manifest.as_object_mut() {
            for key in ["settings", "environments", "port"] {
                fields.remove(key);
            }
        }
        Some(manifest)
    }

    /// Choose the environment this program runs in, when the project has any.
    #[cfg(feature = "host")]
    pub(crate) fn start_environment(&self) -> Result<()> {
        let manifest = self.manifest.as_deref();
        if manifest.is_some_and(|m| m.get("environments").is_some()) {
            environment::start(&self.path, manifest)?;
        }
        Ok(())
    }

    /// Say where in kscript.json, or in the launch setup, a setting is wrong.
    #[cfg(feature = "host")]
    pub(crate) fn in_manifest(&self, mut found: Value, layer: Option<&str>) -> Value {
        let path = self.path.with_file_name(MANIFEST);
        let Some(layer) = layer else {
            return at(found, &path.with_file_name("environments.kscript"), None);
        };
        let key = found["key"].as_str().unwrap_or_default();
        let pointer = format!("{layer}{key}");
        if let Ok(text) = read(&path, &mut (64 * 1024)) {
            let value = found["reason"] != "unknownKey";
            found = manifest::locate(found, &text, &pointer, value);
        }
        found["file"] = json!(path.to_string_lossy());
        found
    }

    /// The port kscript.json gives the chosen environment, or the project.
    #[cfg(feature = "host")]
    pub(crate) fn port(&self, environment: Option<&str>) -> Option<u64> {
        let manifest = self.manifest.as_ref()?;
        let own = environment.and_then(|name| manifest["environments"][name]["port"].as_u64());
        own.or_else(|| manifest["port"].as_u64())
    }

    /// The application's own file, not a package's.
    pub(crate) fn is_local(&self) -> bool {
        self.local
    }

    /// The identity of each library this one offers, by its name here.
    pub(crate) fn offers(&self) -> Value {
        let mut offers = serde_json::Map::new();
        for member in &self.members {
            offers.insert(member.name.clone(), json!(member.id));
        }
        Value::Object(offers)
    }

    /// The library this one offers as `name`.
    pub(crate) fn member(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.name == name)
    }

    /// The entry file's own statements, without contract parts, whose
    /// offsets point into other files.
    pub(crate) fn own_statements(&self) -> &[Stmt] {
        let end = self.part_starts.first().map_or(self.stmts.len(), |p| p.0);
        &self.stmts[..end.min(self.stmts.len())]
    }

    pub(crate) fn statement_file(&self, index: usize) -> &Path {
        self.part_starts
            .iter()
            .rev()
            .find(|(first, _)| *first <= index)
            .map_or(&self.path, |(_, path)| path)
    }

    // A workspace overlay has the same paths, but its content and statement
    // counts may differ. Never carry trust from the on-disk adapter across it.
    #[cfg(feature = "lsp")]
    pub(crate) fn overlay_part(&mut self, index: usize, text: &str) -> Option<()> {
        let (first, path) = self.part_starts.get_mut(index)?;
        *first = self.stmts.len();
        let name = path.file_name()?.to_str()?;
        let manifest = Rc::make_mut(self.manifest.as_mut()?);
        *manifest.get_mut("parts")?.get_mut(name)? = json!(digest(text));
        Some(())
    }
}

// An application may pass data to these reviewed adapters. A dependency
// cannot acquire their host interface by copying a name or changing code.
#[cfg(feature = "host")]
impl Module {
    // Delegation permits calls into the reviewed adapter only. It never
    // enables raw host primitives in the caller.
    pub(crate) fn allows_adapter(&self, target: &Module) -> bool {
        match target.manifest.as_ref().and_then(|m| m["name"].as_str()) {
            Some("kscript/service") => self.service_access,
            Some("kscript/http" | "kscript/socket") => self.listen_access,
            // Only its questions need a right: see `check_asking`.
            Some("kscript/terminal") => true,
            _ => false,
        }
    }

    /// A refusal for want of the rights that calls into `target` need.
    pub(crate) fn lacks(&self, target: &Module, mut refusal: Value) -> Value {
        let adapter = target.host_adapter() && !self.allows_adapter(target);
        let service = target.package() == Some("kscript/service");
        let service = adapter && service || target.service_access && !self.service_access;
        let listen = matches!(target.package(), Some("kscript/http" | "kscript/socket"));
        let listen = adapter && listen || target.listen_access && !self.listen_access;
        let host = self.grants.lacking(&target.grants);
        self.wants(
            &mut refusal,
            host,
            &[("listen", listen), ("service", service)],
        );
        refusal
    }

    /// Records the package a refusal is about, the rights it `needs`, and what
    /// the application may add to its declaration to `allow` them.
    pub(crate) fn wants(&self, refusal: &mut Value, host: Vec<String>, adapters: &[(&str, bool)]) {
        let mut allow = json!({});
        let mut needs = host.clone();
        for (field, _) in adapters.iter().filter(|(_, lacks)| *lacks) {
            allow[field] = json!(true);
            needs.push((*field).into());
        }
        if !host.is_empty() {
            allow["host"] = json!([self.grants.names(), host].concat());
        }
        refusal["package"] = json!(self.package());
        refusal["needs"] = json!(needs);
        refusal["allow"] = allow;
    }

    /// The manifest gave this package the `listen` right or delegation.
    pub(crate) fn may_listen(&self) -> bool {
        self.listen_access || self.grants.listens()
    }

    #[cfg(feature = "host")]
    pub(crate) fn http_adapter(&self) -> bool {
        self.host_adapter()
            && self
                .manifest
                .as_ref()
                .is_some_and(|m| m["name"] == "kscript/http")
    }

    /// The one library that reads the application's settings, or a package the
    /// application delegates `settings` to.
    pub(crate) fn settings_library(&self) -> bool {
        self.grants.settings() || self.names_settings() && self.host_adapter()
    }

    /// The package has the name of that library, whatever it holds.
    pub(crate) fn names_settings(&self) -> bool {
        let manifest = self.manifest.as_ref();
        manifest.is_some_and(|m| m["name"] == "kscript/settings")
    }

    pub(crate) fn host_adapter(&self) -> bool {
        self.manifest.as_ref().is_some_and(|m| {
            m["name"]
                .as_str()
                .is_some_and(|name| reviewed(name, &self.source, m.get("parts")))
        })
    }
}

/// Only the application gives a right, so a library that lacks one is reported
/// at the statement of the application that brings the library in: its import,
/// or the first use of a bundle's member. The library's own place stays as
/// `related`.
#[cold]
pub(crate) fn explained(modules: &[Module], e: Value) -> Value {
    #[cfg(feature = "lsp")]
    let e = open::suggested(modules, e);
    #[cfg(feature = "host")]
    return grant_place(modules, &e).unwrap_or(e);
    #[cfg(not(feature = "host"))]
    {
        let _ = modules;
        e
    }
}

#[cfg(feature = "host")]
fn grant_place(modules: &[Module], e: &Value) -> Option<Value> {
    let needs = e["needs"].as_array()?;
    let package = e["package"].as_str()?;
    // The nearest file of the application, breadth first.
    let mut reached: BTreeMap<usize, (usize, &str)> = BTreeMap::new();
    let mut queue: VecDeque<usize> = (0..modules.len()).filter(|&m| modules[m].local).collect();
    let target = loop {
        let id = queue.pop_front()?;
        if !modules[id].local && modules[id].package() == Some(package) {
            break id;
        }
        for (alias, &next) in &modules[id].imports {
            if !modules[next].local && !reached.contains_key(&next) {
                reached.insert(next, (id, alias));
                queue.push_back(next);
            }
        }
    };
    let (mut from, mut alias) = reached[&target];
    while !modules[from].local {
        (from, alias) = reached[&from];
    }
    let module = &modules[from];
    let import = |s: &Stmt| matches!(&s.kind, S::Import { alias: a, .. } if a == alias);
    let (start, end) = match module.brought.iter().find(|(a, _)| a == alias) {
        Some((_, at)) => *at,
        None => module
            .stmts
            .iter()
            .find(|s| import(s))
            .map(|s| (s.start, s.end))?,
    };
    let words: Vec<&str> = needs.iter().filter_map(Value::as_str).collect();
    let mut add = String::new();
    for (field, value) in e["allow"].as_object()? {
        add = format!("{add}, \"{field}\": {value}");
    }
    let help = format!(
        "{package} needs {}. To allow it, add {} to \"{package}\" in kscript.json, then run kscript lib get and kscript lock.",
        words.join(", "),
        add.trim_start_matches(", ")
    );
    let mut e = e.clone();
    e["related"] = json!([{"file": e["file"], "start": e["start"], "end": e["end"]}]);
    e["file"] = json!(module.path.to_string_lossy());
    e["start"] = json!(start);
    e["end"] = json!(end);
    e["help"] = json!(help);
    Some(e)
}

/// The root manifest's HTTP policy as `key<TAB>value` lines. The manifest
/// check refuses tabs and line breaks inside a value.
#[cfg(feature = "host")]
pub(crate) fn policy_lines(root: &Module) -> String {
    let policy = root.manifest.as_ref().map(|m| &m["httpPolicy"]);
    let mut lines = Vec::new();
    for (key, values) in policy.and_then(Value::as_object).into_iter().flatten() {
        for value in values.as_array().into_iter().flatten() {
            lines.extend(value.as_str().map(|v| format!("{key}\t{v}")));
        }
    }
    lines.join("\n")
}

// Adapters that apply `http.sessionSameSite`. An older one would ignore the
// key and send Lax cookies, so the application is refused instead.
#[cfg(feature = "host")]
const SESSION_POLICY_ADAPTERS: [&str; 2] = [
    // 0.3.0-rc.3
    "d7746bc847c72dbb25fccc2880dc87dcbbf8cd9cb494966cf042dc43256f2f4e",
    // 0.3.0-rc.4
    "7466ddc79a76831433660b58df0bc5bd6712b7b98f5b53f03dcfd7b3957fe505",
];

#[cfg(feature = "host")]
fn session_policy(modules: &[Module]) -> Result<()> {
    let declared = modules[0]
        .manifest
        .as_ref()
        .is_some_and(|m| m["httpPolicy"].get("sessionSameSite").is_some());
    let ignored = modules.iter().any(|module| {
        module.manifest.as_ref().is_some_and(|m| {
            m["name"] == "kscript/http"
                && !SESSION_POLICY_ADAPTERS.contains(&digest(&module.source).as_str())
        })
    });
    if declared && ignored {
        return Err(error(
            "KS_MANIFEST",
            "http.sessionSameSite needs kscript/http 0.3.0-rc.3 or later",
        ));
    }
    Ok(())
}

// Authority belongs to the compiler. Installing a new catalogue cannot
// whitelist an altered host adapter, even if it reuses a package name.
#[cfg(feature = "host")]
pub(crate) fn reviewed(name: &str, source: &str, parts: Option<&Value>) -> bool {
    // A declaration can change validation just as an implementation can.
    // Older adapters had no separate contracts.
    if let Some(parts) = parts {
        if name == "kscript/http" && parts.get("status.kscript").is_some() {
            return parts.as_object().is_some_and(|o| o.len() == 2)
                && http_set(
                    parts["types.kscript"].as_str().unwrap_or(""),
                    parts["status.kscript"].as_str().unwrap_or(""),
                    &digest(source),
                );
        }
        let (entries, types): (&[&str], _) = match name {
            "kscript/service" => (
                &[
                    "53f51991cbfd33f810dc3cf212dfe71553fc7328e5321d5da221a32aebfdc9d0",
                    // 0.1.0-rc.3 adds `read` over `hostServiceRead`.
                    "5ba1af08e1a66169a7018b85107eb9378baa0c70b73c87b8b699eb402ac54f6e",
                ],
                "c0878b349a0c4025197a0a1344dcdb78ae8fd9d3053328c7890d96190ad6024c",
            ),
            "kscript/http" => (
                &["804729d6e5d9cdc47ea4f326abb93b132c616a9e0f8ffe12320467ac8fc160a9"],
                "1feaeadb87f30c5bf549cb4cf233ce9806339175afb7cee5e8eda60635e561bf",
            ),
            _ => return false,
        };
        return parts
            .as_object()
            .is_some_and(|o| o.len() == 1 && parts["types.kscript"] == types)
            && entries.contains(&digest(source).as_str());
    }
    let expected = match name {
        // Preserve 0.1.1 project locks beside 0.2.0, which also lists and edits.
        "kscript/io" => {
            return matches!(
                digest(source).as_str(),
                "dcc7f7df6518a2bb2eb853d1b62ca09441eeabf8c9c9324f03818c07dfa153a7"
                    | "94076a7220ef74fc26a48cb7adf5c86eb7f3e37269102b09de94e656331d157a"
            );
        }
        // 0.1.0-rc.1 has no host operation, so it needs no review.
        "kscript/terminal" => "09f40e10a387d7dd463f01cb376605c37e03087900b8c36ce104eded51baf8dd",
        "kscript/settings" => "7f29634129d5e2abe2e5de7cad678dc7b3d1f8d5150f5b976a2b382bdaa1cde9",
        "kscript/net" => "0432916e55530f2d2fcbc4442c4181127078f38b9290ee9f2e4805757afed7af",
        "kscript/redis" => {
            return matches!(
                digest(source).as_str(),
                "1f9cfd6ea0b1e80f0cbae55d6b23e6b59383765d3cc36c5de75b3a0555806b27"
                    // 0.1.3 reads over `hostRedisRead`.
                    | "e2e5e7ed7ba490f4d2b95e693228fdc33195f29ef5ee02f02c44c0194eb83a60"
            );
        }
        // Reviewed with plan step 22, timer wrappers and joined list headers added in step 23. Change this pin with the library.
        "kscript/socket" => "26786860ef6b66c6463d46deebadad5a978ed8c378c073e71bf926ecfe5001ca",
        // Preserve existing 0.2.0 project locks alongside the reviewed
        // character validation changes in 0.2.1-rc.1.
        "kscript/http" => {
            return matches!(
                digest(source).as_str(),
                "33a3d5081edbda16e9cca1a675a9ce3a20c8b536da41824f0dab6eb7d793a27d"
                    | "12c80d5500346b0618fa1d90c97fa38d7535b2f22a3120e63a4876d1576b10a4"
            );
        }
        // Preserve 0.1.2 project locks beside 0.1.3, which adds `timeout`.
        "kscript/process" => {
            return matches!(
                digest(source).as_str(),
                "f6cf0508d14f329db0e210b42fe89fae6123ce05565a0d08450ca1586fccb62a"
                    | "df80f6b458eb16cee1dae7370df23c15d037e4f7cd8f0c07aca186e754028f66"
            );
        }
        _ => return false,
    };
    digest(source) == expected
}

// The root manifest's `http` object. Every entry is an exact value the
// reviewed HTTP adapter may emit beyond its strict defaults.
#[cfg(feature = "host")]
fn http_policy(policy: &Value) -> bool {
    let Some(fields) = policy.as_object() else {
        return false;
    };
    fields.iter().all(|(key, values)| {
        let valid: fn(&str) -> bool = match key.as_str() {
            "contentSecurityPolicy"
            | "cacheControl"
            | "referrerPolicy"
            | "openerPolicy"
            | "permissionsPolicy" => header_text,
            "cookieDomains" => domain_name,
            "redirectOrigins" => https_origin,
            "sessionSameSite" => same_site,
            _ => return false,
        };
        let Some(list) = values.as_array() else {
            return false;
        };
        let mut seen = BTreeSet::new();
        // One answer only, so a manifest can never hold both.
        let limit = if key == "sessionSameSite" { 1 } else { 16 };
        (1..=limit).contains(&list.len())
            && list
                .iter()
                .all(|v| v.as_str().is_some_and(|v| valid(v) && seen.insert(v)))
    })
}

#[cfg(feature = "host")]
// The sign-in cookies' SameSite. `None` and other spellings are never accepted.
fn same_site(value: &str) -> bool {
    matches!(value, "Lax" | "Strict")
}

#[cfg(feature = "host")]
// Printable ASCII only, so a value can never end a header or a policy line.
fn header_text(value: &str) -> bool {
    (1..=4096).contains(&value.len())
        && value.bytes().all(|b| (b' '..=b'~').contains(&b))
        && value.trim() == value
}

#[cfg(feature = "host")]
// A lowercase DNS name with at least two labels. No IP address, wildcard,
// leading dot or trailing dot.
fn domain_name(value: &str) -> bool {
    value.len() <= 253
        && value.contains('.')
        && value.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        && value
            .rsplit('.')
            .next()
            .is_some_and(|last| last.bytes().any(|b| b.is_ascii_lowercase()))
}

#[cfg(feature = "host")]
// `https://host` or `https://host:port` in canonical form. No path, query,
// user information or default port.
fn https_origin(value: &str) -> bool {
    let Some(authority) = value.strip_prefix("https://") else {
        return false;
    };
    match authority.split_once(':') {
        None => domain_name(authority),
        Some((host, port)) => {
            domain_name(host)
                && port
                    .parse::<u16>()
                    .is_ok_and(|p| p != 0 && p != 443 && p.to_string() == port)
        }
    }
}

// The adapter, its types and its status constants are reviewed together.
// 0.3.0-rc.1 adds checked headers, typed cookies, declared redirect origins,
// an explicit failure body and the `Cookie` type. 0.3.0-rc.2 adds
// `serveFile` over the two public file calls.
#[cfg(feature = "host")]
fn http_set(types: &str, status: &str, source: &str) -> bool {
    match types {
        "1feaeadb87f30c5bf549cb4cf233ce9806339175afb7cee5e8eda60635e561bf" => {
            http_pair(status, source)
        }
        "adad1408254bd6bd9f74cfdb959345c57a262e72c9502fe8845bb8527e9f246d" => {
            status == "bbb7c91035bce9f97499f597d43d7f065f2e081ff375121b80e80bdf2112aa50"
                && matches!(
                    source,
                    "966cd3c4e9b849ed5dbf805cb776174f4a1173a7e0696ef3c6e5091d3db924f0"
                        | "cd97561eb60fd2ceec8abac945d9f54bbef829fdb186807e7ea321dfe2e444cf"
                    // 0.3.0-rc.3 allows a Lax or Strict session cookie.
                    | "d7746bc847c72dbb25fccc2880dc87dcbbf8cd9cb494966cf042dc43256f2f4e"
                    // 0.3.0-rc.4 serves `.webmanifest` files.
                    | "7466ddc79a76831433660b58df0bc5bd6712b7b98f5b53f03dcfd7b3957fe505"
                )
        }
        _ => false,
    }
}

// Status constants and the adapter are reviewed as a pair, so an old
// status file cannot pass with a newer adapter or the reverse.
// 0.2.1-rc.7 adds redirects with a same-origin Location.
#[cfg(feature = "host")]
fn http_pair(status: &str, source: &str) -> bool {
    match status {
        "b0ef6eb15e4f3985aae0c9290ca699a1b04cf46b109a04e76f291a2251722420" => matches!(
            source,
            "98b424b800f07805c5b737f61021a4ca015579252f39b7f5e40eeec21a7f10a4"
                | "202c089435648ec8d4cacd62af0a167ef4333bb6cb15bdc3f87c2bec885e44f1"
                | "3a394079cd8781ebce271e442540f79d12d867b8cc83e3658a51286fa2cdac45"
                | "30b8faaf95cefe69d87e4cf4521280526d80b01aa47a66014cee22a5efbe958a"
        ),
        "f531c01dc6b6339402f22aaa22607a23874c9ea2c8fb8f3fa482e2801b93919f" => {
            source == "4eb63890444697ab6f0d22aad80b23e41efa38d177ff7bf4e9b7e412eb0e2df4"
        }
        // 0.2.1-rc.8 adds `unauthorized` (401 with `WWW-Authenticate: Bearer`).
        "bbb7c91035bce9f97499f597d43d7f065f2e081ff375121b80e80bdf2112aa50" => {
            source == "d89d7c80d6b5a628353fd13f9c01ef50df4ee1a5b68f33164e33fd806ddedef7"
        }
        _ => false,
    }
}

#[cfg(all(test, feature = "host"))]
#[test]
fn an_altered_service_adapter_is_not_reviewed() {
    // The pinned types do not carry trust to other code that reads or calls.
    let types = json!({
        "types.kscript": "c0878b349a0c4025197a0a1344dcdb78ae8fd9d3053328c7890d96190ad6024c"
    });
    for source in [
        "export fn read(fields: list<string>): Reply => hostServiceRead(fields)\n",
        "export fn read(fields: list<string>): Reply => hostService(fields)\n",
    ] {
        assert!(!reviewed("kscript/service", source, Some(&types)));
        assert!(!reviewed("kscript/service", source, None));
    }
}

#[cfg(all(test, feature = "host"))]
#[test]
fn an_altered_redis_adapter_is_not_reviewed() {
    for source in [
        "",
        "export fn get(key: string): string => hostRedisRead([\"GET\", key])\n",
        "export fn get(key: string): string => hostExchange(key, \"\")\n",
    ] {
        assert!(!reviewed("kscript/redis", source, None));
    }
}

#[cfg(all(test, feature = "host"))]
#[test]
fn an_altered_socket_adapter_is_not_reviewed() {
    // Only the reviewed bytes may call the socket host operation.
    assert!(!reviewed("kscript/socket", "export fn x() => 1", None));
    assert!(!reviewed("acme/socket", "", None));
}

#[cfg(all(test, feature = "host"))]
#[test]
fn http_adapter_status_and_source_are_reviewed_together() {
    let (old_status, old_source) = (
        "b0ef6eb15e4f3985aae0c9290ca699a1b04cf46b109a04e76f291a2251722420",
        "30b8faaf95cefe69d87e4cf4521280526d80b01aa47a66014cee22a5efbe958a",
    );
    let (new_status, new_source) = (
        "f531c01dc6b6339402f22aaa22607a23874c9ea2c8fb8f3fa482e2801b93919f",
        "4eb63890444697ab6f0d22aad80b23e41efa38d177ff7bf4e9b7e412eb0e2df4",
    );
    assert!(http_pair(old_status, old_source));
    assert!(http_pair(new_status, new_source));
    assert!(!http_pair(old_status, new_source));
    assert!(!http_pair(new_status, old_source));
    let (auth_status, auth_source) = (
        "bbb7c91035bce9f97499f597d43d7f065f2e081ff375121b80e80bdf2112aa50",
        "d89d7c80d6b5a628353fd13f9c01ef50df4ee1a5b68f33164e33fd806ddedef7",
    );
    assert!(http_pair(auth_status, auth_source));
    assert!(!http_pair(auth_status, new_source));
    assert!(!http_pair(new_status, auth_source));
    assert!(!http_pair("", new_source));
    let old_types = "1feaeadb87f30c5bf549cb4cf233ce9806339175afb7cee5e8eda60635e561bf";
    let (types, source) = (
        "adad1408254bd6bd9f74cfdb959345c57a262e72c9502fe8845bb8527e9f246d",
        "966cd3c4e9b849ed5dbf805cb776174f4a1173a7e0696ef3c6e5091d3db924f0",
    );
    assert!(http_set(old_types, auth_status, auth_source));
    assert!(http_set(types, auth_status, source));
    assert!(http_set(
        types,
        auth_status,
        "d7746bc847c72dbb25fccc2880dc87dcbbf8cd9cb494966cf042dc43256f2f4e"
    ));
    assert!(http_set(
        types,
        auth_status,
        "7466ddc79a76831433660b58df0bc5bd6712b7b98f5b53f03dcfd7b3957fe505"
    ));
    assert!(!http_set(old_types, auth_status, source));
    assert!(!http_set(types, auth_status, auth_source));
    assert!(!http_set(types, new_status, source));
}

type Result<T> = std::result::Result<T, Value>;
const MANIFEST: &str = "kscript.json";
const TOOL_VERSION: &str = "0.1.0";
#[path = "inventory.rs"]
mod inventory;
pub use inventory::lib_list;
const MCP: &str = "kscript/mcp";
const FMT: &str = "kscript/fmt";
#[cfg(feature = "ide")]
#[path = "commands.rs"]
pub(crate) mod commands;

const SELECTION: &str = "kscript.libs.lock";
const DEV_LABELS: [&str; 2] = ["dev", "local"];
const FMT_LABELS: [&str; 2] = ["dev", "ci"];
const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// No path resolution, file reads, implicit imports or ambient project.
#[cfg(any(feature = "mcp", feature = "lsp"))]
pub(crate) fn memory(source: &str) -> Result<Module> {
    memory_source(source, false)
}

pub(crate) fn memory_source(source: &str, test: bool) -> Result<Module> {
    if source.len() as u64 > MAX_BYTES {
        return Err(error("KS_MODULE_LIMIT", "Module exceeds size limit"));
    }
    let stmts = syntax::parse_source(source, test)?;
    if let Some(stmt) = stmts
        .iter()
        .find(|s| matches!(s.kind, S::Import { .. } | S::Reexport { .. }))
    {
        return Err(syntax::diagnostic_at(
            "KS_IMPORT",
            "Imports are disabled for isolated sources",
            stmt.start,
            stmt.end,
        ));
    }
    Ok(Module {
        path: if test {
            "<buffer>.test.kscript"
        } else {
            "<embedded>"
        }
        .into(),
        #[cfg(feature = "lsp")]
        parts: Vec::new(),
        #[cfg(feature = "lsp")]
        listed: Vec::new(),
        part_starts: Vec::new(),
        manifest: None,
        local: true,
        #[cfg(feature = "lsp")]
        pinned: false,
        dev: false,
        #[cfg(feature = "host")]
        service_access: false,
        #[cfg(feature = "host")]
        listen_access: false,
        #[cfg(feature = "host")]
        grants: Grants::default(),
        source: source.into(),
        imports: BTreeMap::new(),
        named: BTreeMap::new(),
        members: vec![],
        #[cfg(feature = "host")]
        brought: vec![],
        stmts,
    })
}
// The first statement of a contract file that is not a declaration. The
// constructor a record generates is one: it returns its parameters, whose
// defaults are literals, so it runs nothing.
pub(crate) fn code_in(declarations: &[Stmt]) -> Option<&Stmt> {
    use syntax::E;
    declarations.iter().find(|stmt| match &stmt.kind {
        S::Type(_) | S::Constant { .. } | S::AddOn(_) => false,
        S::Fn(f) => !(declarations
            .iter()
            .any(|d| matches!(&d.kind, S::Type(t) if t.name == f.name))
            && f.params.iter().all(|p| {
                p.default.as_ref().is_none_or(|d| {
                    matches!(d.kind, E::Null | E::Bool(_) | E::Int(_) | E::Float(_) | E::Str(_))
                })
            })
            && matches!(f.body.as_slice(), [Stmt { kind: S::Return(Some(syntax::Expr { kind: E::Map(items, _), .. })), .. }]
                if items.iter().all(|(_, v)| matches!(v.kind, E::Name(_) | E::Str(_))))),
        _ => true,
    })
}
#[cfg(any(feature = "mcp", feature = "lsp"))]
pub(crate) fn embedded(source: &str) -> Result<Module> {
    let module = memory(source)?;
    if module.stmts.iter().any(|s| {
        !matches!(
            s.kind,
            S::Fn(_) | S::Type(_) | S::AddOn(_) | S::Constant { .. }
        )
    }) {
        return Err(error(
            "KS_MODULE_BODY",
            "Expected a function, type or exported constant",
        ));
    }
    Ok(module)
}

use crate::diagnostic as error;

/// Build a package graph from installed catalogue text, without a project,
/// file paths or grants. Imports resolve only to declared `kscript/*`
/// dependencies. `analysis` delegates the reviewed adapters' service and
/// listen interfaces so their callers compile for inspection. Never run an
/// analysis program.
#[cfg(feature = "docs")]
pub(crate) fn catalogue_graph(
    catalogue: &crate::catalogue::Catalogue,
    name: &str,
    analysis: bool,
) -> Result<Vec<Module>> {
    let mut modules = Vec::new();
    let mut seen = BTreeMap::new();
    // Host primitives never compile in a root module, so an analysis graph
    // places the library at index 1 beneath an empty importer.
    if analysis {
        let mut root = memory("")?;
        root.imports.insert("library".into(), 1);
        modules.push(root);
    }
    catalogue_visit(catalogue, name, analysis, 0, &mut modules, &mut seen)?;
    link_factories(&mut modules)?;
    Ok(modules)
}

/// The installed catalogue as the source of a bundle's members.
#[cfg(feature = "docs")]
struct Shelf<'a> {
    catalogue: &'a crate::catalogue::Catalogue,
    analysis: bool,
    modules: &'a mut Vec<Module>,
    seen: &'a mut BTreeMap<String, Option<usize>>,
}

#[cfg(feature = "docs")]
impl Loader for Shelf<'_> {
    fn modules(&mut self) -> &mut Vec<Module> {
        self.modules
    }
    fn member(&mut self, owner: usize, name: &str, depth: usize) -> Result<usize> {
        let member = self.modules[owner].member(name);
        let id = member.map(|m| m.id.clone()).unwrap_or_default();
        catalogue_visit(
            self.catalogue,
            &id,
            self.analysis,
            depth,
            self.modules,
            self.seen,
        )
    }
}

#[cfg(feature = "docs")]
fn catalogue_visit(
    catalogue: &crate::catalogue::Catalogue,
    name: &str,
    analysis: bool,
    depth: usize,
    modules: &mut Vec<Module>,
    seen: &mut BTreeMap<String, Option<usize>>,
) -> Result<usize> {
    if let Some(id) = seen.get(name) {
        return id.ok_or_else(|| error("KS_IMPORT_CYCLE", "Cyclic module import"));
    }
    if depth > 32 || modules.len() >= 256 {
        return Err(error(
            "KS_MODULE_LIMIT",
            "Too many modules or imports too deeply nested",
        ));
    }
    let (raw, source) = catalogue.package(name)?;
    let mut manifest: Value = serde_json::from_str(raw).map_err(|_| manifest_error())?;
    let folder = format!("kscript-{}", &name["kscript/".len()..]);
    let path = PathBuf::from(format!("{folder}/src/index.kscript"));
    let mut stmts = syntax::parse_source(source, false).map_err(|e| at(e, &path, None))?;
    let mut part_starts = Vec::new();
    let mut contracts = Vec::new();
    let names = part_names(&manifest)?
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if !names.is_empty() {
        let mut hashes = BTreeMap::new();
        for part in names {
            let file = PathBuf::from(format!("{folder}/{part}"));
            let text = catalogue.file(&format!("{folder}/{part}"))?;
            let declarations = syntax::parse_source(text, false).map_err(|e| at(e, &file, None))?;
            if let Some(stmt) = code_in(&declarations) {
                return Err(at(
                    error(
                        "KS_MODULE_BODY",
                        "Contract files may only declare types, interfaces, enums and constants",
                    ),
                    &file,
                    Some(stmt),
                ));
            }
            hashes.insert(part["src/".len()..].to_owned(), digest(text));
            part_starts.push((stmts.len(), file.clone()));
            contracts.push((file, text.to_owned()));
            stmts.extend(declarations);
        }
        manifest["parts"] = json!(hashes);
    }
    let dependencies = manifest["dependencies"]
        .as_object()
        .map(|o| o.keys().cloned().collect::<BTreeSet<_>>())
        .unwrap_or_default();
    let shared = |id: &str| dependencies.contains(id);
    let entry = part_starts.first().map_or(stmts.len(), |p| p.0);
    let members = members::offered(true, shared, &path, source, &stmts, entry)?;
    let id = modules.len();
    seen.insert(name.to_owned(), None);
    modules.push(Module {
        path: path.clone(),
        #[cfg(feature = "lsp")]
        parts: contracts.clone(),
        manifest: Some(Rc::new(manifest)),
        local: false,
        #[cfg(feature = "lsp")]
        pinned: false,
        dev: false,
        source: source.to_owned(),
        imports: BTreeMap::new(),
        named: BTreeMap::new(),
        members,
        #[cfg(feature = "host")]
        brought: vec![],
        listed: Vec::new(),
        stmts: Vec::new(),
        part_starts,
        #[cfg(feature = "host")]
        service_access: analysis,
        #[cfg(feature = "host")]
        listen_access: analysis,
        #[cfg(feature = "host")]
        grants: Grants::default(),
    });
    let mut imports = BTreeMap::new();
    for stmt in &stmts {
        if let S::Import {
            path: spec, alias, ..
        } = &stmt.kind
        {
            let here = |e| at(e, &path, Some(stmt));
            if imports.contains_key(alias) {
                return Err(here(error(
                    "KS_DUPLICATE_IMPORT",
                    "Repeated import or module alias",
                )));
            }
            if !dependencies.contains(spec) {
                return Err(here(error(
                    "KS_IMPORT",
                    "Catalogue packages import only declared catalogue dependencies",
                )));
            }
            let target = catalogue_visit(catalogue, spec, analysis, depth + 1, modules, seen)?;
            imports.insert(alias.clone(), target);
        }
    }
    let mut shelf = Shelf {
        catalogue,
        analysis,
        modules,
        seen,
    };
    shelf.members(id, &path, &mut stmts, &mut imports, &contracts, depth)?;
    modules[id].imports = imports;
    modules[id].stmts = stmts;
    seen.insert(name.to_owned(), Some(id));
    Ok(id)
}

fn at(diagnostic: Value, path: &Path, stmt: Option<&Stmt>) -> Value {
    at_span(diagnostic, path, stmt.map(|s| (s.start, s.end)))
}

fn at_span(mut diagnostic: Value, path: &Path, span: Option<(usize, usize)>) -> Value {
    if diagnostic.get("file").is_none() {
        diagnostic["file"] = json!(path.to_string_lossy());
        if let Some((start, end)) = span {
            diagnostic["start"] = json!(start);
            diagnostic["end"] = json!(end);
        }
    }
    diagnostic
}

/// Only test modules may import test modules.
fn test_only(from: &Path, to: &Path) -> Result<()> {
    if !is_test_source(from)
        && (test_spelling(to) || to.canonicalize().is_ok_and(|p| test_spelling(&p)))
    {
        return Err(error(
            "KS_TEST_ONLY",
            "Only .test.kscript files can import test modules",
        ));
    }
    Ok(())
}

/// One copy of the sort, about 6 KB, for every list of JSON values.
#[inline(never)]
pub(crate) fn sort_values(
    items: &mut [Value],
    compare: &mut dyn FnMut(&Value, &Value) -> std::cmp::Ordering,
) {
    items.sort_by(compare);
}

fn denied() -> Value {
    error(
        "KS_IMPORT_PATH",
        "Expected a local path inside the package without links",
    )
}

pub(crate) fn regular(path: &Path) -> Result<fs::Metadata> {
    let meta = path.symlink_metadata().map_err(|_| denied())?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(denied());
        }
    }
    if meta.is_symlink() || !(meta.is_dir() || meta.is_file()) {
        return Err(denied());
    }
    Ok(meta)
}

pub(crate) fn has_manifest(dir: &Path) -> Result<bool> {
    match dir.join(MANIFEST).symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(_) => Err(denied()),
    }
}

fn read(path: &Path, budget: &mut u64) -> Result<String> {
    let meta = regular(path)?;
    if !meta.is_file() {
        return Err(denied());
    }
    let limit = || error("KS_MODULE_LIMIT", "Module graph exceeds size limit");
    if meta.len() > *budget {
        return Err(limit());
    }
    let mut text = String::new();
    fs::File::open(path)
        .and_then(|f| f.take(*budget + 1).read_to_string(&mut text))
        .map_err(|_| error("KS_INPUT", "Cannot read UTF-8 source"))?;
    *budget = budget.checked_sub(text.len() as u64).ok_or_else(limit)?;
    Ok(text)
}

// Manifest paths always descend. A source can also use ../ up to its
// own package root. Reject Windows drive prefixes and alternate streams
// on every host so an accepted import stays portable.
/// The manifest key that `main` and `paths` replaced.
const RENAMED_ENTRY_KEY: &str = "app";

fn local_path(path: &str) -> bool {
    path.len() <= 1024
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !part.contains([':', '\\'])
                && !part.chars().any(char::is_control)
        })
}

fn resolve_path(owner: &Package, mut dir: &Path, mut spec: &str, package: bool) -> Result<PathBuf> {
    if !package {
        while let Some(rest) = spec.strip_prefix("../") {
            if dir == owner.root {
                return Err(denied());
            }
            dir = dir.parent().ok_or_else(denied)?;
            spec = rest;
        }
    }
    let spec = spec.strip_prefix("./").unwrap_or(spec);
    if !local_path(spec) || (!package && !spec.ends_with(".kscript")) {
        return Err(denied());
    }
    let mut path = dir.to_owned();
    let mut parts = spec.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        if (!package || parts.peek().is_some()) && owner.dependency_roots.contains(&path) {
            return Err(denied());
        }
        if parts.peek().is_some() {
            if !regular(&path)?.is_dir() || has_manifest(&path)? {
                return Err(denied());
            }
        } else if package && !regular(&path)?.is_dir() {
            return Err(denied());
        }
    }
    Ok(path)
}

struct Package {
    manifest: Option<Rc<Value>>,
    name: Option<String>,
    root: PathBuf,
    entry: PathBuf,
    dependencies: BTreeMap<String, Dependency>,
    dependency_roots: BTreeSet<PathBuf>,
    parts: Vec<PathBuf>,
    has_commands: bool,
    // F23: `paths` names a folder for each folder a library declares.
    paths: BTreeMap<String, String>,
    // F23: the folders a library asks the application to load.
    folders: Vec<String>,
}

type Labels = BTreeSet<String>;

struct Dependency {
    tool_version: Option<String>,
    service: bool,
    listen: bool,
    #[cfg(feature = "host")]
    grants: Grants,
    // Only source libraries have a local path. Tools never enter a source graph.
    path: Option<String>,
    labels: Labels,
    pin: Option<Value>,
}

impl Dependency {
    /// Declared as `{"shared": true}`: the application chooses the package.
    fn shared(&self) -> bool {
        self.path.is_none() && self.tool_version.is_none()
    }

    fn dev_only(&self) -> bool {
        self.labels
            .iter()
            .any(|label| matches!(label.as_str(), "dev" | "local" | "ci"))
    }

    fn parse(id: &str, value: &Value, dev: bool, application: bool) -> Result<Self> {
        let fields = value.as_object().ok_or_else(manifest_error)?;
        let shared = fields.get("shared");
        let service = fields.get("service");
        let listen = fields.get("listen");
        #[cfg(feature = "host")]
        let grants = match fields.get("host") {
            None => Grants::default(),
            Some(v)
                if application && fields.contains_key("path") && !id.starts_with("kscript/") =>
            {
                Grants::parse(v)?
            }
            Some(_) => return Err(manifest_error()),
        };
        if shared.is_some_and(|v| v != true || application || !identity(id))
            || [service, listen]
                .into_iter()
                .flatten()
                .any(|v| v != true || !application || !fields.contains_key("path"))
        {
            return Err(manifest_error());
        }
        let explicit = fields.get("labels");
        let pin = fields.get("pin");
        if let Some(v) = pin
            && (!fields.contains_key("path")
                || !application
                || v.as_object().is_none_or(|o| o.len() != 3)
                || v["version"]
                    .as_str()
                    .is_none_or(|s| crate::version::Version::parse(s).is_err())
                || !["manifestSha256", "sourceSha256"].iter().all(|k| {
                    v[k].as_str()
                        .is_some_and(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
                }))
        {
            return Err(manifest_error());
        }
        #[cfg(feature = "host")]
        let extra = usize::from(grants.any());
        #[cfg(not(feature = "host"))]
        let extra = 0;
        if fields.len()
            != 1 + extra
                + usize::from(explicit.is_some())
                + usize::from(pin.is_some())
                + usize::from(service.is_some())
                + usize::from(listen.is_some())
        {
            return Err(manifest_error());
        }
        let mut labels = match explicit {
            Some(values) => parse_labels(values).ok_or_else(manifest_error)?,
            None => Labels::new(),
        };
        if dev {
            labels.extend(DEV_LABELS.map(str::to_owned));
        }
        let source_mcp = application && id == MCP && fields.contains_key("path");
        let path = if shared.is_some() {
            None
        } else if (matches!(id, MCP | FMT) && !source_mcp)
            || (application
                && matches!(
                    id,
                    "kscript/lsp" | "kscript/debug" | "kscript/ide" | "kscript/test"
                )
                && fields.contains_key("version"))
        {
            if !application
                || (value["version"] != TOOL_VERSION
                    && !(matches!(id, "kscript/lsp" | "kscript/ide")
                        && matches!(
                            value["version"].as_str(),
                            Some("0.2.0" | "0.3.0" | "0.3.1" | "0.3.2")
                        )))
            {
                return Err(manifest_error());
            }
            if explicit.is_none() {
                let defaults = if id == FMT { FMT_LABELS } else { DEV_LABELS };
                labels.extend(defaults.map(str::to_owned));
            }
            None
        } else {
            if source_mcp {
                labels.extend(DEV_LABELS.map(str::to_owned));
            } else if !identity(id) {
                return Err(manifest_error());
            }
            let path = value["path"].as_str().ok_or_else(manifest_error)?;
            let path = path.strip_prefix("./").unwrap_or(path);
            if !local_path(path) {
                return Err(denied());
            }
            Some(path.to_owned())
        };
        Ok(Self {
            path,
            labels,
            pin: pin.cloned(),
            service: service.is_some(),
            listen: listen.is_some(),
            #[cfg(feature = "host")]
            grants,
            tool_version: value["version"].as_str().map(str::to_owned),
        })
    }
}

fn identifier_part(part: &str) -> bool {
    !part.is_empty()
        && !part.starts_with('-')
        && !part.ends_with('-')
        && part
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn identity(name: &str) -> bool {
    let Some((owner, package)) = name.split_once('/') else {
        return false;
    };
    !matches!(name, MCP | FMT)
        && owner != "std"
        && identifier_part(owner)
        && identifier_part(package)
}

fn parse_labels(value: &Value) -> Option<Labels> {
    let mut labels = Labels::new();
    for label in value.as_array()? {
        let text = label.as_str()?;
        if !identifier_part(text) || !labels.insert(text.to_owned()) {
            return None;
        }
    }
    Some(labels)
}

// serde_json keeps the last occurrence of a repeated key. Count object
// members before and after decoding to catch even differently escaped keys.
fn member_count(text: &str) -> usize {
    let mut quoted = false;
    let mut bytes = text.bytes();
    let mut count = 0;
    while let Some(b) = bytes.next() {
        match b {
            b'\\' if quoted => {
                bytes.next();
            }
            b'"' => quoted = !quoted,
            b':' if !quoted => count += 1,
            _ => {}
        }
    }
    count
}

// A script selected by a manifest must share its directory, package and lock.
fn script_name(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|s| local_path(s) && !s.contains('/') && s.ends_with(".kscript"))
}

fn command_spec(value: &Value) -> bool {
    let function = |v: &Value| {
        v.as_str().is_some_and(|s| {
            !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        })
    };
    function(value)
        || (value.as_object().is_some_and(|m| m.len() == 4)
            && function(&value["handler"])
            && function(&value["export"])
            && script_name(&value["file"])
                .and_then(|s| s.strip_suffix(".kscript"))
                .is_some_and(local_path)
            && value["option"]
                .as_str()
                .and_then(|s| s.strip_prefix("--"))
                .is_some_and(|s| {
                    identifier_part(s)
                        && !matches!(
                            s,
                            "list" | "lock" | "plan" | "exec" | "pass-env" | "json" | "locked"
                        )
                }))
}

/// Fails with `KS_PACKAGE_VERSION` when this compiler is outside a library's
/// `"kscript"` range. The diagnostic carries both versions as data.
pub(crate) fn compiler_meets(range: &str) -> Result<()> {
    let compiler = env!("CARGO_PKG_VERSION");
    let current = crate::version::Version::parse(compiler).map_err(|_| manifest_error())?;
    match current.satisfies(range) {
        Ok(true) => Ok(()),
        Ok(false) => {
            let mut diagnostic = error(
                "KS_PACKAGE_VERSION",
                "This library requires a different KScript compiler",
            );
            diagnostic["required"] = json!(range);
            diagnostic["compiler"] = json!(compiler);
            Err(diagnostic)
        }
        Err(_) => Err(manifest_error()),
    }
}

fn manifest_error() -> Value {
    error(
        "KS_MANIFEST",
        "Invalid local kscript.json or unsupported fields",
    )
}

// Contract files are separate sources. They may only declare types and
// cannot import code, acquire host privileges or execute at package load.
pub(crate) fn part_names(manifest: &Value) -> Result<Vec<&str>> {
    let Some(value) = manifest.get("parts") else {
        return Ok(Vec::new());
    };
    let names = value
        .as_array()
        .filter(|v| !v.is_empty() && v.len() <= 32)
        .ok_or_else(manifest_error)?;
    let mut parts = Vec::new();
    for name in names {
        let name = name.as_str().ok_or_else(manifest_error)?;
        let stem = name
            .strip_prefix("src/")
            .and_then(|s| s.strip_suffix(".kscript"))
            .ok_or_else(manifest_error)?;
        if !identifier_part(stem) || stem == "index" || parts.contains(&name) {
            return Err(manifest_error());
        }
        parts.push(name);
    }
    Ok(parts)
}

fn package_digest(entry: &str, parts: &[String]) -> String {
    if parts.is_empty() {
        return digest(entry);
    }
    let mut hashes = digest(entry);
    for part in parts {
        hashes.push_str(&digest(part));
    }
    digest(&hashes)
}

impl Package {
    fn empty(root: PathBuf, entry: PathBuf) -> Self {
        Self {
            manifest: None,
            name: None,
            root,
            entry,
            dependencies: BTreeMap::new(),
            dependency_roots: BTreeSet::new(),
            has_commands: false,
            paths: BTreeMap::new(),
            folders: Vec::new(),
            parts: Vec::new(),
        }
    }

    fn load(root: PathBuf, expected: Option<&str>, entry: PathBuf) -> Result<Self> {
        let mut package = Self::empty(root, entry);
        if expected.is_none() {
            // The user-wide installation can be absent. Never follow a link
            // in place of the project directory to read or publish a selection.
            match package.root.symlink_metadata() {
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(package),
                Ok(_) if regular(&package.root)?.is_dir() => {}
                _ => return Err(denied()),
            }
            if !has_manifest(&package.root)? {
                return Ok(package);
            }
        }
        let path = package.root.join(MANIFEST);
        let text = read(&path, &mut (64 * 1024)).map_err(|e| at(e, &path, None))?;
        package
            .validate(&text, expected)
            .map_err(|e| match e.get("start") {
                None if e["code"] == "KS_MANIFEST" && e.get("reason").is_none() => {
                    let check = |text: &str| {
                        let mut again = Self::empty(package.root.clone(), package.entry.clone());
                        again.validate(text, expected)
                    };
                    manifest::explain(&text, expected.is_some(), check)
                }
                _ => e,
            })
            .map_err(|e| at(e, &path, None))?;
        Ok(package)
    }

    fn validate(&mut self, text: &str, expected: Option<&str>) -> Result<()> {
        let data: Value = serde_json::from_str(text).map_err(|_| manifest_error())?;
        let fields = data.as_object().ok_or_else(manifest_error)?;
        // The older entry key is renamed, never half-supported.
        if fields.contains_key(RENAMED_ENTRY_KEY) {
            return Err(error(
                "KS_RENAMED",
                "kscript.json no longer has app: use a top-level main and paths",
            ));
        }
        if data["schemaVersion"] != 1
            || fields.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "schemaVersion"
                        | "name"
                        | "version"
                        | "kind"
                        | "main"
                        | "paths"
                        | "folders"
                        | "exports"
                        | "parts"
                        | "dependencies"
                        | "devDependencies"
                        | "capabilities"
                        | "commands"
                        | "http"
                        | "settings"
                        | "environments"
                        | "kscript"
                )
            })
            || member_count(text) != member_count(&data.to_string())
            || ["http", "settings", "environments"]
                .iter()
                .any(|k| fields.contains_key(*k) && (!cfg!(feature = "host") || expected.is_some()))
            || (expected.is_some() && fields.contains_key("devDependencies"))
            || fields.get("capabilities").is_some_and(|v| v != &json!([]))
        {
            return Err(manifest_error());
        }
        if let Some(range) = fields.get("kscript") {
            // Only a library states the compilers it needs. Check before any
            // dependency or source is read so an unmet range changes nothing.
            let range = range
                .as_str()
                .filter(|r| expected.is_some() && (1..=256).contains(&r.len()))
                .ok_or_else(manifest_error)?;
            compiler_meets(range)?;
        }
        if let Some(main) = fields.get("main") {
            if expected.is_some() {
                return Err(manifest_error());
            }
            let main = script_name(main).ok_or_else(manifest_error)?;
            if cfg!(feature = "host") && self.entry.as_os_str().is_empty() {
                self.entry = self.root.join(main);
            }
        }
        if let Some(folders) = fields.get("folders") {
            let list = folders
                .as_array()
                .filter(|l| expected.is_some() && l.len() <= 8);
            for f in list.ok_or_else(manifest_error)? {
                let f = f
                    .as_str()
                    .filter(|f| identifier_part(f) && f.len() <= 64)
                    .ok_or_else(manifest_error)?;
                // These names already mean something to the project.
                if self.folders.iter().any(|g| g == f)
                    || matches!(
                        f,
                        "routes" | "policies" | "bootstrap" | "tests" | "src" | "libraries"
                    )
                {
                    return Err(manifest_error());
                }
                self.folders.push(f.to_owned());
            }
        }
        if let Some(paths) = fields.get("paths") {
            let paths = paths.as_object().ok_or_else(manifest_error)?;
            if expected.is_some() || paths.len() > 32 {
                return Err(manifest_error());
            }
            for (name, dir) in paths {
                let dir = dir.as_str().filter(|d| {
                    local_path(d)
                        && !d.starts_with("..")
                        && !d.split('/').any(|p| p == ".." || p == ".")
                });
                let Some(dir) = dir else {
                    return Err(manifest_error());
                };
                if !identifier_part(name) || name.len() > 64 {
                    return Err(manifest_error());
                }
                self.paths.insert(name.clone(), dir.to_owned());
            }
        }
        self.has_commands = fields.contains_key("commands");
        if let Some(entries) = fields.get("commands") {
            let commands = entries.as_object().ok_or_else(manifest_error)?;
            if expected.is_none()
                || commands.is_empty()
                || commands.len() > 32
                || commands
                    .iter()
                    .any(|(key, v)| !identifier_part(key) || key.len() > 64 || !command_spec(v))
            {
                return Err(manifest_error());
            }
        }
        let name = data["name"].as_str();
        if fields.contains_key("name")
            && !name.is_some_and(identity)
            && !(name == Some(MCP) && expected == Some(MCP))
        {
            return Err(manifest_error());
        }
        self.name = name.map(str::to_owned);
        #[cfg_attr(not(feature = "host"), allow(unused_mut))]
        let mut info = json!({"name":name,"version":data["version"],"sha256":digest(&manifest::pinned(text, &data))});
        // A build without `host` refuses `http` above as an unknown field.
        #[cfg(feature = "host")]
        if let Some(policy) = fields.get("http") {
            // Only the root application may loosen HTTP policy. A dependency
            // manifest that declares it is refused above, never ignored.
            let mut policy = policy.clone();
            if let Some(port) = policy.as_object_mut().and_then(|p| p.remove("port")) {
                if !environment::port(&port) {
                    return Err(manifest_error());
                }
                info["port"] = port;
            }
            if !http_policy(&policy) {
                return Err(manifest_error());
            }
            if policy.as_object().is_some_and(|p| !p.is_empty()) || info.get("port").is_none() {
                info["httpPolicy"] = policy;
            }
        }
        #[cfg(feature = "host")]
        for (key, valid) in [
            ("settings", Value::is_object as fn(&Value) -> bool),
            ("environments", environment::declared),
        ] {
            if let Some(value) = fields.get(key) {
                if !valid(value) {
                    return Err(manifest_error());
                }
                info[key] = value.clone();
            }
        }
        self.manifest = Some(Rc::new(info));
        if expected.is_some() || fields.contains_key("version") {
            let version = data["version"].as_str().ok_or_else(manifest_error)?;
            if version.starts_with(['v', 'V']) || crate::version::Version::parse(version).is_err() {
                return Err(manifest_error());
            }
        }
        for (field, dev) in [("dependencies", false), ("devDependencies", true)] {
            let Some(deps) = fields.get(field) else {
                continue;
            };
            for (id, declaration) in deps.as_object().ok_or_else(manifest_error)? {
                let dependency = Dependency::parse(id, declaration, dev, expected.is_none())?;
                if self.dependencies.contains_key(id) {
                    return Err(manifest_error());
                }
                if let Some(path) = &dependency.path
                    && !self.dependency_roots.insert(self.root.join(path))
                {
                    return Err(denied());
                }
                self.dependencies.insert(id.clone(), dependency);
            }
        }
        // Reserve labelled roots even when absent or omitted. A second package
        // cannot reach inside one or make its own root contain one.
        for dep in self
            .dependencies
            .values()
            .filter(|dep| !dep.labels.is_empty())
        {
            let Some(path) = &dep.path else { continue };
            let root = self.root.join(path);
            if root
                .ancestors()
                .skip(1)
                .any(|p| self.dependency_roots.contains(p))
                || self
                    .dependency_roots
                    .range(root.clone()..)
                    .nth(1)
                    .is_some_and(|other| other.starts_with(&root))
            {
                return Err(denied());
            }
        }
        if let Some(id) = expected {
            if name != Some(id) || data["kind"] != "library" {
                return Err(error(
                    "KS_PACKAGE_ID",
                    "Expected the declared library identity",
                ));
            }
            let exports = data["exports"]
                .as_object()
                .filter(|e| e.len() == 1)
                .ok_or_else(manifest_error)?;
            let export = exports
                .get(".")
                .and_then(Value::as_str)
                .ok_or_else(manifest_error)?;
            self.entry = resolve_path(self, &self.root, export, false)?;
            for part in part_names(&data)? {
                let path = resolve_path(self, &self.root, part, false)?;
                if path == self.entry {
                    return Err(manifest_error());
                }
                self.parts.push(path);
            }
        } else if fields.contains_key("exports")
            || fields.contains_key("parts")
            || fields.get("kind").is_some_and(|k| k != "application")
        {
            return Err(manifest_error());
        }
        Ok(())
    }

    // Only a deliberate lib get may replace a stale selection. Always check
    // its complete schema before writing, including on a refresh.
    fn selection(&self, refresh: bool) -> Result<Labels> {
        let path = self.root.join(SELECTION);
        if !lock_exists(&path)? {
            return Ok(Labels::new());
        }
        let invalid = || at(error("KS_LOCK", "Invalid kscript.libs.lock"), &path, None);
        let text = read(&path, &mut (64 * 1024))?;
        let data: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
        let hash = data["manifestSha256"].as_str().ok_or_else(invalid)?;
        if data["schemaVersion"] != 1
            || data.as_object().is_none_or(|fields| {
                fields.len() != 3 + usize::from(fields.contains_key("packages"))
            })
            || member_count(&text) != member_count(&data.to_string())
            || hash.len() != 64
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(invalid());
        }
        if !refresh {
            let pins = self.dependencies.iter();
            let pins = ordered(pins.filter_map(|(id, dep)| Some((id, dep.pin.as_ref()?))));
            if (!pins.is_empty() && data["packages"] != json!(pins))
                || (pins.is_empty() && data.get("packages").is_some())
            {
                return Err(invalid());
            }
        }
        let omit = parse_labels(&data["omit"]).ok_or_else(invalid)?;
        if !refresh && !self.manifest.as_ref().is_some_and(|m| m["sha256"] == hash) {
            return Err(at(
                error(
                    "KS_LOCK_DRIFT",
                    "Project manifest changed. Review it and run lib get again.",
                ),
                &path,
                None,
            ));
        }
        Ok(omit)
    }
}

/// Verify the tool declaration without loading any source libraries.
pub fn require_mcp(root: &Path) -> Result<()> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let omit = app.selection(false)?;
    if app
        .dependencies
        .get(MCP)
        .is_some_and(|dep| dep.path.is_none() && dep.labels.is_disjoint(&omit))
    {
        return Ok(());
    }
    Err(at(
        error(
            "KS_MCP_DEPENDENCY",
            "Declare kscript/mcp version 0.1.0 and include it in the library selection",
        ),
        &root.join(MANIFEST),
        None,
    ))
}

// Selecting a package never allows project code to replace a tool executable.
pub fn check_tool(root: &Path, id: &str, code: &str) -> Result<()> {
    // Package maintainers can run developer commands from a library root.
    // This does not enable a library to replace a tool or declare its grants.
    if has_manifest(root)? && regular(root)?.is_dir() {
        let text = read(&root.join(MANIFEST), &mut 65536)?;
        let manifest: Value = serde_json::from_str(&text).map_err(|_| manifest_error())?;
        if manifest["kind"] == "library" {
            let name = manifest["name"].as_str().ok_or_else(manifest_error)?;
            Package::load(root.to_owned(), Some(name), PathBuf::new())?.selection(false)?;
            return Ok(());
        }
    }
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let omit = app.selection(false)?;
    let selected = match app.dependencies.get(id) {
        Some(dep) => dep.labels.is_disjoint(&omit),
        None => !DEV_LABELS.iter().any(|label| omit.contains(*label)),
    };
    if !selected {
        return Err(error(
            code,
            "Library selection excludes the requested developer tool",
        ));
    }
    Ok(())
}

/// The standalone formatter is available without a project declaration.
/// A project can still exclude it by its default or explicitly declared labels.
pub fn check_fmt(root: &Path) -> Result<()> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let omit = app.selection(false)?;
    let selected = match app.dependencies.get(FMT) {
        Some(dep) => dep.labels.is_disjoint(&omit),
        None => !FMT_LABELS.iter().any(|label| omit.contains(*label)),
    };
    if !selected {
        return Err(error(
            "KS_FMT_OMITTED",
            "Library selection excludes kscript/fmt",
        ));
    }
    Ok(())
}

/// Validate the selected local packages before publishing any new selection.
/// No application entry point, network, package scripts or executable tools
/// are needed to check the manifests and exported sources.
pub fn lib_get(root: &Path, omit: &[String]) -> Result<Value> {
    if omit.iter().any(|label| !identifier_part(label)) {
        return Err(error(
            "KS_LABEL",
            "Use lowercase letters, digits and interior hyphens in labels",
        ));
    }
    let app = Rc::new(Package::load(root.to_owned(), None, PathBuf::new())?);
    let manifest = app
        .manifest
        .as_ref()
        .ok_or_else(|| at(manifest_error(), &root.join(MANIFEST), None))?;
    app.selection(true)?;
    let omit: Labels = distinct(omit.iter().cloned());
    let mut lock = json!({"schemaVersion":1,"manifestSha256":manifest["sha256"],"omit":omit});
    let pins = app.dependencies.iter();
    let pins = ordered(pins.filter_map(|(id, dep)| Some((id, dep.pin.as_ref()?))));
    if !pins.is_empty() {
        lock["packages"] = json!(pins);
    }
    let text = serde_json::to_string_pretty(&lock).unwrap() + "\n";
    if text.len() > 64 * 1024 {
        return Err(error("KS_LOCK", "Library selection too large"));
    }
    let mut graph = Graph::new(&app, omit, true, None);
    let mut queue = VecDeque::from([(Rc::clone(&app), 0)]);
    let mut queued = BTreeSet::new();
    let mut selected = BTreeSet::new();
    let mut omitted = BTreeSet::new();
    while let Some((owner, depth)) = queue.pop_front() {
        for (id, dep) in &owner.dependencies {
            if graph.omitted(id, dep) {
                omitted.insert(id.clone());
                continue;
            }
            selected.insert(id.clone());
            if dep.tool_version.is_some() {
                continue;
            }
            let library = graph.library(&owner, id)?;
            // Visit a library as an import, never as an application. The same
            // graph accounts for shared imports only once across all roots.
            graph.visit(&library, library.entry.clone(), depth + 1)?;
            if queued.insert(id.clone()) {
                queue.push_back((library, depth + 1));
            }
        }
    }
    if !selected.is_disjoint(&omitted) {
        return Err(error(
            "KS_PACKAGE_CONFLICT",
            "Conflicting library selections for the same package identity",
        ));
    }
    commit_lock(&root.join(SELECTION), &text)?;
    lock["selected"] = json!(selected);
    lock["omitted"] = json!(omitted);
    Ok(lock)
}

struct Graph<'a> {
    app: &'a Package,
    omit: Labels,
    dev: bool,
    partial: Option<Vec<Stmt>>,
    /// Source text for an entry that is not a file (`kscript test` examples).
    text: Option<String>,
    modules: Vec<Module>,
    // A pending index marks the current DFS chain, distinguishing cycles
    // from a shared dependency that has already been parsed.
    seen: BTreeMap<PathBuf, Option<usize>>,
    packages: BTreeMap<String, Rc<Package>>,
    budget: u64,
    // The next module visited is a route file an `app` block lists, which
    // may hold one top-level block.
    #[cfg(feature = "host")]
    part: bool,
    // The part is a listed routes file: only it may import one.
    #[cfg(feature = "host")]
    route_part: bool,
    // Listed routes files: only the application and other routes files import them.
    #[cfg(feature = "host")]
    routes: BTreeSet<usize>,
}

impl<'a> Graph<'a> {
    fn new(app: &'a Rc<Package>, omit: Labels, dev: bool, partial: Option<Vec<Stmt>>) -> Self {
        let mut packages = BTreeMap::new();
        if let Some(name) = &app.name {
            packages.insert(name.clone(), Rc::clone(app));
        }
        Self {
            app,
            omit,
            dev,
            partial,
            text: None,
            modules: Vec::new(),
            seen: BTreeMap::new(),
            packages,
            budget: MAX_BYTES,
            #[cfg(feature = "host")]
            part: false,
            #[cfg(feature = "host")]
            route_part: false,
            #[cfg(feature = "host")]
            routes: BTreeSet::new(),
        }
    }

    fn import(
        &mut self,
        package: &Package,
        from: &Path,
        spec: &str,
        depth: usize,
    ) -> Result<usize> {
        if spec.starts_with("./") || spec.starts_with("../") {
            let path = resolve_path(package, from.parent().ok_or_else(denied)?, spec, false)?;
            return self.visit(package, path, depth);
        }
        let dependency = self.library(package, spec)?;
        self.visit(&dependency, dependency.entry.clone(), depth)
    }

    // An application exclusion follows the identity, even if a nested
    // manifest declares another copy of the package under a different path.
    fn omitted(&self, id: &str, dep: &Dependency) -> bool {
        !dep.labels.is_disjoint(&self.omit)
            || self
                .app
                .dependencies
                .get(id)
                .is_some_and(|root| !root.labels.is_disjoint(&self.omit))
    }

    fn library(&mut self, package: &Package, spec: &str) -> Result<Rc<Package>> {
        let unavailable = || {
            error(
                "KS_IMPORT",
                "Expected a declared dependency in this environment or a relative .kscript file",
            )
        };
        let dep = package.dependencies.get(spec).ok_or_else(unavailable)?;
        if self.omitted(spec, dep) {
            return Err(error(
                "KS_IMPORT",
                "Library excluded by lib get. Review the omitted labels.",
            ));
        }
        // A dev command may share another explicitly selected dev command.
        // Ordinary libraries cannot promote a dev-only identity to runtime.
        let nested = package.root != self.app.root;
        let shared = nested && dep.shared();
        if dep.dev_only() && !self.dev {
            return Err(unavailable());
        }
        if nested
            && self
                .app
                .dependencies
                .get(spec)
                .is_some_and(Dependency::dev_only)
        {
            let command = self.dev
                && shared
                && package.has_commands
                && package
                    .name
                    .as_ref()
                    .and_then(|id| self.app.dependencies.get(id))
                    .is_some_and(|owner| {
                        owner.dev_only()
                            && owner
                                .path
                                .as_ref()
                                .is_some_and(|p| self.app.root.join(p) == package.root)
                    });
            if !command {
                return Err(unavailable());
            }
            let selected = self.library(self.app, spec)?;
            if !selected.has_commands {
                return Err(unavailable());
            }
            return Ok(selected);
        }
        // Re-use the root path, pin, labels and identity checks.
        if shared {
            return self.library(self.app, spec);
        }
        let path = dep.path.as_ref().ok_or_else(unavailable)?;
        let root = resolve_path(package, &package.root, path, true)?;
        if let Some(loaded) = self.packages.get(spec) {
            if loaded.root != root {
                return Err(error(
                    "KS_PACKAGE_CONFLICT",
                    "Package resolves to multiple locations",
                ));
            }
            return Ok(Rc::clone(loaded));
        }
        let loaded = Rc::new(Package::load(root, Some(spec), PathBuf::new())?);
        if let Some(pin) = self.app.dependencies.get(spec).and_then(|d| d.pin.as_ref()) {
            let manifest = loaded.manifest.as_ref().ok_or_else(manifest_error)?;
            if manifest["sha256"] != pin["manifestSha256"] || manifest["version"] != pin["version"]
            {
                return Err(error(
                    "KS_LOCK_DRIFT",
                    "Installed package manifest differs from the selected version",
                ));
            }
        }
        self.packages.insert(spec.to_owned(), Rc::clone(&loaded));
        Ok(loaded)
    }

    fn visit(&mut self, package: &Package, path: PathBuf, depth: usize) -> Result<usize> {
        #[cfg(feature = "host")]
        let part = std::mem::take(&mut self.part);
        #[cfg(feature = "host")]
        let route_part = std::mem::take(&mut self.route_part);
        if let Some(id) = self.seen.get(&path) {
            return id.ok_or_else(|| error("KS_IMPORT_CYCLE", "Cyclic module import"));
        }
        let id = self.modules.len();
        if depth > 32 || id >= 256 {
            return Err(error(
                "KS_MODULE_LIMIT",
                "Too many modules or imports too deeply nested",
            ));
        }
        let source = match self.text.take() {
            Some(text) => text,
            None => read(&path, &mut self.budget)?,
        };
        let mut parts = Vec::new();
        if path == package.entry {
            for file in &package.parts {
                parts.push(read(file, &mut self.budget).map_err(|e| at(e, file, None))?);
            }
        }
        if path == package.entry
            && let Some(pin) = package
                .name
                .as_ref()
                .and_then(|id| self.app.dependencies.get(id))
                .and_then(|dep| dep.pin.as_ref())
            && package_digest(&source, &parts) != pin["sourceSha256"]
        {
            return Err(error(
                "KS_LOCK_DRIFT",
                "Installed package source differs from the selected version",
            ));
        }
        let mut stmts = if let Some(stmts) = self.partial.take() {
            stmts
        } else {
            syntax::parse_source(&source, is_test_source(&path)).map_err(|e| at(e, &path, None))?
        };
        let mut manifest = package.manifest.clone();
        let mut part_starts = Vec::new();
        if !parts.is_empty() {
            let mut hashes = BTreeMap::new();
            for (file, text) in package.parts.iter().zip(&parts) {
                let declarations =
                    syntax::parse_source(text, false).map_err(|e| at(e, file, None))?;
                if let Some(stmt) = code_in(&declarations) {
                    let code = match stmt.kind {
                        S::Reexport { .. } => "KS_REEXPORT",
                        _ => "KS_MODULE_BODY",
                    };
                    return Err(at(
                        error(
                            code,
                            "Contract files may only declare types, interfaces, enums and constants",
                        ),
                        file,
                        Some(stmt),
                    ));
                }
                hashes.insert(file.file_name().unwrap().to_string_lossy(), digest(text));
                part_starts.push((stmts.len(), file.clone()));
                stmts.extend(declarations);
            }
            Rc::make_mut(manifest.as_mut().unwrap())["parts"] = json!(hashes);
        }
        let library = !std::ptr::eq(package, self.app) && path == package.entry;
        let shared = |id: &str| package.dependencies.get(id).is_some_and(Dependency::shared);
        let entry = part_starts.first().map_or(stmts.len(), |p| p.0);
        let members = members::offered(library, shared, &path, &source, &stmts, entry)?;
        let contracts: Vec<_> = package.parts.iter().cloned().zip(parts).collect();
        // Only the precise package entry at the application's chosen local path
        // can hold a delegation. Never inherit it in a relative source file.
        let direct = package
            .name
            .as_ref()
            .filter(|_| path == package.entry)
            .and_then(|name| self.app.dependencies.get(name))
            .filter(|d| {
                d.path
                    .as_ref()
                    .is_some_and(|p| self.app.root.join(p) == package.root)
            });
        let service_access = direct.is_some_and(|d| d.service);
        let listen_access = direct.is_some_and(|d| d.listen);
        #[cfg(feature = "host")]
        let grants = direct.map(|d| d.grants.clone()).unwrap_or_default();
        #[cfg(feature = "host")]
        if grants.any()
            && let Some(info) = manifest.as_mut()
        {
            Rc::make_mut(info)["hostDelegated"] = json!(grants.names());
        }
        if service_access && let Some(info) = manifest.as_mut() {
            Rc::make_mut(info)["serviceDelegated"] = json!(true);
        }
        if listen_access && let Some(info) = manifest.as_mut() {
            Rc::make_mut(info)["listenDelegated"] = json!(true);
        }
        self.seen.insert(path.clone(), None);
        self.modules.push(Module {
            dev: self.dev,
            part_starts,
            manifest,
            local: std::ptr::eq(package, self.app),
            #[cfg(feature = "lsp")]
            pinned: self.app.dependencies.values().any(|dep| {
                dep.pin.is_some()
                    && dep
                        .path
                        .as_ref()
                        .is_some_and(|p| path.starts_with(self.app.root.join(p)))
            }),
            #[cfg(feature = "lsp")]
            parts: contracts.clone(),
            #[cfg(feature = "lsp")]
            listed: Vec::new(),
            #[cfg(feature = "host")]
            service_access,
            #[cfg(feature = "host")]
            listen_access,
            #[cfg(feature = "host")]
            grants,
            path: path.clone(),
            source,
            imports: BTreeMap::new(),
            named: BTreeMap::new(),
            members,
            #[cfg(feature = "host")]
            brought: vec![],
            stmts: Vec::new(),
        });
        let mut imports = BTreeMap::new();
        let mut targets = BTreeSet::new();
        for stmt in &stmts {
            let here = |e| at(e, &path, Some(stmt));
            if let S::Import {
                path: spec, alias, ..
            } = &stmt.kind
            {
                let duplicate = || {
                    here(error(
                        "KS_DUPLICATE_IMPORT",
                        "Repeated import or module alias",
                    ))
                };
                if imports.contains_key(alias) {
                    return Err(duplicate());
                }
                if syntax::money_literal(alias) {
                    // An expression would read the literal, never this alias.
                    return Err(here(error("KS_DUPLICATE", "Reserved for a money literal")));
                }
                let target = self.import(package, &path, spec, depth + 1).map_err(here)?;
                // The file system may fold more than ASCII case, so also
                // check the name the imported file has on disk.
                test_only(&path, &self.modules[target].path).map_err(here)?;
                // Application rights never reach a listed routes file's
                // callers, so a policies file cannot borrow them.
                #[cfg(feature = "host")]
                if !route_part && self.routes.contains(&target) {
                    return Err(here(error("KS_BOOTSTRAP", "Invalid bootstrap block")));
                }
                if !targets.insert(target) {
                    return Err(duplicate());
                }
                imports.insert(alias.clone(), target);
            }
        }
        self.members(id, &path, &mut stmts, &mut imports, &contracts, depth)?;
        #[cfg(feature = "host")]
        let mut block = false;
        for stmt in &stmts {
            let here = |e| at(e, &path, Some(stmt));
            match &stmt.kind {
                S::Import { .. } | S::Reexport { .. } => {}
                S::Fn(_) | S::Type(_) | S::AddOn(_) | S::Constant { .. } => {}
                // A view that is not exported is still only a function.
                S::Bind { value, .. } if views_block(value) => {}
                #[cfg(feature = "host")]
                S::Expr(e) if part && matches!(e.kind, E::Scope(..)) && !block => block = true,
                // A policy block (F16 B) only names functions, so an imported
                // module may hold it.
                #[cfg(feature = "host")]
                S::Expr(e) | S::Bind { value: e, .. } if self.opens_members(&imports, e) => {}
                _ if depth != 0 => {
                    return Err(here(error(
                        "KS_MODULE_BODY",
                        "Imported modules may only declare functions, types, exported constants and imports",
                    )));
                }
                _ => {}
            }
        }
        #[cfg(feature = "host")]
        if depth == 0 {
            self.app_parts(package, id, &path, &mut stmts, &mut imports, &mut targets)?;
            self.folder_parts(package, &path, &mut imports, &mut targets)?;
        }
        self.modules[id].stmts = stmts;
        self.modules[id].imports = imports;
        self.seen.insert(path, Some(id));
        Ok(id)
    }

    /// Whether `e` is a block of a library with a `member` hook (F16 B).
    #[cfg(feature = "host")]
    fn opens_members(&self, imports: &BTreeMap<String, usize>, e: &syntax::Expr) -> bool {
        matches!(&e.kind, E::Scope(t, args, _) if matches!(&t.kind, E::Name(n)
            if imports.get(n).is_some_and(|&owner| member_hook(&self.modules[owner].stmts)))
            && args.first().and_then(syntax::Arg::implicit_name).is_some_and(|n| n.starts_with(|c: char| c.is_ascii_uppercase())))
    }

    /// F23 (`host` builds): a library's `folders` name folders of the
    /// application. Each `.kscript` file of such a folder joins the program as
    /// a hidden import `#folder:<name>:<i>`, so a job, queue or mail file
    /// registers without a listing. The library chooses the name; the
    /// application's `paths` may move the folder. Rules: compile time, sorted
    /// by file name, inside the project root, symlinks ignored, a missing
    /// default folder is fine and a missing configured one is `KS_FOLDER`.
    #[cfg(feature = "host")]
    fn folder_parts(
        &mut self,
        package: &Package,
        path: &Path,
        imports: &mut BTreeMap<String, usize>,
        targets: &mut BTreeSet<usize>,
    ) -> Result<()> {
        let bad = |m: &str| error("KS_FOLDER", m);
        let mut names: Vec<String> = self
            .packages
            .iter()
            .filter(|(n, _)| package.dependencies.contains_key(*n))
            .flat_map(|(_, p)| p.folders.iter().cloned())
            .collect();
        names.sort();
        names.dedup();
        if let Some(extra) = package.paths.keys().find(|k| !names.contains(k)) {
            return Err(bad(&format!(
                "paths names a folder that no imported library declares: {extra}"
            )));
        }
        let root = package
            .root
            .canonicalize()
            .map_err(|_| bad("Unreadable project root"))?;
        for name in names {
            let configured = package.paths.get(&name);
            let dir = configured.map_or(name.as_str(), String::as_str);
            let full = package.root.join(dir);
            let found = full
                .symlink_metadata()
                .ok()
                .filter(|m| m.is_dir() && !m.file_type().is_symlink());
            let Some(_) = found else {
                if configured.is_some() {
                    return Err(bad(
                        "A configured folder is missing or not a plain directory",
                    ));
                }
                continue;
            };
            let real = full.canonicalize().map_err(|_| bad("Unreadable folder"))?;
            if !real.starts_with(&root) {
                return Err(bad("A folder must stay inside the project"));
            }
            let mut files: Vec<String> = vec![];
            for (seen, entry) in fs::read_dir(&real)
                .map_err(|_| bad("Unreadable folder"))?
                .enumerate()
            {
                if seen >= 4096 || files.len() > 256 {
                    return Err(bad("A folder holds too many entries"));
                }
                let entry = entry.map_err(|_| bad("Unreadable folder"))?;
                let kind = entry.file_type().map_err(|_| bad("Unreadable folder"))?;
                let Some(file) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if kind.is_file()
                    && file.ends_with(".kscript")
                    && !file.ends_with(".test.kscript")
                    && local_path(&file)
                {
                    files.push(file);
                }
            }
            files.sort();
            if files.len() > 256 {
                return Err(bad("A folder holds at most 256 files"));
            }
            for (i, file) in files.iter().enumerate() {
                let spec = format!("./{dir}/{file}");
                // A folder file may hold one top-level block, like a routes file.
                self.part = true;
                let target = self.import(package, path, &spec, 1);
                self.part = false;
                let target = target?;
                test_only(path, &self.modules[target].path)?;
                // The same file under another spelling is still one file.
                let real = self.modules[target].path.canonicalize().ok();
                let again = imports.values().any(|&m| {
                    m != target
                        && real.is_some()
                        && self.modules[m].path.canonicalize().ok() == real
                });
                if !again && targets.insert(target) {
                    imports.insert(format!("#folder:{name}:{i}"), target);
                }
            }
        }
        Ok(())
    }

    /// F17 (`host` builds, which can serve): the files an entry's
    /// `app { … }` block lists join the program
    /// as hidden imports `#app0`, `#use1`, … in order. Paths are literal and
    /// resolve like `./` imports, so they stay inside the project. The block
    /// is rewritten into one `#routes { … }` block whose children compile in
    /// each file's own module (`#module`); a `prefix:` or guard label wraps
    /// the file in a `group` whose arguments compile in the entry. A guard
    /// therefore covers its own file's routes only.
    #[cfg(feature = "host")]
    fn app_parts(
        &mut self,
        package: &Package,
        id: usize,
        path: &Path,
        stmts: &mut Vec<Stmt>,
        imports: &mut BTreeMap<String, usize>,
        targets: &mut BTreeSet<usize>,
    ) -> Result<()> {
        let is_app = |s: &Stmt| {
            matches!(&s.kind, S::Expr(e) if matches!(&e.kind, E::Scope(t, ..)
                if matches!(&t.kind, E::Name(n) if n == "bootstrap")))
                && !imports.contains_key("bootstrap")
        };
        // The older name is renamed, never half-supported.
        let is_old = |s: &Stmt| {
            matches!(&s.kind, S::Expr(e) if matches!(&e.kind, E::Scope(t, ..)
                if matches!(&t.kind, E::Name(n) if n == "app")))
                && !imports.contains_key("app")
        };
        if let Some(old) = stmts.iter().find(|s| is_old(s)) {
            // The span is the name, so the editor fix replaces only `app`.
            let mut e = at_span(
                error("KS_RENAMED", "The app block is now bootstrap"),
                path,
                Some((old.start, old.start + "app".len())),
            );
            e["fix"] = json!("bootstrap");
            return Err(e);
        }
        let Some(pos) = stmts.iter().position(is_app) else {
            return Ok(());
        };
        let bad = || error("KS_BOOTSTRAP", "Invalid bootstrap block");
        if let Some(second) = stmts[pos + 1..].iter().find(|s| is_app(s)) {
            return Err(at(bad(), path, Some(second)));
        }
        let (start, end) = (stmts[pos].start, stmts[pos].end);
        let S::Expr(syntax::Expr {
            kind: E::Scope(_, args, children),
            ..
        }) = &mut stmts[pos].kind
        else {
            unreachable!()
        };
        if !args.is_empty() {
            return Err(at_span(bad(), path, Some((start, end))));
        }
        let children = std::mem::take(children);
        let mut library = None;
        let mut joined = vec![];
        // Listed policies are visible to every listed routes file, so
        // `->can(update)` finds them without an import.
        let mut policies = vec![];
        for (i, child) in children.iter().enumerate() {
            // Errors about one listing point at it.
            let span = (child.start, child.end);
            let here = |e| at_span(e, path, Some(span));
            let spec = match child.args.first().map(|a| (&a.label, &a.value.kind)) {
                Some((None, E::Str(s))) if child.children.is_none() && child.body.is_none() => s,
                _ => return Err(here(bad())),
            };
            // F23: any other child is a folder a loaded library declares. The
            // file registers like a folder file; the library gives it meaning.
            let routes = match child.name.as_str() {
                "routes" => true,
                "policies" => false,
                name if child.args.len() == 1
                    && self.packages.iter().any(|(n, p)| {
                        package.dependencies.contains_key(n) && p.folders.iter().any(|f| f == name)
                    }) =>
                {
                    let relative = if spec.starts_with("./") {
                        spec.clone()
                    } else {
                        format!("./{spec}")
                    };
                    self.part = true;
                    let target = self.import(package, path, &relative, 1);
                    self.part = false;
                    let target = target.map_err(here)?;
                    test_only(path, &self.modules[target].path).map_err(here)?;
                    if !targets.insert(target) {
                        return Err(here(error("KS_DUPLICATE_IMPORT", "A file is listed twice")));
                    }
                    imports.insert(format!("#listed:{name}:{i}"), target);
                    continue;
                }
                _ => return Err(here(bad())),
            };
            let relative = if spec.starts_with("./") {
                spec.clone()
            } else {
                format!("./{spec}")
            };
            self.part = routes;
            self.route_part = routes;
            let target = self.import(package, path, &relative, 1);
            self.part = false;
            let target = target.map_err(here)?;
            test_only(path, &self.modules[target].path).map_err(here)?;
            if !targets.insert(target) {
                return Err(here(error("KS_DUPLICATE_IMPORT", "A file is listed twice")));
            }
            let alias = syntax::app_alias(&child.name, i);
            #[cfg(feature = "lsp")]
            self.modules[id].listed.push((spec.clone(), alias.clone()));
            imports.insert(alias, target);
            if !routes {
                if child.args.len() > 1 {
                    return Err(here(bad()));
                }
                policies.push((syntax::app_alias(&child.name, i), target));
                continue;
            }
            self.routes.insert(target);
            // The file's one block: its children move into the entry's block.
            let module = &mut self.modules[target];
            let block = module.stmts.iter().position(|s| {
                matches!(&s.kind, S::Expr(e) if matches!(&e.kind, E::Scope(t, a, _)
                    if a.is_empty() && matches!(&t.kind, E::Name(n) if module.imports.contains_key(n))))
            });
            let Some(S::Expr(syntax::Expr {
                kind: E::Scope(t, _, kids),
                ..
            })) = block.map(|b| module.stmts.remove(b).kind)
            else {
                return Err(here(bad()));
            };
            let E::Name(name) = &t.kind else {
                unreachable!()
            };
            let lib = module.imports[name];
            if *library.get_or_insert(lib) != lib {
                return Err(here(bad()));
            }
            // A prefix or guards wrap the file in `group(prefix, guards…)`,
            // whose own arguments are entry expressions.
            let mut args = child.args.clone();
            args[0].value.kind = E::Str(String::new());
            if let Some(i) = args
                .iter()
                .position(|a| a.label.as_deref() == Some("prefix"))
            {
                match args.remove(i).value.kind {
                    E::Str(p) if p.starts_with('/') => args[0].value.kind = E::Str(p),
                    _ => return Err(here(bad())),
                }
            }
            let mut inner = syntax::module_child(target, kids, span);
            if args.len() > 1 || matches!(&args[0].value.kind, E::Str(p) if !p.is_empty()) {
                let mut group = syntax::module_child(id, vec![inner], span);
                group.name = "group".into();
                group.args = args;
                inner = syntax::module_child(id, vec![group], span);
            }
            joined.push(inner);
        }
        for &route in &self.routes {
            for (alias, target) in &policies {
                self.modules[route].imports.insert(alias.clone(), *target);
            }
        }
        let Some(lib) = library else {
            stmts.remove(pos);
            return Ok(());
        };
        imports.insert("#routes".into(), lib);
        let at = |kind| syntax::Expr { kind, start, end };
        stmts[pos].kind = S::Expr(at(E::Scope(
            Box::new(at(E::Name("#routes".into()))),
            vec![],
            joined,
        )));
        Ok(())
    }
}

#[cfg(feature = "host")]
pub(crate) fn selected_pin(root: &Path, name: &str) -> Result<bool> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let Some(dep) = app.dependencies.get(name) else {
        return Ok(false);
    };
    Ok(dep.pin.is_some() && dep.path.is_some() && dep.labels.is_disjoint(&app.selection(false)?))
}

#[cfg(feature = "host")]
pub(crate) fn app_main(root: &Path) -> Result<Option<PathBuf>> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    Ok((!app.entry.as_os_str().is_empty()).then_some(app.entry))
}

pub fn load(path: &Path, dev: bool) -> Result<Vec<Module>> {
    load_with(path, None, dev)
}

/// The package whose entry is `path`.
fn application(path: &Path) -> Result<Rc<Package>> {
    let input = || error("KS_INPUT", "Cannot read source file");
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let root = dir.canonicalize().map_err(|_| input())?;
    let entry = root.join(path.file_name().ok_or_else(input)?);
    entry.symlink_metadata().map_err(|_| input())?;
    Package::load(root, None, entry).map(Rc::new)
}

pub fn load_with(path: &Path, partial: Option<Vec<Stmt>>, dev: bool) -> Result<Vec<Module>> {
    let app = application(path)?;
    let mut graph = Graph::new(&app, app.selection(false)?, dev, partial);
    graph.visit(&app, app.entry.clone(), 0)?;
    link_factories(&mut graph.modules)?;
    #[cfg(feature = "host")]
    session_policy(&graph.modules)?;
    Ok(graph.modules)
}

/// Loads source that has no file as the entry of an application.
#[cfg(feature = "ide")]
fn probe(app: &Rc<Package>, omit: Labels, source: String) -> Result<Vec<Module>> {
    let mut graph = Graph::new(app, omit, true, None);
    graph.text = Some(source);
    graph.visit(app, app.entry.clone(), 0)?;
    link_factories(&mut graph.modules)?;
    Ok(graph.modules)
}

/// Load source that has no file as a test module beside `sibling`, so that
/// relative and package imports resolve as they do for a consumer. Nothing
/// is written to disk.
#[cfg(feature = "testing")]
pub(crate) fn load_beside(sibling: &Path, source: &str) -> Result<Vec<Module>> {
    let input = || error("KS_INPUT", "Cannot read source file");
    if source.len() as u64 > MAX_BYTES {
        return Err(error("KS_MODULE_LIMIT", "Module exceeds size limit"));
    }
    let dir = sibling
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let root = dir.canonicalize().map_err(|_| input())?;
    let entry = root.join(".example.test.kscript");
    let stmts = syntax::parse_source(source, true).map_err(|e| at(e, &entry, None))?;
    let (app, omit, owner) = match example_environment(&root, &entry)? {
        Some((app, omit, owner)) => (Rc::new(app), omit, Some(owner)),
        None => {
            let app = Rc::new(Package::load(root, None, entry)?);
            let omit = app.selection(false)?;
            (app, omit, None)
        }
    };
    let mut graph = Graph::new(&app, omit, true, Some(stmts));
    graph.text = Some(source.to_owned());
    graph.visit(&app, app.entry.clone(), 0)?;
    // The project root is only where dependencies are found. Relative
    // imports stay inside the package under test or a dependency package.
    if let Some(owner) = owner {
        let inside = |path: &Path| {
            path.starts_with(&owner) || graph.packages.values().any(|p| path.starts_with(&p.root))
        };
        if !graph.modules.iter().all(|m| inside(&m.path)) {
            return Err(denied());
        }
        // The example's relative imports are the library's files, not the
        // consuming project's, so they never share the application's rights.
        for module in graph.modules.iter_mut().skip(1) {
            if module.path.starts_with(&owner) {
                module.local = false;
            }
        }
    }
    link_factories(&mut graph.modules)?;
    Ok(graph.modules)
}

/// A library's own examples import what its source imports. A library
/// cannot choose its shared dependencies, so they come from the nearest
/// enclosing project that declares them. Only the libraries this package
/// declares, and what those declare in turn, are visible. Nothing else in
/// that project is. A library with no enclosing project, or whose
/// dependencies are not declared there, resolves nothing and is denied as a
/// consumer would be.
#[cfg(feature = "testing")]
fn example_owner(dir: &Path) -> Result<Option<(PathBuf, Value, PathBuf)>> {
    let Some(owner) = [Some(dir), dir.parent()]
        .into_iter()
        .flatten()
        .find(|d| has_manifest(d).unwrap_or(false))
    else {
        return Ok(None);
    };
    let path = owner.join(MANIFEST);
    let text = read(&path, &mut (64 * 1024)).map_err(|e| at(e, &path, None))?;
    let manifest: Value = serde_json::from_str(&text).map_err(|_| manifest_error())?;
    if manifest["kind"] != "library" {
        return Ok(None);
    }
    // The project is the nearest folder above the package with a manifest.
    let Some(project) = owner
        .ancestors()
        .skip(1)
        .take(8)
        .find(|d| has_manifest(d).unwrap_or(false))
    else {
        return Ok(None);
    };
    // A library cannot be the environment of another.
    let text = read(&project.join(MANIFEST), &mut (64 * 1024))?;
    if serde_json::from_str::<Value>(&text).is_ok_and(|m| m["kind"] == "library") {
        return Ok(None);
    }
    Ok(Some((owner.to_owned(), manifest, project.to_owned())))
}

#[cfg(feature = "testing")]
fn example_environment(dir: &Path, entry: &Path) -> Result<Option<(Package, Labels, PathBuf)>> {
    const LIMIT: usize = 64;
    let Some((owner, manifest, project)) = example_owner(dir)? else {
        return Ok(None);
    };
    let declared = |value: &Value| -> Vec<String> {
        value["dependencies"]
            .as_object()
            .map(|d| d.keys().cloned().collect())
            .unwrap_or_default()
    };
    let mut allowed: BTreeSet<String> = declared(&manifest).into_iter().collect();
    if allowed.len() >= LIMIT {
        return Err(error("KS_MODULE_LIMIT", "Too many example dependencies"));
    }
    let own = manifest["name"].as_str().map(str::to_owned);
    allowed.extend(own.clone());
    let mut app = Package::load(project, None, entry.to_owned())?;
    // The project must list this very package. Otherwise it is not the
    // environment of this package.
    let listed = own
        .as_deref()
        .and_then(|id| app.dependencies.get(id))
        .and_then(|d| d.path.as_deref())
        .and_then(|path| resolve_path(&app, &app.root, path, true).ok());
    if listed.as_deref() != Some(owner.as_path()) {
        return Ok(None);
    }
    let omit = app.selection(false)?;
    let mut work: Vec<String> = allowed.iter().cloned().collect();
    while let Some(id) = work.pop() {
        let Some(path) = app.dependencies.get(&id).and_then(|d| d.path.as_deref()) else {
            continue;
        };
        let root = resolve_path(&app, &app.root, path, true)?;
        let library = Package::load(root, Some(&id), PathBuf::new())?;
        for next in library.dependencies.keys() {
            if allowed.len() >= LIMIT {
                return Err(error("KS_MODULE_LIMIT", "Too many example dependencies"));
            }
            if allowed.insert(next.clone()) {
                work.push(next.clone());
            }
        }
    }
    app.dependencies.retain(|id, _| allowed.contains(id));
    Ok(Some((app, omit, owner)))
}

/// The name a consumer imports `file` by, when it is the main export of a
/// library its enclosing project declares. The example then runs against the
/// package as a consumer loads it, parts included.
#[cfg(feature = "testing")]
pub(crate) fn example_import(file: &Path) -> Option<String> {
    let dir = file.parent().filter(|p| !p.as_os_str().is_empty())?;
    let dir = dir.canonicalize().ok()?;
    let (owner, manifest, project) = example_owner(&dir).ok()??;
    let id = manifest["name"].as_str()?;
    let main = manifest["exports"]["."].as_str()?;
    let file = dir.join(file.file_name()?);
    if owner.join(main) != file {
        return None;
    }
    let app = Package::load(project, None, PathBuf::new()).ok()?;
    let path = app.dependencies.get(id)?.path.as_deref()?;
    (resolve_path(&app, &app.root, path, true).ok()? == owner).then(|| id.to_owned())
}

/// An exported named block is a zero-argument factory. Use the same qualified
/// result as an explicit function returning the imported builder's interface.
pub(crate) fn link_factories(graph: &mut [Module]) -> Result<()> {
    link_builders(graph)?;
    index::link(graph)?;
    link_block_types(graph);
    link_views(graph)?;
    #[cfg(feature = "host")]
    link_policies(graph)?;
    reject_stray_views(graph)?;
    let results: Vec<_> = graph
        .iter()
        .map(|module| {
            module.stmts.iter().find_map(|stmt| match &stmt.kind {
                S::Fn(f) if f.export && f.name == "block" => f.result.clone(),
                _ => None,
            })
        })
        .collect();
    let mut budget = MAX_BYTES as usize;
    for module in &mut *graph {
        for stmt in &mut module.stmts {
            let S::Fn(f) = &mut stmt.kind else { continue };
            if (f.export || f.result.as_deref() == Some(MODEL_FACTORY))
                && let [
                    Stmt {
                        kind: S::Return(Some(value)),
                        ..
                    },
                ] = f.body.as_slice()
                && let syntax::E::Scope(target, args, _) = &value.kind
                && args.first().and_then(syntax::Arg::implicit_name).is_some()
                && let syntax::E::Name(alias) = &target.kind
                && let Some(&owner) = module.imports.get(alias)
                && let Some(result) = &results[owner]
            {
                budget = budget
                    .checked_sub(alias.len() + result.len() + 1)
                    .ok_or_else(|| {
                        error(
                            "KS_MODULE_LIMIT",
                            "Expanded block signatures exceed size limit",
                        )
                    })?;
                f.result = Some(format!("{alias}.{result}"));
            }
        }
    }
    // Last, so that generated types can be listed and lowered code binds.
    named::bind(graph)?;
    crate::compiler::link_marks(graph);
    Ok(())
}

/// A top-level `alias Book(...) { id: int }` whose library has a typed
/// `field` hook also declares `interface Book` and `enum Book.Field` in its
/// module. Only names and type spellings are copied. The compiler checks
/// the types and the library never sees them as code.
fn link_block_types(graph: &mut [Module]) {
    let typed: Vec<bool> = graph
        .iter()
        .map(|m| {
            m.stmts
                .iter()
                .any(|s| matches!(&s.kind, S::Fn(f) if f.typed_field()))
        })
        .collect();
    let ids: Vec<Option<syntax::Refinement>> = graph.iter().map(|m| id_type(&m.stmts)).collect();
    let targets = relation_targets(graph);
    // Exported zero-argument block factories: `export q Reading(...) {}`.
    let factories: Vec<Vec<String>> = graph.iter().map(block_factories).collect();
    for (index, module) in graph.iter_mut().enumerate() {
        let imports = module.imports.clone();
        // Listed names bind after this pass, so read the import itself.
        let listed = module.stmts.iter().find_map(|stmt| match &stmt.kind {
            S::Import { alias, names, .. } if names.iter().any(|n| n.0 == "Id") => {
                Some(alias.clone())
            }
            _ => None,
        });
        let typed = |alias: &str| imports.get(alias).is_some_and(|&owner| typed[owner]);
        let id = |alias: &str| {
            let decl = ids[*imports.get(alias)?].as_ref()?;
            Some((decl, listed.as_deref() == Some(alias)))
        };
        let refs = BlockRefs::new(&module.stmts, &imports, &factories);
        // An exported block is a function: it rebuilds what it references.
        for stmt in &mut module.stmts {
            if let S::Fn(f) = &mut stmt.kind
                && f.export
                && f.params.is_empty()
                && let [
                    Stmt {
                        kind: S::Return(Some(value)),
                        ..
                    },
                ] = f.body.as_mut_slice()
            {
                refs.function(value, &typed, 0);
            }
        }
        let mut at = 0;
        while at < module.stmts.len() {
            at += 1;
            let Some(mut declared) = block_type(&module.stmts[at - 1], &typed, &id) else {
                continue;
            };
            // A header list's enum remembers the module each block came from.
            let source = module.stmts[at - 1].clone();
            for stmt in &mut declared {
                if let S::Type(decl) = &mut stmt.kind {
                    header_origins(&source, decl, index, &imports);
                }
            }
            declared.extend(plain_factory(&source, &targets));
            // The private factory is a function too.
            for stmt in &mut declared {
                if let S::Fn(f) = &mut stmt.kind
                    && let [
                        Stmt {
                            kind: S::Return(Some(value)),
                            ..
                        },
                    ] = f.body.as_mut_slice()
                {
                    refs.function(value, &typed, 0);
                }
            }
            // Insert after the block so diagnostics keep the file of its part.
            let count = declared.len();
            for stmt in declared.into_iter().rev() {
                module.stmts.insert(at, stmt);
            }
            for (first, _) in &mut module.part_starts {
                if *first >= at {
                    *first += count;
                }
            }
            at += count;
        }
        // Script level: bind each imported block once, before its first use.
        let mut seen = vec![];
        let mut at = 0;
        while at < module.stmts.len() {
            let mut hidden = vec![];
            let stmt = &mut module.stmts[at];
            if let S::Bind { mode, value, .. } = &mut stmt.kind
                && mode == "let"
                && names_blocks(value, &imports)
            {
                refs.script(value, &mut seen, &mut hidden);
            } else if let S::Expr(value) = &mut stmt.kind
                && names_blocks(value, &imports)
            {
                refs.script(value, &mut seen, &mut hidden);
            }
            let (start, end) = (module.stmts[at].start, module.stmts[at].end);
            for (name, value) in hidden {
                module.stmts.insert(
                    at,
                    Stmt {
                        kind: S::Bind {
                            mode: "let".into(),
                            name,
                            ty: None,
                            value,
                        },
                        start,
                        end,
                    },
                );
                for (first, _) in &mut module.part_starts {
                    if *first > at {
                        *first += 1;
                    }
                }
                at += 1;
            }
            at += 1;
        }
    }
}

/// The names a declared field gives a generic type, as in `HasMany<Post>`.
/// A model of that name may be the other side of a relation.
fn relation_targets(graph: &[Module]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut add = |ty: &str| {
        if let Some((_, args)) = ty.split_once('<') {
            for word in args.split(['<', '>', ',', '?', '[', ']']) {
                let name = word.trim().rsplit('.').next().unwrap_or_default();
                if !name.is_empty() {
                    found.insert(name.to_owned());
                }
            }
        }
    };
    for stmt in graph.iter().flat_map(|m| &m.stmts) {
        if let S::Type(decl) = &stmt.kind {
            decl.members.iter().for_each(|(_, ty)| add(ty));
        } else if let Some((_, _, value)) = named_block(stmt)
            && let syntax::E::Scope(_, _, children) = &value.kind
        {
            for (_, ty) in children.iter().filter_map(|c| c.property.as_ref()) {
                add(ty);
            }
            // `(through: PostTag)` names a link model.
            let options = children.iter().flat_map(|c| &c.modifiers);
            for arg in options.flat_map(|m| &m.args) {
                if let syntax::E::Name(name) | syntax::E::Property(_, name, ..) = &arg.value.kind {
                    add(&format!("<{name}>"));
                }
            }
        }
    }
    found
}

/// `Post.@plain`: a function building the model for a model that names it. Its
/// own relations name no further model, so two models can name each other.
fn plain_factory(stmt: &Stmt, targets: &BTreeSet<String>) -> Option<Stmt> {
    let (export, name, value) = named_block(stmt)?;
    targets.contains(name).then(|| Stmt {
        start: value.start,
        end: value.end,
        kind: S::Fn(syntax::Function {
            builder: None,
            generic: None,
            name: format!("{name}{}", crate::compiler::PLAIN),
            export,
            params: vec![],
            result: Some(MODEL_FACTORY.into()),
            body: vec![Stmt {
                start: value.start,
                end: value.end,
                kind: S::Return(Some(value.clone())),
            }],
        }),
    })
}

/// A script-level expression whose arguments may name imported blocks: a
/// named block, or an anonymous one such as `worker(queue: q.Reading) { }`,
/// which parses as a call of the library's `block`.
fn names_blocks(value: &syntax::Expr, imports: &BTreeMap<String, usize>) -> bool {
    use syntax::E;
    // A view's header names types, never blocks.
    if views_block(value) {
        return false;
    }
    match &value.kind {
        E::Scope(target, ..) => matches!(target.kind, E::Name(_)),
        E::Call(target, _) => matches!(&target.kind, E::Property(library, member, ..)
            if member == "block"
                && matches!(&library.kind, E::Name(alias) if imports.contains_key(alias))),
        _ => false,
    }
}

/// The header arguments that may name a block: all but an unlabelled first
/// one, which is the block's own name or a positional value.
fn header(args: &mut [syntax::Arg]) -> &mut [syntax::Arg] {
    let skip = usize::from(args.first().is_some_and(|a| a.label.is_none()));
    &mut args[skip..]
}

/// The exported functions of a module that build one named block.
fn block_factories(module: &Module) -> Vec<String> {
    module
        .stmts
        .iter()
        .filter_map(|stmt| match &stmt.kind {
            S::Fn(f) if f.export && f.params.is_empty() => match f.body.as_slice() {
                [
                    Stmt {
                        kind: S::Return(Some(value)),
                        ..
                    },
                ] if matches!(&value.kind, syntax::E::Scope(_, args, _)
                    if args.first().and_then(syntax::Arg::implicit_name) == Some(&f.name)) =>
                {
                    Some(f.name.clone())
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// A typed block header may name another block: `job Plan(queue: Reading)`.
/// A function cannot see script-level bindings, so a block's private factory
/// (and an exported block, which is a function) rebuilds the block it names:
/// a bare name that binds a block in this module becomes that block, and
/// `alias.Name` of an exported block factory becomes a call. At the script
/// level the binding is used as written, and `alias.Name` is bound once per
/// module to a hidden value that every reference shares, so a referenced
/// block is evaluated once there. A name that is not a block is left alone
/// and fails as before (`KS_NAME`, `KS_TYPE`).
struct BlockRefs<'a> {
    blocks: Vec<(String, syntax::Expr)>,
    imports: &'a BTreeMap<String, usize>,
    factories: &'a [Vec<String>],
}

impl BlockRefs<'_> {
    fn new<'a>(
        stmts: &[Stmt],
        imports: &'a BTreeMap<String, usize>,
        factories: &'a [Vec<String>],
    ) -> BlockRefs<'a> {
        use syntax::E;
        let blocks = stmts
            .iter()
            .filter_map(|stmt| match &stmt.kind {
                S::Fn(f) if f.export && f.params.is_empty() => match f.body.as_slice() {
                    [
                        Stmt {
                            kind: S::Return(Some(value)),
                            ..
                        },
                    ] if matches!(&value.kind, E::Scope(_, args, _)
                        if args.first().and_then(syntax::Arg::implicit_name) == Some(&f.name)) =>
                    {
                        Some((f.name.clone(), value.clone()))
                    }
                    _ => None,
                },
                S::Bind {
                    mode, name, value, ..
                } if mode == "let"
                    && matches!(&value.kind, E::Scope(_, args, _)
                        if args.first().and_then(syntax::Arg::implicit_name) == Some(name)) =>
                {
                    Some((name.clone(), value.clone()))
                }
                _ => None,
            })
            .collect();
        BlockRefs {
            blocks,
            imports,
            factories,
        }
    }

    /// The imported block factory an expression names, as `alias.Name`.
    fn imported(&self, value: &syntax::Expr) -> Option<String> {
        let syntax::E::Property(target, member, false, _) = &value.kind else {
            return None;
        };
        let syntax::E::Name(alias) = &target.kind else {
            return None;
        };
        let owner = self.imports.get(alias)?;
        self.factories[*owner]
            .contains(member)
            .then(|| format!("{alias}.{member}"))
    }

    /// Inside a function: inline same-module blocks, call imported ones. A
    /// list such as `queues: [Reading, Mail]` rewrites each of its items.
    fn function(&self, value: &mut syntax::Expr, typed: &dyn Fn(&str) -> bool, depth: usize) {
        use syntax::E;
        // A view's header names types, never blocks.
        if views_block(value) {
            return;
        }
        let E::Scope(target, args, _) = &mut value.kind else {
            return;
        };
        let E::Name(alias) = &target.kind else {
            return;
        };
        let typed = typed(alias);
        for arg in header(args) {
            if let E::List(items) = &mut arg.value.kind {
                for item in items {
                    self.inline(item, typed, depth);
                }
            } else {
                self.inline(&mut arg.value, typed, depth);
            }
        }
    }

    fn inline(&self, slot: &mut syntax::Expr, typed: bool, depth: usize) {
        use syntax::E;
        let (start, end) = (slot.start, slot.end);
        if self.imported(slot).is_some() {
            slot.kind = E::Call(Box::new(slot.clone()), vec![]);
        } else if let E::Name(name) = &slot.kind
            && typed
            && depth < 4
            && let Some((_, block)) = self.blocks.iter().find(|(n, _)| n == name)
        {
            let mut block = block.clone();
            self.function(&mut block, &|_| true, depth + 1);
            block.start = start;
            block.end = end;
            *slot = block;
        }
    }

    /// At the script level: share one hidden value per imported block.
    fn script(
        &self,
        value: &mut syntax::Expr,
        seen: &mut Vec<String>,
        hidden: &mut Vec<(String, syntax::Expr)>,
    ) {
        use syntax::E;
        let (E::Scope(_, args, _) | E::Call(_, args)) = &mut value.kind else {
            return;
        };
        for arg in header(args) {
            if let E::List(items) = &mut arg.value.kind {
                for item in items {
                    self.share(item, seen, hidden);
                }
            } else {
                self.share(&mut arg.value, seen, hidden);
            }
        }
    }

    fn share(
        &self,
        slot: &mut syntax::Expr,
        seen: &mut Vec<String>,
        hidden: &mut Vec<(String, syntax::Expr)>,
    ) {
        use syntax::E;
        let Some(key) = self.imported(slot) else {
            return;
        };
        let name = format!("#ref:{key}");
        if !seen.contains(&key) {
            seen.push(key);
            hidden.push((
                name.clone(),
                syntax::Expr {
                    kind: E::Call(Box::new(slot.clone()), vec![]),
                    ..slot.clone()
                },
            ));
        }
        slot.kind = E::Name(name);
    }
}

/// A top-level `alias Book { fn update(ctx, book: Book): bool … }` whose
/// library has a `member(self, name)` hook is an open method set (F16 B). Each
/// method also becomes the exported module function `Book.update`, a name no
/// source can spell, which `->can(update)` and `Book.update` resolve. The
/// library receives only the member names.
/// Whether the library names `method` with a `requiredX` or `optionalX` hook.
#[cfg(feature = "host")]
fn named_method(hooks: &[String], method: &str) -> bool {
    // The same rule as the compiler's hook names: a lower camelCase method.
    let mut chars = method.chars();
    let Some(first) = chars.next().filter(char::is_ascii_lowercase) else {
        return false;
    };
    let rest = format!("{}{}", first.to_ascii_uppercase(), chars.as_str());
    ["required", "optional"]
        .iter()
        .any(|prefix| hooks.contains(&format!("{prefix}{rest}")))
}

#[cfg(feature = "host")]
fn member_hook(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| {
        matches!(&s.kind, S::Fn(f) if f.export && f.name == "member"
            && f.params.len() == 2 && f.params[0].name == "self")
    })
}

#[cfg(feature = "host")]
fn link_policies(graph: &mut [Module]) -> Result<()> {
    let open: Vec<bool> = graph.iter().map(|m| member_hook(&m.stmts)).collect();
    // A library with typed fields and members declares components (F14 B).
    let typed: Vec<bool> = graph
        .iter()
        .map(|m| {
            m.stmts
                .iter()
                .any(|s| matches!(&s.kind, S::Fn(f) if f.typed_field()))
        })
        .collect();
    // The names each library exports as functions.
    let hooks: Vec<Vec<String>> = graph
        .iter()
        .map(|m| {
            m.stmts
                .iter()
                .filter_map(|s| match &s.kind {
                    S::Fn(f) if f.export => Some(f.name.clone()),
                    _ => None,
                })
                .collect()
        })
        .collect();
    let declares = view_libraries(graph);
    let html: Vec<bool> = graph.iter().map(|m| exports_html(&m.stmts)).collect();
    let keys: Vec<Option<String>> = graph.iter().map(|m| form_key(&m.stmts)).collect();
    let looks: Vec<Option<LookHook>> = graph.iter().map(|m| look_hook(&m.stmts)).collect();
    for module in graph {
        let imports = &module.imports;
        let listed = module.stmts.iter().filter_map(|s| match &s.kind {
            S::Import { names, .. } => Some(names),
            _ => None,
        });
        let listed: Vec<String> = listed.flatten().map(|(name, ..)| name.clone()).collect();
        let mut lifted = vec![];
        let mut refused = None;
        let mut unknown = None;
        let mut views: Vec<(usize, String)> = vec![];
        let component = |alias: &str| {
            let owner = *imports.get(alias)?;
            (open[owner] && typed[owner]).then_some(hooks[owner].as_slice())
        };
        let shared = exported_components(&mut module.stmts, &mut module.part_starts, &component);
        for (at, stmt) in module.stmts.iter_mut().enumerate() {
            // A block that keeps a value cannot also share its other methods.
            if let Some((true, name, value)) = named_block(stmt)
                && let E::Scope(target, args, _) = &value.kind
                && let E::Name(alias) = &target.kind
                && args.first().and_then(syntax::Arg::implicit_name) == Some(name)
                && component(alias).is_some()
            {
                unknown = unknown.or(Some((
                    at,
                    (stmt.start, stmt.end),
                    "KS_MODULE_BODY",
                    "This block cannot be exported. Export functions that take its state",
                )));
            }
            // The block names a model, so it binds nothing of its own.
            // A block with a method the library names is a classic block and
            // keeps its binding.
            if let S::Bind {
                mode, name, value, ..
            } = &stmt.kind
                && mode == "let"
                && let E::Scope(target, args, kids) = &value.kind
                && let E::Name(alias) = &target.kind
                && args.first().and_then(syntax::Arg::implicit_name) == Some(name)
                && imports.get(alias).is_some_and(|&owner| open[owner])
                && !kids
                    .iter()
                    .any(|k| k.method.is_some() && named_method(&hooks[imports[alias]], &k.name))
            {
                stmt.kind = S::Expr(value.clone());
            }
            // A classic block keeps its binding, and its other methods and
            // `strict` still lift.
            let scope = match &stmt.kind {
                S::Expr(e) => e,
                S::Bind {
                    mode, name, value, ..
                } if mode == "let"
                    && matches!(&value.kind, E::Scope(_, a, _)
                        if a.first().and_then(syntax::Arg::implicit_name) == Some(name)) =>
                {
                    value
                }
                _ => continue,
            };
            let E::Scope(target, args, children) = &scope.kind else {
                continue;
            };
            let E::Name(alias) = &target.kind else {
                continue;
            };
            let Some(name) = args.first().and_then(syntax::Arg::implicit_name) else {
                continue;
            };
            if !name.starts_with(|c: char| c.is_ascii_uppercase())
                || !imports.get(alias).is_some_and(|&owner| open[owner])
            {
                continue;
            }
            // `policy Book(strict: true)` also lifts a marker the compiler reads.
            let function = |name: String, result: Option<&str>, body| {
                S::Fn(syntax::Function {
                    builder: None,
                    generic: None,
                    name,
                    export: true,
                    params: vec![],
                    result: result.map(Into::into),
                    body,
                })
            };
            let strict = args.iter().any(|a| {
                a.label.as_deref() == Some("strict") && matches!(a.value.kind, E::Bool(true))
            });
            if strict {
                let span = |kind| syntax::Expr {
                    kind,
                    start: stmt.start,
                    end: stmt.end,
                };
                let ret = Stmt {
                    kind: S::Return(Some(span(E::Bool(true)))),
                    start: stmt.start,
                    end: stmt.end,
                };
                lifted.push((
                    at,
                    Stmt {
                        kind: function(format!("{name}.@strict"), Some("bool"), vec![ret]),
                        start: stmt.start,
                        end: stmt.end,
                    },
                ));
            }
            let library = &hooks[imports[alias]];
            if typed[imports[alias]] {
                let methods: Vec<&syntax::Child> = children
                    .iter()
                    .filter(|c| {
                        c.method.is_some() && !c.computed && !named_method(library, &c.name)
                    })
                    .collect();
                let mut misnamed = false;
                for c in children.iter().filter(|c| c.computed) {
                    if let Some((code, message)) = computed_error(c, children) {
                        misnamed = true;
                        unknown = unknown.or(Some((at, (c.start, c.end), code, message)));
                    }
                }
                for c in children.iter().filter(|c| c.look) {
                    let library = word(imports, &c.name);
                    let hook = library.map(|(_, owner)| looks[owner].as_ref());
                    if let Some((code, message)) = look_error(c, children, hook) {
                        let span = (c.start, c.start + c.name.len());
                        unknown = unknown.or(Some((at, span, code, message)));
                    } else if let Some(m) = children.iter().find(|m| {
                        let name = &m.name;
                        // A method with a type parameter is no handler.
                        !m.look
                            && m.method.as_ref().is_none_or(|f| f.generic.is_none())
                            && (name == "this"
                                || imports.contains_key(name)
                                || listed.contains(name))
                    }) {
                        let message = "A look has this name already. Rename the member";
                        let span = (m.start, m.start + m.name.len());
                        unknown = unknown.or(Some((at, span, "KS_DUPLICATE", message)));
                    } else if let (Some((alias, _)), Some(Some(hook))) = (library, hook) {
                        let [inner, outer] = lower_look(name, c, children, &methods, alias, hook);
                        for mut f in [inner, outer] {
                            f.export = shared.contains(name) && !f.name.contains('@');
                            let (start, end) = (c.start, c.end);
                            let kind = S::Fn(f);
                            lifted.push((at, Stmt { kind, start, end }));
                        }
                    }
                }
                let fields: Vec<&str> = children
                    .iter()
                    .filter(|c| c.property.is_some())
                    .map(|c| c.name.as_str())
                    .collect();
                for m in &methods {
                    // `Patch` and `Action` are the generated type names.
                    if (matches!(m.name.as_str(), "Patch" | "Action")
                        || !m.name.starts_with(|c: char| c.is_ascii_lowercase()))
                        && unknown.is_none()
                    {
                        unknown = Some((
                            at,
                            (m.start, m.end),
                            "KS_DUPLICATE",
                            "Reserved component member",
                        ));
                    }
                    // The view library writes an action's name into the page.
                    if m.action
                        && (m.name.len() > 64 || !m.name.chars().all(|c| c.is_ascii_alphanumeric()))
                        && unknown.is_none()
                    {
                        unknown = Some((
                            at,
                            (m.start, m.end),
                            "KS_VIEW",
                            "An action has a camelCase name of at most 64 characters",
                        ));
                    }
                    if let Some(body) = m.method.as_ref().map(|f| &f.body)
                        && let Some(span) = unknown_patch_field(body, &fields)
                        && unknown.is_none()
                    {
                        unknown = Some((at, span, "KS_FIELD", "Unknown component field"));
                    }
                }
                if children.iter().any(|c| c.name == "#html") {
                    views.push((at, name.to_string()));
                }
                let forms = keys[imports[alias]]
                    .as_ref()
                    .map(|key| (alias.as_str(), key));
                let plan =
                    match view_plan(name, children, imports, &declares, &html, forms, stmt.start) {
                        Ok(plan) => plan,
                        // The markup may only fail because of the name.
                        Err(_) if misnamed => None,
                        Err(rejection) => {
                            refused = refused.or(Some((at, rejection)));
                            None
                        }
                    };
                let acts = methods.iter().any(|m| m.action);
                if let Some(m) = methods.iter().find(|m| match m.name.as_str() {
                    "apply" => acts,
                    "view" | "dispatch" => plan.is_some(),
                    _ => false,
                }) && unknown.is_none()
                {
                    unknown = Some((
                        at,
                        (m.start, m.end),
                        "KS_DUPLICATE",
                        "Reserved component member",
                    ));
                }
                for mut declared in
                    lower_component(name, children, &methods, plan, stmt.start, stmt.end)
                {
                    share_component(&mut declared, name, shared.contains(name), &methods);
                    lifted.push((at, declared));
                }
                for c in children.iter().filter(|c| c.computed) {
                    let (start, end) = (c.start, c.end);
                    lifted.extend(lower_computed(name, c, children).map(|f| {
                        let kind = S::Fn(f);
                        (at, Stmt { kind, start, end })
                    }));
                }
                continue;
            }
            for child in children {
                // A method the library names stays a block method.
                if let Some(method) = &child.method
                    && !named_method(library, &child.name)
                {
                    let mut f = (**method).clone();
                    f.name = format!("{name}.{}", child.name);
                    f.export = true;
                    lifted.push((
                        at,
                        Stmt {
                            kind: S::Fn(f),
                            start: child.start,
                            end: child.end,
                        },
                    ));
                }
            }
        }
        if let Some((at, rejection)) = refused {
            return Err(at_span(
                error(rejection.code, &rejection.message),
                module.statement_file(at),
                Some(rejection.span),
            ));
        }
        // The library never learns of a computed value or a look: neither is
        // stored, and no page can ask for it.
        for stmt in module.stmts.iter_mut() {
            let value = match &mut stmt.kind {
                S::Expr(e) | S::Bind { value: e, .. } => e,
                S::Fn(f) if f.result.as_deref() == Some(MODEL_FACTORY) => {
                    let [
                        Stmt {
                            kind: S::Return(Some(e)),
                            ..
                        },
                    ] = f.body.as_mut_slice()
                    else {
                        continue;
                    };
                    e
                }
                _ => continue,
            };
            if let E::Scope(target, args, children) = &mut value.kind
                && matches!(&target.kind, E::Name(alias)
                    if imports.get(alias).is_some_and(|&owner| open[owner] && typed[owner]))
            {
                // `component card` lifts nothing, so its look is an error.
                let lifts = args
                    .first()
                    .and_then(syntax::Arg::implicit_name)
                    .is_some_and(|name| name.starts_with(|c: char| c.is_ascii_uppercase()));
                children.retain(|c| !(c.computed || c.look && lifts));
            }
        }
        // The checked view becomes the library's `view(self, source, refs)`
        // hook. A view library with `Html` has compiled it to code instead.
        let compiled = word(imports, "view").is_some_and(|(_, owner)| html[owner]);
        for (at, block) in &views {
            let at = *at;
            // The private factory of a `let` block holds a copy of the value.
            for stmt in module.stmts.iter_mut() {
                if let S::Fn(f) = &mut stmt.kind
                    && f.name == *block
                    && f.result.as_deref() == Some(MODEL_FACTORY)
                    && let [
                        Stmt {
                            kind: S::Return(Some(value)),
                            ..
                        },
                    ] = f.body.as_mut_slice()
                {
                    let _ = lower_view(value, compiled);
                }
            }
            let stmt = &mut module.stmts[at];
            let (S::Expr(scope) | S::Bind { value: scope, .. }) = &mut stmt.kind else {
                continue;
            };
            if let Err(rejection) = lower_view(scope, compiled) {
                unknown = unknown.or(Some((
                    at,
                    rejection.span,
                    rejection.code,
                    // A component view parses no expression, so this is fixed text.
                    match rejection.message {
                        std::borrow::Cow::Borrowed(message) => message,
                        std::borrow::Cow::Owned(_) => "Invalid component view",
                    },
                )));
            }
        }
        if let Some((at, span, code, message)) = unknown {
            return Err(at_span(
                error(code, message),
                module.statement_file(at),
                Some(span),
            ));
        }
        for (shift, (at, stmt)) in lifted.into_iter().enumerate() {
            let at = at + shift + 1;
            module.stmts.insert(at, stmt);
            for (first, _) in &mut module.part_starts {
                if *first >= at {
                    *first += 1;
                }
            }
        }
    }
    Ok(())
}

/// Whether `value` is a `view Name(…) { … }` block, which `link_views` turns
/// into a function or `reject_stray_views` refuses.
fn views_block(value: &syntax::Expr) -> bool {
    matches!(&value.kind, syntax::E::Scope(target, _, children)
        if matches!(&target.kind, syntax::E::Name(n) if n == "view" || n.ends_with(".view"))
            && children.iter().any(|c| c.name == "#html"))
}

/// The modules whose named blocks only declare names, as the loader finds them.
#[cfg(feature = "lsp")]
pub(crate) fn member_libraries(graph: &[Module]) -> Vec<bool> {
    #[cfg(feature = "host")]
    return graph.iter().map(|m| member_hook(&m.stmts)).collect();
    #[cfg(not(feature = "host"))]
    return vec![false; graph.len()];
}

/// Whether an imported module may hold this statement: a view, or a block of a
/// library in `open`.
#[cfg(feature = "lsp")]
pub(crate) fn declares_block(kind: &S, imports: &BTreeMap<String, usize>, open: &[bool]) -> bool {
    let (S::Expr(value) | S::Bind { value, .. }) = kind else {
        return false;
    };
    views_block(value)
        || matches!(&value.kind, syntax::E::Scope(target, args, _)
            if matches!(&target.kind, syntax::E::Name(alias)
                if imports.get(alias).is_some_and(|&owner| open[owner]))
            && args
                .first()
                .and_then(syntax::Arg::implicit_name)
                .is_some_and(|name| name.starts_with(|c: char| c.is_ascii_uppercase())))
}

/// A view library exports `declare(source, refs, values)`. Its result type
/// names the value a `view Name(params) { … }` declaration builds.
fn view_libraries(graph: &[Module]) -> Vec<Option<String>> {
    graph
        .iter()
        .map(|m| {
            // A library that also exports `block` owns named blocks, so its
            // `declare` is not taken for a view library's.
            let blocks = m
                .stmts
                .iter()
                .any(|s| matches!(&s.kind, S::Fn(f) if f.export && f.name == "block"));
            if blocks {
                return None;
            }
            m.stmts.iter().find_map(|s| match &s.kind {
                S::Fn(f) if f.export && f.name == "declare" && f.params.len() == 3 => {
                    f.result.clone()
                }
                _ => None,
            })
        })
        .collect()
}

/// Turn every `view` declaration into a function.
fn link_views(graph: &mut [Module]) -> Result<()> {
    let declares = view_libraries(graph);
    // A view library that exports `sealed type Html with [string]` has its
    // views compiled to code.
    let html: Vec<bool> = graph.iter().map(|m| exports_html(&m.stmts)).collect();
    let mut layouts = Layouts::new();
    for (number, module) in graph.iter_mut().enumerate() {
        let imports = &module.imports;
        let mut refused = None;
        let mut wrapped = vec![];
        let mut walk = named::Walk {
            named: &BTreeMap::new(),
            members: None,
            clash: None,
            views: Some(Fences {
                typed: word(imports, "view")
                    .filter(|&(_, owner)| html[owner])
                    .map(|(alias, _)| alias),
                imports,
                scope: vec![],
                layout: None,
                refused: None,
            }),
        };
        for (at, stmt) in module.stmts.iter_mut().enumerate() {
            walk.stmt(stmt);
            if let Some(fences) = &mut walk.views {
                // The statement's own function is the last one of its walk.
                if let (S::Fn(f), Some(layout)) = (&stmt.kind, fences.layout.take()) {
                    wrapped.push((f.name.clone(), layout, at));
                }
                if let Some(rejection) = fences.refused.take() {
                    refused = refused.or(Some((at, rejection)));
                }
            }
            match lower_view_declaration(stmt, imports, &declares, &html) {
                Some(Ok((function, layout))) => {
                    if let Some(layout) = layout {
                        wrapped.push((function.name.clone(), layout, at));
                    }
                    stmt.kind = S::Fn(function);
                }
                Some(Err(rejection)) => refused = refused.or(Some((at, rejection))),
                None => {}
            }
        }
        if let Some((at, rejection)) = refused {
            return Err(at_span(
                error(rejection.code, &rejection.message),
                module.statement_file(at),
                Some(rejection.span),
            ));
        }
        for (name, layout, at) in wrapped {
            // A layout written bare may be a named import.
            let alias = layout.alias.as_ref().or_else(|| {
                module.stmts.iter().find_map(|s| match &s.kind {
                    S::Import { alias, names, .. } => {
                        names.iter().any(|n| n.0 == layout.name).then_some(alias)
                    }
                    _ => None,
                })
            });
            let target = match alias {
                Some(alias) => module.imports.get(alias).copied(),
                None => Some(number),
            };
            let Some(target) = target else { continue };
            let written = (module.statement_file(at).to_path_buf(), layout.span);
            layouts.push(((number, name), (target, layout.name), written));
        }
    }
    check_layouts(&layouts)
}

/// Whether the module exports `sealed type Html with [string]`.
fn exports_html(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| {
        matches!(&s.kind, S::Type(t) if t.export && t.sealed && t.name == "Html" && t.base == "string")
    })
}

/// The type `fields(key: Key)` of a component library takes, when it writes
/// the hidden fields of a component's forms.
#[cfg(feature = "host")]
fn form_key(stmts: &[Stmt]) -> Option<String> {
    stmts.iter().find_map(|s| match &s.kind {
        S::Fn(f) if f.export && f.name == "fields" => match f.params.as_slice() {
            [key] => stmts
                .iter()
                .any(|s| matches!(&s.kind, S::Type(t) if t.export && t.name == key.ty))
                .then(|| key.ty.clone()),
            _ => None,
        },
        _ => None,
    })
}

/// Each view and the view it is wrapped in, with where that is written.
type Layouts = Vec<((usize, String), (usize, String), (PathBuf, (usize, usize)))>;

/// A layout may have a layout, eight deep. A cycle is deeper than any limit.
fn check_layouts(layouts: &Layouts) -> Result<()> {
    for (_, next, (file, span)) in layouts {
        let mut next = next;
        for depth in 1.. {
            let Some((_, after, _)) = layouts.iter().find(|(view, ..)| view == next) else {
                break;
            };
            next = after;
            if depth >= 8 {
                return Err(at_span(
                    error("KS_VIEW", "Layouts nest at most 8 deep"),
                    file,
                    Some(*span),
                ));
            }
        }
    }
    Ok(())
}

/// A fence child that no component lowered (a model or a library with no
/// typed members, or a production build) never reaches a library.
fn reject_stray_views(graph: &[Module]) -> Result<()> {
    for module in graph {
        for (at, stmt) in module.stmts.iter().enumerate() {
            let scope = match &stmt.kind {
                S::Expr(e) => Some(e),
                S::Bind { value, .. } => Some(value),
                S::Fn(f) => match f.body.as_slice() {
                    [
                        Stmt {
                            kind: S::Return(Some(value)),
                            ..
                        },
                    ] => Some(value),
                    _ => None,
                },
                _ => None,
            };
            if let Some(syntax::Expr {
                kind: syntax::E::Scope(_, _, children),
                ..
            }) = scope
                && let Some(child) = children.iter().find(|c| c.name == "#html")
            {
                return Err(at_span(
                    error("KS_VIEW", "An html view belongs in a component block"),
                    module.statement_file(at),
                    Some((child.start, child.end)),
                ));
            }
        }
    }
    Ok(())
}

/// `fn page(x: T) => ```html … ```` returns a fence, so its result type needs
/// no writing. In a module that imports a typed view library as `view`, an
/// html one is a typed view: the same checks, escaping and `view.Html`. Any
/// other is the fence's text, a `string`. A declared type other than
/// `view.Html` keeps the text. A function inside another one, and a function
/// value, may also use the names around it.
struct Fences<'a> {
    imports: &'a BTreeMap<String, usize>,
    /// The name of the typed view library: `view`, or `web.view`.
    typed: Option<&'a str>,
    /// The names the function may use, innermost last.
    scope: Vec<String>,
    /// The layout of the last function lowered.
    layout: Option<crate::view_html::Layout>,
    /// The first fault.
    refused: Option<crate::views::Rejection>,
}

impl Fences<'_> {
    fn lower(&mut self, f: &mut syntax::Function, at: (usize, usize)) {
        self.layout = None;
        let Some((label, from, body)) = syntax::returned_fence(f) else {
            return;
        };
        // A block language of a library's own reads its fences itself.
        if self.imports.contains_key(label) || !["html", "css", "javascript"].contains(&label) {
            return;
        }
        let view = self
            .typed
            .filter(|_| label == "html")
            .map(|alias| (alias, format!("{alias}.Html")))
            .filter(|(_, ty)| f.result.as_ref().is_none_or(|t| t == ty));
        let Some((alias, ty)) = view else {
            f.result.get_or_insert_with(|| "string".into());
            return;
        };
        let slots: Vec<&str> = self.scope.iter().map(String::as_str).collect();
        match crate::view_html::lower(body, from, &slots, None, alias, at) {
            Ok((body, layout, _)) => {
                // The lowered markup replaces the fence, never a guard, an
                // add-on or a local.
                f.body.pop();
                f.body.extend(body);
                f.result = Some(ty);
                self.layout = layout;
            }
            Err(rejection) => {
                self.refused.get_or_insert(rejection);
            }
        }
    }
}

/// `view BookPage(book: Book) { ```html … ``` }` in a file that imports a view
/// library (one exporting `declare(source, refs, values)`) as `view`. It
/// becomes `fn BookPage(book: Book): view.View` that returns
/// `view.declare(source, refs, {book: book})`. The checker sees the
/// parameters as slots and no handlers, and every `{book.title}` becomes a
/// field access with the reference's span, so the compiler checks the path
/// against the parameter's type.
fn lower_view_declaration(
    stmt: &Stmt,
    imports: &std::collections::BTreeMap<String, usize>,
    declares: &[Option<String>],
    html: &[bool],
) -> Option<
    std::result::Result<
        (syntax::Function, Option<crate::view_html::Layout>),
        crate::views::Rejection,
    >,
> {
    use crate::views::Rejection;
    use syntax::{Arg, E, Expr, Param};
    let (export, scope) = match &stmt.kind {
        S::Expr(e) => (false, e),
        S::Bind {
            mode, name, value, ..
        } if mode == "let"
            && matches!(&value.kind, E::Scope(_, a, _)
                if a.first().and_then(Arg::implicit_name) == Some(name)) =>
        {
            (false, value)
        }
        S::Fn(f) if f.export && f.params.is_empty() => match f.body.as_slice() {
            [
                Stmt {
                    kind: S::Return(Some(value)),
                    ..
                },
            ] => (true, value),
            _ => return None,
        },
        _ => return None,
    };
    let E::Scope(target, args, children) = &scope.kind else {
        return None;
    };
    let E::Name(alias) = &target.kind else {
        return None;
    };
    let owner = *imports.get(alias)?;
    let typed = html[owner];
    let result = if typed {
        "Html"
    } else {
        declares.get(owner)?.as_deref()?
    };
    let name = args.first().and_then(Arg::implicit_name)?;
    let (start, end) = (scope.start, scope.end);
    let reject = |code, message: &'static str, span| {
        Some(Err(Rejection {
            code,
            message: message.into(),
            span,
        }))
    };
    if !name.starts_with(|c: char| c.is_ascii_uppercase()) {
        return reject(
            "KS_VIEW",
            "A view name starts with an uppercase letter",
            (start, end),
        );
    }
    let mut params: Vec<Param> = vec![];
    for arg in &args[1..] {
        let span = (arg.start, arg.end);
        fn type_name(e: &Expr) -> Option<String> {
            match &e.kind {
                E::Name(n) => Some(n.clone()),
                E::Property(base, field, false, _) => Some(format!("{}.{field}", type_name(base)?)),
                _ => None,
            }
        }
        let (Some(label), Some(ty)) = (&arg.label, type_name(&arg.value)) else {
            return reject("KS_VIEW", "Expected `name: Type` view parameters", span);
        };
        if params.iter().any(|p| &p.name == label) {
            return reject("KS_DUPLICATE", "Duplicate view parameter", span);
        }
        params.push(Param {
            name: label.clone(),
            ty,
            optional: false,
            default: None,
            group: None,
            start: arg.start,
            end: arg.end,
        });
    }
    // `?` types and defaults travel in hidden children of the header.
    for child in children.iter().filter(|c| c.name.starts_with('#')) {
        for arg in &child.args {
            let Some(param) = params
                .iter_mut()
                .find(|p| Some(&p.name) == arg.label.as_ref())
            else {
                continue;
            };
            match child.name.as_str() {
                "#optional" => param.ty.push('?'),
                "#default" => param.default = Some(arg.value.clone()),
                _ => {}
            }
        }
    }
    let mut html = children.iter().filter(|c| c.name == "#html");
    let (Some(fence), None) = (html.next(), html.next()) else {
        return reject(
            "KS_VIEW",
            "A view holds exactly one html fence",
            (start, end),
        );
    };
    if let Some(other) = children.iter().find(|c| match c.name.as_str() {
        "#html" | "#optional" | "#default" => false,
        // A view kept as source reads only its parameters.
        "#let" => !typed,
        _ => true,
    }) {
        return reject(
            "KS_VIEW",
            "A view holds only its html fence, and let lines before it",
            (other.start, other.end),
        );
    }
    let (mut offset, mut source) = (0, String::new());
    for arg in &fence.args {
        match (&arg.label.as_deref(), &arg.value.kind) {
            (Some("offset"), E::Int(n)) => offset = *n as usize,
            (Some("source"), E::Str(text)) => source = text.clone(),
            _ => {}
        }
    }
    let mut locals: Vec<Stmt> = children
        .iter()
        .filter(|c| c.name == "#let")
        .find_map(|c| c.body.clone())
        .unwrap_or_default();
    let slots: Vec<&str> = params
        .iter()
        .map(|p| p.name.as_str())
        .chain(locals.iter().filter_map(syntax::local))
        .collect();
    let at = (start, end);
    let lowered = if typed {
        crate::view_html::lower(&source, offset, &slots, None, alias, at)
    } else {
        crate::view_html::declared(source, offset, &slots, alias, at)
            .map(|body| (body, None, false))
    };
    Some(lowered.map(|(body, layout, _)| {
        locals.extend(body);
        let function = syntax::Function {
            builder: None,
            name: name.to_string(),
            export,
            params,
            result: Some(format!("{alias}.{result}")),
            body: locals,
            generic: None,
        };
        (function, layout)
    }))
}

/// Replace a component's `html` fence child with the hook call
/// `view(source, refs)`. Every `{slot}` must be a field and every `on={m}` an
/// action (`KS_NAME`, `KS_VIEW`). The library receives the source and the
/// checked references as data and never the markup's meaning.
#[cfg(feature = "host")]
fn lower_view(
    scope: &mut syntax::Expr,
    compiled: bool,
) -> std::result::Result<(), crate::views::Rejection> {
    use crate::views::check;
    use syntax::{Arg, E, Expr};
    let E::Scope(_, _, children) = &mut scope.kind else {
        return Ok(());
    };
    let fields: Vec<String> = children
        .iter()
        .filter(|c| c.property.is_some())
        .map(|c| c.name.clone())
        .collect();
    let component = view_component(children, None);
    let Some(at) = children.iter().position(|c| c.name == "#html") else {
        return Ok(());
    };
    let mut others = children.iter().enumerate().filter(|(i, _)| *i != at);
    if let Some((_, second)) = others.find(|(_, c)| matches!(&*c.name, "#html" | "#let")) {
        return Err(crate::views::Rejection {
            code: "KS_VIEW",
            message: "A component has one html view, and computed values, not let lines".into(),
            span: (second.start, second.end),
        });
    }
    if compiled {
        children.remove(at);
        return Ok(());
    }
    let (offset, source) = fence_text(&children[at]);
    let slots: Vec<&str> = fields.iter().map(String::as_str).collect();
    let refs = check(&source, offset, &slots, Some(&component))
        .map_err(|rejection| helper_control(rejection, &source, offset, children))?;
    let (start, end) = (children[at].start, children[at].end);
    let literal = |kind| Expr { kind, start, end };
    let entry =
        |r: &crate::views::Reference| crate::view_html::reference(r, &source, offset, (start, end));
    let arg = |value| Arg {
        label: None,
        value,
        start,
        end,
    };
    let child = &mut children[at];
    child.name = "view".into();
    child.args = vec![
        arg(literal(E::Str(source.clone()))),
        arg(literal(E::List(refs.iter().map(entry).collect()))),
    ];
    Ok(())
}

/// The byte offset and the text of an html fence child.
#[cfg(feature = "host")]
fn fence_text(fence: &syntax::Child) -> (usize, String) {
    use syntax::E;
    let (mut offset, mut source) = (0, String::new());
    for arg in &fence.args {
        match (&arg.label.as_deref(), &arg.value.kind) {
            (Some("offset"), E::Int(n)) => offset = *n as usize,
            (Some("source"), E::Str(text)) => source = text.clone(),
            _ => {}
        }
    }
    (offset, source)
}

/// The members a page may call: only those written `action`.
#[cfg(feature = "host")]
fn view_component<'a>(
    children: &'a [syntax::Child],
    forms: Option<&'a str>,
) -> crate::views::Component<'a> {
    let inputs = |c: &'a syntax::Child| {
        let params = c.method.iter().flat_map(|m| &m.params);
        params.map(|p| p.name.as_str()).collect()
    };
    crate::views::Component {
        actions: children
            .iter()
            .filter(|c| c.action)
            .map(|c| (c.name.as_str(), inputs(c)))
            .collect(),
        computed: children
            .iter()
            .filter(|c| c.computed)
            .map(|c| c.name.as_str())
            .collect(),
        forms,
    }
}

/// Why `computed name(): T` cannot be one. What its body does is checked once
/// everything it calls is compiled.
#[cfg(feature = "host")]
fn computed_error(
    c: &syntax::Child,
    children: &[syntax::Child],
) -> Option<(&'static str, &'static str)> {
    let method = c.method.as_ref()?;
    if children.iter().filter(|other| other.name == c.name).count() > 1
        || matches!(c.name.as_str(), "this" | "view" | "component")
        || !c.name.starts_with(|ch: char| ch.is_ascii_lowercase())
    {
        return Some(("KS_DUPLICATE", "Reserved or repeated component member"));
    }
    let plain = method.params.is_empty()
        && method.result.is_some()
        && method.generic.is_none()
        && syntax::prefix_count(method) == 0;
    (!plain).then_some((
        "KS_SIGNATURE",
        "Write computed name(): Type. It takes no parameters, guard or add-on",
    ))
}

/// `Counter.@computed:caption(this: Counter): string`, whose body sees each
/// field and each other computed value.
#[cfg(feature = "host")]
fn lower_computed(
    name: &str,
    c: &syntax::Child,
    children: &[syntax::Child],
) -> Option<syntax::Function> {
    let mut f = c.method.as_deref()?.clone();
    f.name = format!("{name}.@computed:{}", c.name);
    f.export = false;
    f.params = vec![component_param("this", name, c.start, c.end)];
    let mut body = component_locals(name, children, c.start, c.end);
    body.append(&mut f.body);
    f.body = body;
    Some(f)
}

/// The types a library's `look(value: T): R` takes and gives back, each with
/// whether the library declares it.
#[cfg(feature = "host")]
type LookHook = [(String, bool); 2];

/// The `look` a library exports to draw components. Its types are text or its
/// own exported ones, so that the file with the component can name them.
#[cfg(feature = "host")]
fn look_hook(stmts: &[Stmt]) -> Option<LookHook> {
    let own = |ty: &str| {
        let declared = stmts
            .iter()
            .any(|s| matches!(&s.kind, S::Type(t) if t.export && t.name == ty));
        (declared || ty == "string").then(|| (ty.to_owned(), declared))
    };
    stmts.iter().find_map(|s| match &s.kind {
        S::Fn(f) if f.export && f.name == "look" && f.generic.is_none() => match &f.params[..] {
            [value] if !value.optional && value.default.is_none() => {
                Some([own(&value.ty)?, own(f.result.as_deref()?)?])
            }
            _ => None,
        },
        _ => None,
    })
}

/// Why `look ui => ..` cannot draw. `hook` is None without an import `ui`, and
/// Some(None) when that library draws no component.
#[cfg(feature = "host")]
fn look_error(
    c: &syntax::Child,
    children: &[syntax::Child],
    hook: Option<Option<&LookHook>>,
) -> Option<(&'static str, &'static str)> {
    match hook {
        None => {
            return Some((
                "KS_IMPORT",
                "A look is named after the import that draws it, such as look ui",
            ));
        }
        Some(None) => {
            return Some((
                "KS_SIGNATURE",
                "This library draws no component. It exports no look(value: T): R",
            ));
        }
        Some(Some(_)) => {}
    }
    let reserved = matches!(
        c.name.as_str(),
        "this" | "apply" | "view" | "dispatch" | "Action" | "Patch" | "Field"
    );
    // A field or method of that name would hide the library in the look.
    let hidden = children.iter().filter(|other| other.name == c.name).count() > 1;
    (reserved || hidden).then_some((
        "KS_DUPLICATE",
        "A component has one look for each library, and no member with its name",
    ))
}

/// `Card.ui(this: Card): ui.Element`, which gives the library's `look` what
/// the written body returns. The body sees each field, each computed value,
/// and each method as a handler that returns the next state. A method with a
/// type parameter is no handler.
#[cfg(feature = "host")]
fn lower_look(
    name: &str,
    c: &syntax::Child,
    children: &[syntax::Child],
    methods: &[&syntax::Child],
    alias: &str,
    hook: &LookHook,
) -> [syntax::Function; 2] {
    use syntax::{Arg, E, Expr};
    let (start, end) = (c.start, c.end);
    let expr = |kind| Expr { kind, start, end };
    let local = |text: &str| expr(E::Name(text.into()));
    let call = |target: Expr, args: Vec<(Option<String>, Expr)>| {
        let args = args.into_iter().map(|(label, value)| Arg {
            label,
            value,
            start,
            end,
        });
        expr(E::Call(Box::new(target), args.collect()))
    };
    let stmt = |kind| Stmt { kind, start, end };
    let ty = |(ty, declared): &(String, bool)| match declared {
        true => format!("{alias}.{ty}"),
        false => ty.clone(),
    };
    let function = |name: String, params, result: String, body| syntax::Function {
        builder: None,
        generic: None,
        name,
        export: false,
        params,
        result: Some(result),
        body,
    };
    let mut body = component_locals(name, children, start, end);
    for method in methods {
        let Some(f) = method.method.as_ref().filter(|f| f.generic.is_none()) else {
            continue;
        };
        // A handler takes the inputs that have no default of their own.
        let params: Vec<_> = f
            .params
            .iter()
            .filter(|p| !p.optional && p.default.is_none())
            .cloned()
            .collect();
        let mut given = vec![(None, local("this"))];
        given.extend(
            params
                .iter()
                .map(|p| (Some(p.name.clone()), local(&p.name))),
        );
        let next = call(local(&format!("{name}.{}", method.name)), given);
        let ret = vec![stmt(S::Return(Some(next)))];
        let handler = function(String::new(), params, name.into(), ret);
        // As for a computed value, its size is one call and not the look.
        body.push(Stmt {
            kind: S::Lambda(method.name.clone(), Box::new(handler)),
            start,
            end: start,
        });
    }
    body.extend(c.body.clone().unwrap_or_default());
    let this = || vec![component_param("this", name, start, end)];
    let inner = format!("{name}.@look:{}", c.name);
    let drawn = call(local(&inner), vec![(None, local("this"))]);
    let hooked = expr(E::Property(
        Box::new(local(alias)),
        "look".into(),
        false,
        start,
    ));
    let ret = vec![stmt(S::Return(Some(call(hooked, vec![(None, drawn)]))))];
    [
        function(inner, this(), ty(&hook[0]), body),
        function(format!("{name}.{}", c.name), this(), ty(&hook[1]), ret),
    ]
}

/// Each field as a local, then each computed value as `caption()`. A local
/// function is expanded where it is called, so an unused one emits no code.
#[cfg(feature = "host")]
fn component_locals(name: &str, children: &[syntax::Child], start: usize, end: usize) -> Vec<Stmt> {
    use syntax::{Arg, E, Expr};
    let expr = |kind| Expr { kind, start, end };
    let stmt = |kind| Stmt { kind, start, end };
    let this = || expr(E::Name("this".into()));
    let fields = children.iter().filter(|c| c.property.is_some()).map(|c| {
        stmt(S::Bind {
            mode: "let".into(),
            name: c.name.clone(),
            ty: None,
            value: expr(E::Property(Box::new(this()), c.name.clone(), false, start)),
        })
    });
    let computed = children.iter().filter(|c| c.computed).map(|c| {
        let target = expr(E::Name(format!("{name}.@computed:{}", c.name)));
        let given = Arg {
            label: None,
            value: this(),
            start,
            end,
        };
        let call = expr(E::Call(Box::new(target), vec![given]));
        let read = syntax::Function {
            builder: None,
            generic: None,
            name: String::new(),
            export: false,
            params: vec![],
            result: None,
            body: vec![stmt(S::Return(Some(call)))],
        };
        // The span is its size to the expansion limit: one call, not the block.
        Stmt {
            kind: S::Lambda(c.name.clone(), Box::new(read)),
            start,
            end: start,
        }
    });
    fields.chain(computed).collect()
}

/// `export component Card` is parsed as a factory, like an exported model. A
/// component has no value to export, so it becomes the private block with its
/// private factory, and its names are returned. A block that keeps methods its
/// library names has a value and stays as written.
#[cfg(feature = "host")]
fn exported_components<'a>(
    stmts: &mut Vec<Stmt>,
    part_starts: &mut [(usize, PathBuf)],
    component: &dyn Fn(&str) -> Option<&'a [String]>,
) -> BTreeSet<String> {
    let mut shared = BTreeSet::new();
    let mut at = 0;
    while at < stmts.len() {
        at += 1;
        let stmt = &mut stmts[at - 1];
        let Some((true, name, value)) = named_block(stmt) else {
            continue;
        };
        let E::Scope(target, args, children) = &value.kind else {
            continue;
        };
        let E::Name(alias) = &target.kind else {
            continue;
        };
        if args.first().and_then(syntax::Arg::implicit_name) != Some(name)
            || !component(alias).is_some_and(|hooks| {
                !children
                    .iter()
                    .any(|c| c.method.is_some() && named_method(hooks, &c.name))
            })
        {
            continue;
        }
        let (name, value) = (name.clone(), value.clone());
        let (start, end) = (stmt.start, stmt.end);
        if let S::Fn(factory) = &mut stmt.kind {
            factory.export = false;
            factory.result = Some(MODEL_FACTORY.into());
        }
        let bind = S::Bind {
            mode: "let".into(),
            name: name.clone(),
            ty: None,
            value,
        };
        let factory = std::mem::replace(&mut stmt.kind, bind);
        stmts.insert(
            at,
            Stmt {
                kind: factory,
                start,
                end,
            },
        );
        for (first, _) in part_starts.iter_mut() {
            if *first >= at {
                *first += 1;
            }
        }
        shared.insert(name);
        at += 1;
    }
    shared
}

/// What another file may use of a component: its actions, `apply`, `view`,
/// `dispatch` and `Card.Action`, when it is exported. A `fn` never leaves the
/// file, and neither does a generated part.
#[cfg(feature = "host")]
fn share_component(stmt: &mut Stmt, name: &str, exported: bool, methods: &[&syntax::Child]) {
    let own = |full: &str| full.strip_prefix(name).map(|rest| rest[1..].to_owned());
    match &mut stmt.kind {
        S::Type(t) => t.export = exported && own(&t.name).as_deref() == Some("Action"),
        S::Fn(f) => {
            f.export = exported
                && own(&f.name).is_some_and(|member| {
                    !member.starts_with('@')
                        && !methods.iter().any(|m| m.name == member && !m.action)
                });
        }
        _ => {}
    }
}

/// `on={up}` where `up` is a plain `fn` says how to expose it.
#[cfg(feature = "host")]
fn helper_control(
    mut rejection: crate::views::Rejection,
    source: &str,
    offset: usize,
    children: &[syntax::Child],
) -> crate::views::Rejection {
    let (from, to) = rejection.span;
    let written = |range| source.get(range).unwrap_or_default();
    let name = written(from.saturating_sub(offset)..to.saturating_sub(offset))
        .trim_start_matches('{')
        .trim_end_matches('}');
    if written(0..from.saturating_sub(offset))
        .trim_end()
        .ends_with('=')
        && children
            .iter()
            .any(|c| c.method.is_some() && !c.action && c.name == name)
    {
        rejection.code = "KS_VIEW";
        rejection.message =
            "A page calls only an action. Declare this method with action, not fn".into();
    }
    rejection
}

/// The span of a returned literal in a component method that names a key the
/// component does not declare.
#[cfg(feature = "host")]
fn unknown_patch_field(body: &[Stmt], fields: &[&str]) -> Option<(usize, usize)> {
    fn literal(e: &syntax::Expr, fields: &[&str]) -> Option<(usize, usize)> {
        match &e.kind {
            E::Map(entries, _) if entries.iter().any(|(k, _)| !fields.contains(&k.as_str())) => {
                Some((e.start, e.end))
            }
            E::Ternary(_, a, b) => literal(a, fields).or_else(|| literal(b, fields)),
            _ => None,
        }
    }
    body.iter().find_map(|s| match &s.kind {
        S::Return(Some(e)) => literal(e, fields),
        S::If(branches, other) => branches
            .iter()
            .find_map(|(_, b)| unknown_patch_field(b, fields))
            .or_else(|| unknown_patch_field(other, fields)),
        S::While(_, b) => unknown_patch_field(b, fields),
        S::For(l) => unknown_patch_field(&l.body, fields),
        S::Try(a, catches, c) => unknown_patch_field(a, fields)
            .or_else(|| {
                catches
                    .iter()
                    .find_map(|k| unknown_patch_field(&k.body, fields))
            })
            .or_else(|| unknown_patch_field(c, fields)),
        _ => None,
    })
}

/// F14 B: `component Counter { count: int  fn increment() => {count: count + 1} }`.
/// Each `fn` becomes `Counter.increment(this: Counter, …): Counter` over the
/// state record. The body sees every field as a local and returns only the
/// fields it changes. The patch is checked against `Counter.Patch`, whose
/// fields are all optional, so an unknown field is `KS_FIELD`, and it is
/// merged into `this`. `Counter.Action` names only the methods written
/// `action`. The library receives only the member names, never the functions.
#[cfg(feature = "host")]
fn lower_component(
    name: &str,
    children: &[syntax::Child],
    methods: &[&syntax::Child],
    plan: Option<ViewPlan>,
    start: usize,
    end: usize,
) -> Vec<Stmt> {
    use syntax::{E, Expr, Param, Refinement};
    let expr = |kind| Expr { kind, start, end };
    let stmt = |kind| Stmt { kind, start, end };
    let local = |text: &str| expr(E::Name(text.into()));
    let fields: Vec<(String, String)> = children
        .iter()
        .filter_map(|c| {
            c.property
                .as_ref()
                .map(|(_, ty)| (c.name.clone(), ty.clone()))
        })
        .collect();
    let record = |suffix: &str, base: &str, members: Vec<(String, String)>, optional: bool| {
        S::Type(Refinement {
            sealed: false,
            export: false,
            optional: if optional {
                members.iter().map(|(k, _)| k.clone()).collect()
            } else {
                vec![]
            },
            members,
            name: format!("{name}.{suffix}"),
            base: base.into(),
            requires: vec![],
            params: vec![],
            contract: vec![],
            pattern: None,
            min: None,
            max: None,
            one_of: false,
            fold: 0,
            with: vec![],
            choices: vec![],
            spans: vec![],
            hidden: false,
            private: vec![],
            mapping: None,
            rules: vec![],
            error: false,
        })
    };
    let mut declared = vec![];
    if !methods.is_empty() {
        declared.push(stmt(record("Patch", "interface", fields.clone(), true)));
    }
    let actions: Vec<&syntax::Child> = methods.iter().copied().filter(|m| m.action).collect();
    if !actions.is_empty() {
        let names = actions
            .iter()
            .map(|m| (m.name.clone(), "string".into()))
            .collect();
        declared.push(stmt(record("Action", "enum", names, false)));
    }
    let patch = format!("{name}.Patch");
    for child in methods {
        let Some(method) = &child.method else {
            continue;
        };
        let this = |ty: &str| Param {
            name: "this".into(),
            ty: ty.into(),
            optional: false,
            default: None,
            group: None,
            start: child.start,
            end: child.end,
        };
        // The user's body, with every field it does not shadow as a local.
        let mut inner = (**method).clone();
        // The compiler reads the mark: a policy of an action never sees the
        // client's input.
        let mark = if child.action { "action:" } else { "" };
        let inner_name = format!("{name}.@{mark}{}", child.name);
        inner.name = inner_name.clone();
        inner.export = true;
        inner.params.insert(0, this(name));
        if let Some(g) = inner.generic.as_mut() {
            g.params.insert(0, name.to_owned());
        }
        let written = inner.result.take().filter(|r| r != name);
        let unwritten = written.is_none();
        // An unwritten result is checked once, at the wrapper's catchable
        // `Patch` binding, so a breach is a `Validation` and not a fatal code.
        inner.result = Some(written.unwrap_or_else(|| "map".into()));
        let mut body: Vec<Stmt> = fields
            .iter()
            .filter(|(field, _)| !method.params.iter().any(|p| &p.name == field))
            .map(|(field, _)| {
                stmt(S::Bind {
                    mode: "let".into(),
                    name: field.clone(),
                    ty: None,
                    value: expr(E::Property(
                        Box::new(local("this")),
                        field.clone(),
                        false,
                        start,
                    )),
                })
            })
            .collect();
        body.append(&mut inner.body);
        inner.body = body;
        let wrapper_params: Vec<Param> = std::iter::once(this(name))
            .chain(method.params.iter().cloned())
            .collect();
        let call = expr(E::Call(
            Box::new(local(&inner_name)),
            wrapper_params
                .iter()
                .map(|p| syntax::Arg {
                    label: None,
                    value: local(&p.name),
                    start,
                    end,
                })
                .collect(),
        ));
        let merged = expr(E::Map(
            fields
                .iter()
                .map(|(field, _)| {
                    let patched = expr(E::Property(
                        Box::new(local("#patch")),
                        field.clone(),
                        false,
                        start,
                    ));
                    let kept = expr(E::Property(
                        Box::new(local("this")),
                        field.clone(),
                        false,
                        start,
                    ));
                    // A key the patch names wins, even `null` for a `T?` field.
                    let named = expr(E::Binary(
                        Box::new(expr(E::Str(field.clone()))),
                        "in".into(),
                        Box::new(local("#patch")),
                    ));
                    (
                        field.clone(),
                        expr(E::Ternary(
                            Box::new(named),
                            Box::new(patched),
                            Box::new(kept),
                        )),
                    )
                })
                .collect(),
            vec![],
        ));
        let wrapper = syntax::Function {
            builder: None,
            generic: None,
            name: format!("{name}.{}", child.name),
            export: true,
            params: wrapper_params,
            result: Some(name.into()),
            body: vec![
                stmt(S::Bind {
                    mode: "let".into(),
                    name: "#patch".into(),
                    ty: Some(patch.clone()),
                    value: expr(E::Catch(
                        Box::new(call),
                        Some("Type".into()),
                        // The state is at fault, not an input.
                        Box::new(invalid_input(expr(E::List(vec![])), start, end)),
                    )),
                }),
                stmt(S::Return(Some(merged))),
            ],
        };
        if unwritten {
            // The unwritten result is checked at run time by the wrapper; this
            // copy keeps the compile-time check of the returned literals.
            let mut check = inner.clone();
            check.name = format!("{name}.@check_{}", child.name);
            check.result = Some(patch.clone());
            declared.push(Stmt {
                kind: S::Fn(check),
                start: child.start,
                end: child.end,
            });
        }
        declared.push(Stmt {
            kind: S::Fn(inner),
            start: child.start,
            end: child.end,
        });
        declared.push(Stmt {
            kind: S::Fn(wrapper),
            start: child.start,
            end: child.end,
        });
    }
    if !actions.is_empty() {
        declared.extend(lower_apply(name, &actions, start, end));
    }
    if let Some(plan) = plan {
        declared.extend(lower_dispatch(name, !actions.is_empty(), plan, start, end));
    }
    declared
}

/// A component's html fence in a file that imports a view library: the type
/// its view returns and the statements that build it from `this`.
#[cfg(feature = "host")]
struct ViewPlan {
    result: String,
    /// The type of the key its `on:submit` forms print.
    key: Option<String>,
    body: Vec<Stmt>,
}

/// The checked fence of a component when the file imports a view library as
/// `view`. One with a sealed `Html` compiles the fence to code, as for a
/// `view` declaration. One with only `declare` receives it as data. A fence
/// the `declare` checker refuses plans nothing: the `view` hook lowering
/// reports it at its span.
#[cfg(feature = "host")]
fn view_plan(
    name: &str,
    children: &[syntax::Child],
    imports: &std::collections::BTreeMap<String, usize>,
    declares: &[Option<String>],
    html: &[bool],
    forms: Option<(&str, &String)>,
    start: usize,
) -> std::result::Result<Option<ViewPlan>, crate::views::Rejection> {
    use syntax::{Arg, E, Expr};
    let Some((alias, owner)) = word(imports, "view") else {
        return Ok(None);
    };
    let Some(fence) = children.iter().find(|c| c.name == "#html") else {
        return Ok(None);
    };
    let (offset, source) = fence_text(fence);
    let fields: Vec<&str> = children
        .iter()
        .filter(|c| c.property.is_some())
        .map(|c| c.name.as_str())
        .collect();
    let component = view_component(children, forms.map(|(library, _)| library));
    let at = (start, fence.end);
    let expr = |kind| Expr {
        kind,
        start: at.0,
        end: at.1,
    };
    let stmt = |kind| Stmt {
        kind,
        start: at.0,
        end: at.1,
    };
    let property = |base: &str, field: &str| {
        let base = Box::new(expr(E::Name(base.into())));
        expr(E::Property(base, field.into(), false, at.0))
    };
    let mut body = vec![];
    if html[owner] {
        let (built, layout, keyed) =
            crate::view_html::lower(&source, offset, &fields, Some(&component), alias, at)
                .map_err(|rejection| helper_control(rejection, &source, offset, children))?;
        if let Some(layout) = layout {
            return Err(crate::views::Rejection {
                code: "KS_VIEW",
                message: "A component has no layout. Give its view to a page".into(),
                span: layout.span,
            });
        }
        body.extend(component_locals(name, children, at.0, at.1));
        body.extend(built);
        return Ok(Some(ViewPlan {
            result: format!("{alias}.Html"),
            key: forms
                .filter(|_| keyed)
                .map(|(library, key)| format!("{library}.{key}")),
            body,
        }));
    }
    let Some(result) = declares[owner].as_ref() else {
        return Ok(None);
    };
    let Ok(refs) = crate::views::check(&source, offset, &fields, Some(&component)) else {
        return Ok(None);
    };
    // The field reads check every `{a.b}` path.
    for r in refs.iter().filter(|r| !r.path.is_empty()) {
        let mut access = property("this", &r.name);
        for field in &r.path {
            access = expr(E::Property(
                Box::new(access),
                field.clone(),
                false,
                r.span.0,
            ));
            (access.start, access.end) = r.span;
        }
        body.push(Stmt {
            kind: S::Expr(access),
            start: r.span.0,
            end: r.span.1,
        });
    }
    let entries = refs
        .iter()
        .map(|r| crate::view_html::reference(r, &source, offset, at))
        .collect();
    // Only the fields the markup names.
    let values = fields
        .iter()
        .filter(|f| refs.iter().any(|r| &r.name == *f))
        .map(|f| ((*f).into(), property("this", f)))
        .collect();
    let arg = |kind| Arg {
        label: None,
        value: expr(kind),
        start: at.0,
        end: at.1,
    };
    let declare = expr(E::Call(
        Box::new(property(alias, "declare")),
        vec![
            arg(E::Str(source.clone())),
            arg(E::List(entries)),
            arg(E::Map(values, vec![])),
        ],
    ));
    body.push(stmt(S::Return(Some(declare))));
    Ok(Some(ViewPlan {
        result: format!("{alias}.{result}"),
        key: None,
        body,
    }))
}

/// A parameter of a generated component function.
#[cfg(feature = "host")]
fn component_param(name: &str, ty: &str, start: usize, end: usize) -> syntax::Param {
    syntax::Param {
        name: name.into(),
        ty: ty.into(),
        optional: false,
        default: None,
        group: None,
        start,
        end,
    }
}

/// `Counter.apply(this, action, input)` runs the action it names and returns
/// the next state, so the caller decides what to store. `Counter.Action` is
/// closed and holds only declared actions. Each action's inputs arrive as the
/// map `input` and cross a typed boundary. A missing, mistyped or undeclared
/// input is a `Validation` failure that lists each one in `errors`, and the
/// action never runs. Text for an `int` is read as one ([`syntax::Markup`]).
#[cfg(feature = "host")]
fn lower_apply(name: &str, actions: &[&syntax::Child], start: usize, end: usize) -> Vec<Stmt> {
    use syntax::{Arg, E, Expr, Refinement};
    let expr = |kind| Expr { kind, start, end };
    let stmt = |kind| Stmt { kind, start, end };
    let local = |text: &str| expr(E::Name(text.into()));
    let arg = |value| Arg {
        label: None,
        value,
        start,
        end,
    };
    let property =
        |base: Expr, field: &str| expr(E::Property(Box::new(base), field.into(), false, start));
    let binary = |a: Expr, op: &str, b: Expr| expr(E::Binary(Box::new(a), op.into(), Box::new(b)));
    let mut declared = vec![];
    let mut arms = vec![];
    for child in actions {
        let Some(method) = &child.method else {
            continue;
        };
        let mut arm = vec![];
        // The declared inputs that arrived. Any other key makes `input` longer.
        let mut known = expr(E::Int(0));
        for p in &method.params {
            let sent = binary(expr(E::Str(p.name.clone())), "in", local("input"));
            let one = E::Ternary(
                Box::new(sent),
                Box::new(expr(E::Int(1))),
                Box::new(expr(E::Int(0))),
            );
            known = binary(known, "+", expr(one));
        }
        arm.push(stmt(S::If(
            vec![(
                binary(property(local("input"), "length"), "!=", known),
                vec![stmt(S::Expr(invalid_input(
                    expr(E::List(vec![expr(E::Map(
                        ["code", "path", "expected"]
                            .into_iter()
                            .zip(["KS_FIELD", "", ""])
                            .map(|(key, text)| (key.into(), expr(E::Str(text.into()))))
                            .collect(),
                        vec![],
                    ))])),
                    start,
                    end,
                )))],
            )],
            vec![],
        )));
        let mut call_args = vec![arg(local("this"))];
        if !method.params.is_empty() {
            let input = format!("{name}.@in_{}", child.name);
            declared.push(stmt(S::Type(Refinement {
                sealed: false,
                export: false,
                optional: vec![],
                members: method
                    .params
                    .iter()
                    .map(|p| (p.name.clone(), p.ty.clone()))
                    .collect(),
                name: input.clone(),
                base: "interface".into(),
                requires: vec![],
                params: vec![],
                contract: vec![],
                pattern: None,
                min: None,
                max: None,
                one_of: false,
                fold: 0,
                with: vec![],
                choices: vec![],
                spans: vec![],
                hidden: false,
                private: vec![],
                mapping: None,
                rules: vec![],
                error: false,
            })));
            arm.push(stmt(S::Bind {
                mode: "var".into(),
                name: "#sent".into(),
                ty: None,
                value: local("input"),
            }));
            for p in method.params.iter().filter(|p| p.ty != "string") {
                // By key: `.length` on a map is its size.
                let key = expr(E::Str(p.name.clone()));
                let sent = expr(E::Index(Box::new(local("#sent")), Box::new(key)));
                let read = E::Markup(syntax::Markup::Input, p.ty.clone(), Box::new(sent));
                arm.push(stmt(S::If(
                    vec![(
                        binary(expr(E::Str(p.name.clone())), "in", local("input")),
                        vec![stmt(S::Assign {
                            name: "#sent".into(),
                            path: vec![],
                            op: "=".into(),
                            value: expr(E::Method(
                                Box::new(local("#sent")),
                                "set".into(),
                                vec![arg(expr(E::Str(p.name.clone()))), arg(expr(read))],
                                start,
                            )),
                        })],
                    )],
                    vec![],
                )));
            }
            arm.push(stmt(S::Bind {
                mode: "let".into(),
                name: "args".into(),
                ty: Some(input),
                value: expr(E::Catch(
                    Box::new(local("#sent")),
                    Some("Type".into()),
                    Box::new(invalid_input(property(local("err"), "errors"), start, end)),
                )),
            }));
            for p in &method.params {
                call_args.push(arg(property(local("args"), &p.name)));
            }
        }
        arm.push(stmt(S::Return(Some(expr(E::Call(
            Box::new(local(&format!("{name}.{}", child.name))),
            call_args,
        ))))));
        let case = property(property(local(name), "Action"), &child.name);
        arms.push((binary(local("action"), "==", case), arm));
    }
    declared.push(stmt(S::Fn(syntax::Function {
        builder: None,
        generic: None,
        name: format!("{name}.apply"),
        export: true,
        params: vec![
            component_param("this", name, start, end),
            component_param("action", &format!("{name}.Action"), start, end),
            component_param("input", "map", start, end),
        ],
        result: Some(name.into()),
        body: vec![
            stmt(S::If(arms, vec![])),
            stmt(S::Expr(invalid_input(expr(E::List(vec![])), start, end))),
        ],
    })));
    declared
}

/// `Counter.view(this)` builds the view from the state. With actions,
/// `Counter.dispatch(this, action, input)` is the view of what
/// `Counter.apply` returns. Both take the key last when a form prints it.
#[cfg(feature = "host")]
fn lower_dispatch(name: &str, acts: bool, plan: ViewPlan, start: usize, end: usize) -> Vec<Stmt> {
    use syntax::{Arg, E, Expr};
    let expr = |kind| Expr { kind, start, end };
    let function = |of: &str, params, body| Stmt {
        kind: S::Fn(syntax::Function {
            builder: None,
            generic: None,
            name: format!("{name}.{of}"),
            export: true,
            params,
            result: Some(plan.result.clone()),
            body,
        }),
        start,
        end,
    };
    let this = || component_param("this", name, start, end);
    let key = plan
        .key
        .as_ref()
        .map(|ty| component_param(crate::view_html::KEY, ty, start, end));
    let params = std::iter::once(this()).chain(key.clone()).collect();
    let mut declared = vec![function("view", params, plan.body.clone())];
    if acts {
        let call = |of: &str, args: Vec<Expr>| {
            let args = args.into_iter().map(|value| Arg {
                label: None,
                value,
                start,
                end,
            });
            let callee = expr(E::Name(format!("{name}.{of}")));
            expr(E::Call(Box::new(callee), args.collect()))
        };
        let given = ["this", "action", "input"].map(|n| expr(E::Name(n.into())));
        let next = call("apply", given.into());
        let mut params = vec![
            this(),
            component_param("action", &format!("{name}.Action"), start, end),
            component_param("input", "map", start, end),
        ];
        let mut shown = vec![next];
        if let Some(key) = key {
            shown.push(expr(E::Name(key.name.clone())));
            params.push(key);
        }
        let body = vec![Stmt {
            kind: S::Return(Some(call("view", shown))),
            start,
            end,
        }];
        declared.push(function("dispatch", params, body));
    }
    declared
}

#[cfg(feature = "host")]
fn invalid_input(errors: syntax::Expr, start: usize, end: usize) -> syntax::Expr {
    use syntax::{E, Expr};
    let expr = |kind| Expr { kind, start, end };
    expr(E::Throw(Some(Box::new(expr(E::Map(
        vec![
            ("type".into(), expr(E::Str("Validation".into()))),
            ("message".into(), expr(E::Str("Invalid input".into()))),
            ("errors".into(), errors),
        ],
        vec![],
    ))))))
}

/// `let Book = …` or the factory of `export model Book …`: whether it is
/// exported, its name and the block.
pub(crate) fn named_block(stmt: &Stmt) -> Option<(bool, &String, &syntax::Expr)> {
    match &stmt.kind {
        S::Bind {
            mode, name, value, ..
        } if mode == "let" => Some((false, name, value)),
        S::Fn(f) if f.export && f.params.is_empty() => match f.body.as_slice() {
            [
                Stmt {
                    kind: S::Return(Some(value)),
                    ..
                },
            ] => Some((true, &f.name, value)),
            _ => None,
        },
        _ => None,
    }
}

/// The type a library exports as `Id`, for its models' own ID types.
pub(crate) fn id_type(stmts: &[Stmt]) -> Option<syntax::Refinement> {
    stmts.iter().find_map(|stmt| match &stmt.kind {
        S::Type(d)
            if d.export
                && d.name == "Id"
                && !d.sealed
                && !d.hidden
                && matches!(d.base.as_str(), "int" | "string") =>
        {
            Some(d.clone())
        }
        _ => None,
    })
}

/// The library's `Id` declaration behind an alias, and whether the module's
/// import lists it, so that a bare `Id` means it.
pub(crate) type IdOf<'a> = dyn Fn(&str) -> Option<(&'a syntax::Refinement, bool)> + 'a;

/// `target: Post.Id | Video.Id` holds the ID of one of several models. It
/// declares the union `Comment.target` of a struct for each model, `{type:
/// "post", id: Post.Id}`, and names that union in `ty`. Any other type with a
/// `|` is left as it is.
fn id_union(
    model: &str,
    export: bool,
    field: &str,
    ty: &mut String,
    at: (usize, usize),
) -> Option<Vec<syntax::Refinement>> {
    use syntax::{E, Expr, Refinement, UNION};
    let written: Vec<&str> = ty.split('|').collect();
    if !(2..=32).contains(&written.len()) {
        return None;
    }
    let mut union = Refinement {
        name: format!("{model}.{field}"),
        base: UNION.into(),
        export,
        ..Refinement::default()
    };
    let mut declared = vec![];
    for id in written {
        let path = id.strip_suffix(".Id")?;
        let target = path.rsplit('.').next()?;
        if !target.starts_with(|c: char| c.is_ascii_uppercase()) {
            return None;
        }
        let name = format!("{}.{target}", union.name);
        let label = Expr {
            kind: E::Str(crate::compiler::snake_case(target)),
            start: at.0,
            end: at.1,
        };
        declared.push(Refinement {
            name: format!("{name}#type"),
            base: "string".into(),
            one_of: true,
            choices: vec![label],
            export,
            ..Refinement::default()
        });
        declared.push(Refinement {
            name: name.clone(),
            base: "interface".into(),
            members: vec![
                ("type".into(), "string".into()),
                ("id".into(), id.to_owned()),
            ],
            export,
            ..Refinement::default()
        });
        // The member is known by the ID as written, so `match` names it so.
        union.members.push((format!("#{id}"), name));
        union.spans.push(at);
    }
    ty.clone_from(&union.name);
    declared.push(union);
    Some(declared)
}

/// The interface and field enum a typed named block declares, and the type
/// `Book.Id` when a field is the library's `Id`. The editor shares this
/// lowering.
pub(crate) fn block_type(
    stmt: &Stmt,
    typed: &dyn Fn(&str) -> bool,
    id: &IdOf<'_>,
) -> Option<Vec<Stmt>> {
    use syntax::{E, Refinement};
    let (export, name, value) = named_block(stmt)?;
    let E::Scope(target, args, children) = &value.kind else {
        return None;
    };
    let E::Name(alias) = &target.kind else {
        return None;
    };
    if !name.starts_with(|c: char| c.is_ascii_uppercase())
        || args.first().and_then(syntax::Arg::implicit_name) != Some(name)
        || !typed(alias)
    {
        return None;
    }
    let mut record = Refinement {
        sealed: false,
        export,
        members: vec![],
        optional: vec![],
        name: name.clone(),
        base: "interface".into(),
        min: None,
        max: None,
        one_of: false,
        fold: 0,
        with: vec![],
        requires: vec![],
        params: vec![],
        contract: vec![],
        pattern: None,
        choices: vec![],
        spans: vec![],
        error: false,
        hidden: false,
        private: vec![],
        mapping: None,
        rules: vec![],
    };
    for child in children {
        if let Some((start, ty)) = &child.property
            && !record.members.iter().any(|(key, _)| key == &child.name)
        {
            record.members.push((child.name.clone(), ty.clone()));
            record.spans.push((*start, start + ty.len()));
        }
    }
    for child in children.iter().filter(|c| c.name == "#with") {
        for arg in &child.args {
            if let E::Str(path) = &arg.value.kind {
                record.with.push(path.clone());
            }
        }
    }
    if record.members.is_empty() && record.with.is_empty() {
        return None;
    }
    // `id: orm.Id` gives the model its own ID type. The first such field is
    // the model's; the library's rules carry over.
    let own = id(alias).and_then(|(decl, listed)| {
        let (_, ty) = record.members.iter_mut().find(|(_, ty)| {
            ty.strip_prefix(alias.as_str()) == Some(".Id") || listed && ty == "Id"
        })?;
        *ty = format!("{name}.Id");
        let mut own = decl.clone();
        own.name.clone_from(ty);
        own.export = export;
        Some(own)
    });
    let targets: Vec<Refinement> = record
        .members
        .iter_mut()
        .zip(&record.spans)
        .filter_map(|((field, ty), &at)| id_union(name, export, field, ty, at))
        .flatten()
        .collect();
    let mut field = record.clone();
    field.name += ".Field";
    field.base = "enum".into();
    field.spans.clear();
    let stmt = |kind| Stmt {
        start: value.start,
        end: value.end,
        kind,
    };
    // A header list of blocks, `queues: [Reading, Mail]`, also declares an
    // enum `Job.queues` of their names, so a verb can take `Self.queues`.
    let lists: Vec<Refinement> = args
        .iter()
        .skip(1)
        .filter_map(|arg| header_list(name, export, arg))
        .collect();
    let mut declared = vec![stmt(S::Type(record)), stmt(S::Type(field))];
    declared.extend(own.map(|own| stmt(S::Type(own))));
    declared.extend(lists.into_iter().map(|list| stmt(S::Type(list))));
    declared.extend(targets.into_iter().map(|target| stmt(S::Type(target))));
    if !export {
        // Functions cannot capture the script-level binding. A private
        // factory rebuilds the same value where the name is unbound.
        declared.push(stmt(S::Fn(syntax::Function {
            builder: None,
            generic: None,
            name: name.clone(),
            export: false,
            params: vec![],
            result: Some(MODEL_FACTORY.into()),
            body: vec![stmt(S::Return(Some(value.clone())))],
        })));
    }
    Some(declared)
}

/// Record, as each member's type text, the module a listed block belongs to:
/// the declaring module for a bare name, the import's module for `alias.Name`.
/// Members of other enums keep their text.
fn header_origins(
    stmt: &Stmt,
    decl: &mut syntax::Refinement,
    index: usize,
    imports: &BTreeMap<String, usize>,
) {
    use syntax::E;
    let Some((_, label)) = decl.name.split_once('.') else {
        return;
    };
    let value = match &stmt.kind {
        S::Bind { value, .. } => value,
        S::Fn(f) => match f.body.as_slice() {
            [
                Stmt {
                    kind: S::Return(Some(value)),
                    ..
                },
            ] => value,
            _ => return,
        },
        _ => return,
    };
    let E::Scope(_, args, _) = &value.kind else {
        return;
    };
    let Some(E::List(items)) = args
        .iter()
        .find(|a| a.label.as_deref() == Some(label))
        .map(|a| &a.value.kind)
    else {
        return;
    };
    for item in items {
        let (word, from) = match &item.kind {
            E::Name(word) => (word, Some(index)),
            E::Property(target, word, false, _) => match &target.kind {
                E::Name(alias) => (word, imports.get(alias).copied()),
                _ => continue,
            },
            _ => continue,
        };
        if let (Some(from), Some(member)) = (from, decl.members.iter_mut().find(|m| &m.0 == word)) {
            member.1 = from.to_string();
        }
    }
}

/// The enum of block names in a header argument such as `queues: [A, B]`.
/// Each item is a capitalised name or `alias.Name`. Repeated names declare
/// nothing, so a verb that needs the enum reports `KS_TYPE`.
fn header_list(name: &str, export: bool, arg: &syntax::Arg) -> Option<syntax::Refinement> {
    use syntax::E;
    // Host builds only, like the verbs that read the enum.
    if !cfg!(feature = "host") {
        return None;
    }
    let label = arg.label.as_ref()?;
    let E::List(items) = &arg.value.kind else {
        return None;
    };
    let mut members: Vec<(String, String)> = vec![];
    for item in items {
        let word = match &item.kind {
            E::Name(word) => word,
            E::Property(target, word, false, _) if matches!(target.kind, E::Name(_)) => word,
            _ => return None,
        };
        if !word.starts_with(|c: char| c.is_ascii_uppercase())
            || members.iter().any(|(m, _)| m == word)
        {
            return None;
        }
        members.push((word.clone(), "string".into()));
    }
    if members.is_empty()
        || members.len() > 256
        || !label.starts_with(|c: char| c.is_ascii_lowercase())
        || !label.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(syntax::Refinement {
        sealed: false,
        export,
        members,
        optional: vec![],
        name: format!("{name}.{label}"),
        base: "enum".into(),
        min: None,
        max: None,
        one_of: false,
        fold: 0,
        with: vec![],
        requires: vec![],
        params: vec![],
        contract: vec![],
        pattern: None,
        choices: vec![],
        spans: vec![],
        error: false,
        hidden: false,
        private: vec![],
        mapping: None,
        rules: vec![],
    })
}

/// Placeholder result of a synthesized model factory. `link_factories`
/// replaces it with the library's block type.
pub(crate) const MODEL_FACTORY: &str = "#model";

/// A top-level named block whose library has the builder contract
/// `block(name: string, parent: map)` can list its steps as children:
/// `environment local(default) { run(as: site) }`. Rewrite it to the
/// equivalent private builder, `fn build(state: S) => state->run(as: site)`,
/// so discovery, inheritance and planning stay unchanged.
/// A step argument `to: alias(...)`, where the directly imported alias exports
/// `destination(setup: ...)`, receives the state so far:
/// `let #to0 = state->run(...); return #to0->deploy(to: alias.destination(setup: #to0, ...))`.
fn link_builders(graph: &mut [Module]) -> Result<()> {
    let Some((entry, libraries)) = graph.split_first_mut() else {
        return Ok(());
    };
    for stmt in &mut entry.stmts {
        if let Some(function) = listed_builder(stmt, &entry.imports, libraries)? {
            stmt.kind = S::Fn(function);
        }
    }
    Ok(())
}

/// The block interface of a library whose `block` is exactly
/// `block(name: string, parent: map)`.
fn builder_contract(module: &Module) -> Option<&str> {
    let required = |p: &syntax::Param, name: &str, ty: &str| {
        p.name == name && p.ty == ty && p.default.is_none() && !p.optional
    };
    module.stmts.iter().find_map(|stmt| match &stmt.kind {
        S::Fn(f)
            if f.export
                && f.name == "block"
                && matches!(&f.params[..], [n, p]
                    if required(n, "name", "string") && required(p, "parent", "map")) =>
        {
            f.result.as_deref()
        }
        _ => None,
    })
}

/// Rewrite `let name = alias(name, ...) { ... }` when the alias imports a
/// builder library. Every other statement is left alone.
fn listed_builder(
    stmt: &Stmt,
    imports: &BTreeMap<String, usize>,
    libraries: &[Module],
) -> Result<Option<syntax::Function>> {
    use syntax::{Arg, Builder, E, Function, Param};
    let S::Bind {
        mode,
        name,
        ty: None,
        value,
    } = &stmt.kind
    else {
        return Ok(None);
    };
    let E::Scope(target, args, children) = &value.kind else {
        return Ok(None);
    };
    let E::Name(alias) = &target.kind else {
        return Ok(None);
    };
    if mode != "let" || args.first().and_then(Arg::implicit_name) != Some(name) {
        return Ok(None);
    }
    // The entry module is index 0 and never a library.
    let Some(result) = imports
        .get(alias)
        .and_then(|&owner| libraries.get(owner.checked_sub(1)?))
        .and_then(builder_contract)
    else {
        return Ok(None);
    };
    let (default, parent) = builder_header(&args[1..])?;
    let state = "#state";
    let hook = |alias: &str| {
        imports
            .get(alias)
            .and_then(|&owner| libraries.get(owner.checked_sub(1)?))
            .is_some_and(destination_hook)
    };
    let (mut body, chain) = builder_steps(children, state, value.start, value.end, &hook)?;
    body.push(Stmt {
        start: value.start,
        end: value.end,
        kind: S::Return(Some(chain)),
    });
    let ty = if result.contains('.') {
        result.to_owned()
    } else {
        format!("{alias}.{result}")
    };
    Ok(Some(Function {
        generic: None,
        builder: Some(Builder {
            alias: alias.clone(),
            name: name.clone(),
            default,
            parent,
        }),
        name: format!("#{alias}:{name}"),
        export: false,
        params: vec![Param {
            name: state.to_owned(),
            ty: ty.clone(),
            optional: false,
            default: None,
            group: None,
            start: target.start,
            end: target.end,
        }],
        result: Some(ty),
        body,
    }))
}

/// A library that renders a deployment from a setup exports
/// `destination(setup: S, ...)` with a required first parameter `setup`.
fn destination_hook(module: &Module) -> bool {
    module.stmts.iter().any(|stmt| {
        matches!(&stmt.kind, S::Fn(f) if f.export
            && f.name == "destination"
            && f.params.first().is_some_and(|p| p.name == "setup" && p.default.is_none() && !p.optional))
    })
}

/// Accept `default` and `extends: name`, each at most once.
fn builder_header(args: &[syntax::Arg]) -> Result<(bool, Option<String>)> {
    use syntax::E;
    let mut default = false;
    let mut parent = None;
    for arg in args {
        match (arg.label.as_deref(), &arg.value.kind) {
            (None, E::Name(word)) if word == "default" && !default => default = true,
            (Some("extends"), E::Name(base)) if parent.is_none() => {
                parent = Some(base.clone());
            }
            _ => {
                return Err(syntax::diagnostic_at(
                    "KS_SYNTAX",
                    "Expected default or extends: name once",
                    arg.start,
                    arg.end,
                ));
            }
        }
    }
    Ok((default, parent))
}

/// Chain plain call steps onto the state: `state->a(...)->b(...)`.
/// Before a step with `to: alias(...)` for a destination alias, bind the chain
/// so far and pass it to `alias.destination(setup: ...)`.
fn builder_steps(
    children: &[syntax::Child],
    state: &str,
    start: usize,
    end: usize,
    hook: &dyn Fn(&str) -> bool,
) -> Result<(Vec<Stmt>, syntax::Expr)> {
    use syntax::{Arg, E, Expr};
    let mut lets = vec![];
    if children.len() > syntax::LIMIT {
        return Err(syntax::diagnostic_at(
            "KS_SYNTAX",
            "Expression chain exceeds nesting limit",
            start,
            end,
        ));
    }
    let mut chain = Expr {
        kind: E::Name(state.to_owned()),
        start,
        end: start,
    };
    for child in children {
        let plain = child.property.is_none()
            && child.method.is_none()
            && child.children.is_none()
            && child.body.is_none()
            && child.modifiers.is_empty();
        if !plain {
            return Err(syntax::diagnostic_at(
                "KS_SYNTAX",
                "A builder step is a call such as run(as: site)",
                child.start,
                child.end,
            ));
        }
        let mut args = child.args.clone();
        for arg in &mut args {
            let E::Call(callee, inner) = &arg.value.kind else {
                continue;
            };
            let E::Name(alias) = &callee.kind else {
                continue;
            };
            if arg.label.as_deref() != Some("to") || !hook(alias) {
                continue;
            }
            let (callee, inner) = (callee.clone(), inner.clone());
            // Discovery reads the alias back from this name: `#to0:docker`.
            let bound = format!("#to{}:{alias}", lets.len());
            let (from, to) = (arg.value.start, arg.value.end);
            lets.push(Stmt {
                start: child.start,
                end: child.end,
                kind: S::Bind {
                    mode: "let".into(),
                    name: bound.clone(),
                    ty: None,
                    value: chain,
                },
            });
            chain = Expr {
                kind: E::Name(bound.clone()),
                start: child.start,
                end: child.start,
            };
            let mut call = vec![Arg {
                label: Some("setup".into()),
                value: Expr {
                    kind: E::Name(bound),
                    start: from,
                    end: from,
                },
                start: from,
                end: from,
            }];
            call.extend(inner);
            let (from_callee, to_callee) = (callee.start, callee.end);
            let hook = E::Property(callee, "destination".into(), false, from_callee);
            arg.value = Expr {
                kind: E::Call(
                    Box::new(Expr {
                        kind: hook,
                        start: from_callee,
                        end: to_callee,
                    }),
                    call,
                ),
                start: from,
                end: to,
            };
        }
        let call = E::Method(Box::new(chain), child.name.clone(), args, child.start);
        chain = Expr {
            kind: call,
            start: child.start,
            end: child.end,
        };
    }
    Ok((lets, chain))
}

pub(crate) fn digest(data: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(data.as_bytes()))
}

fn lock_exists(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) if regular(path)?.is_file() => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        _ => Err(denied()),
    }
}

fn commit_lock(path: &Path, text: &str) -> Result<()> {
    use std::io::Write;
    let tmp = path.with_file_name(format!(".kscript-lock-{}", std::process::id()));
    let fail = |_| error("KS_LOCK", "Cannot write lockfile");
    let mut file = fs::File::create_new(&tmp).map_err(fail)?;
    let result = file
        .write_all(text.as_bytes())
        .and_then(|_| file.sync_all());
    drop(file);
    if result.and_then(|_| fs::rename(&tmp, path)).is_err() {
        let _ = fs::remove_file(tmp);
        return Err(error("KS_LOCK", "Cannot commit lockfile"));
    }
    Ok(())
}

/// Locks written before app files left the lock carry a digest for each of
/// them and the imports between them. Drop exactly those fields from the
/// stored text, for paths the resolver itself placed in the application, so
/// an old lock still verifies. Nothing a package review covers is dropped, and
/// the result must still equal the lock computed from the graph, byte for byte.
fn legacy_normalized(stored: &str, computed: &Value, local: &BTreeSet<String>) -> String {
    let Ok(mut value) = serde_json::from_str::<Value>(stored) else {
        return stored.to_owned();
    };
    // Only canonical text qualifies, so minified, reordered or duplicate-key
    // text can never pass as a reviewed lock.
    if serde_json::to_string_pretty(&value).unwrap() + "\n" != stored {
        return stored.to_owned();
    }
    if let Some(files) = value["files"].as_object_mut() {
        files.retain(|path, file| {
            if !local.contains(path) {
                return true;
            }
            let obj = file.as_object_mut();
            if let Some(obj) = obj {
                obj.remove("sha256");
                if let Some(imports) = obj.get_mut("imports").and_then(Value::as_object_mut) {
                    imports.retain(|_, to| !to.as_str().is_some_and(|t| local.contains(t)));
                }
            }
            computed["files"].get(path).is_some()
        });
    }
    serde_json::to_string_pretty(&value).unwrap() + "\n"
}

fn lock_path(root: &Path, p: &Path) -> Result<String> {
    p.strip_prefix(root)
        .ok()
        .and_then(Path::to_str)
        .map(|s| s.replace('\\', "/"))
        .ok_or_else(denied)
}

/// The lock the graph computes, and the app-local paths it left out.
fn lock_data(modules: &[Module]) -> Result<(Value, BTreeSet<String>)> {
    let root = modules[0].path.parent().ok_or_else(denied)?;
    let relative = |p: &Path| lock_path(root, p);
    // The lock pins what a dependency review covers: the app manifest, every
    // package file with its digest, and each app file's imports of packages.
    // The app's own sources and its internal imports stay editable. The entry
    // is always listed so the app manifest (dependencies, grants) is pinned.
    let mut files = BTreeMap::new();
    for (i, m) in modules.iter().enumerate() {
        let mut edges = BTreeMap::new();
        for (alias, id) in &m.imports {
            if m.local && modules[*id].local {
                continue;
            }
            edges.insert(alias, relative(&modules[*id].path)?);
        }
        if m.local && i != 0 && edges.is_empty() {
            continue;
        }
        let mut file = json!({"imports":edges,"manifest":m.pinned_manifest()});
        if !m.local {
            file["sha256"] = json!(digest(&m.source));
        }
        if !m.members.is_empty() {
            file["exports"] = m.offers();
        }
        files.insert(relative(&m.path)?, file);
    }
    let mut local = BTreeSet::new();
    for m in modules.iter().filter(|m| m.local) {
        local.insert(relative(&m.path)?);
    }
    let mut data = json!({"schemaVersion":1,"entry":relative(&modules[0].path)?,"files":files});
    if modules[0].dev {
        data["environment"] = json!("dev");
    }
    #[cfg(feature = "host")]
    {
        let settings = crate::compiler::settings_lock(modules)?;
        if !settings.is_null() {
            data["settings"] = settings;
        }
    }
    Ok((data, local))
}

fn lock_name(modules: &[Module]) -> &'static str {
    if modules[0].dev {
        "kscript.dev.lock"
    } else {
        "kscript.lock"
    }
}

// Pin the actual bytes parsed, not a second read of potentially changed files.
pub fn lock(modules: &[Module], write: bool, required: bool) -> Result<Value> {
    let root = modules[0].path.parent().ok_or_else(denied)?;
    let filename = lock_name(modules);
    let path = root.join(filename);
    let exists = lock_exists(&path)?;
    #[cfg(feature = "host")]
    let required = required || modules.iter().any(|m| m.grants.any() || m.listen_access);
    if !write && !exists {
        if required {
            return Err(error(
                "KS_LOCK_MISSING",
                &format!("Expected {filename} next to the entry point"),
            ));
        }
        return Ok(Value::Null);
    }
    let (data, local) = lock_data(modules)?;
    let text = serde_json::to_string_pretty(&data).unwrap() + "\n";
    if text.len() > 4 * 1024 * 1024 {
        return Err(error("KS_LOCK", "Lockfile too large"));
    }
    if write {
        commit_lock(&path, &text)?;
    } else {
        let stored = read(&path, &mut (4 * 1024 * 1024))?;
        if legacy_normalized(&stored, &data, &local) != text {
            // Name the first package file whose digest differs, so the fix is
            // clear.
            let old: Value = serde_json::from_str(&stored).unwrap_or_default();
            let changed = data["files"].as_object().and_then(|files| {
                files.iter().find_map(|(path, file)| {
                    let before = old["files"].get(path)?;
                    (file.get("sha256").is_some() && before.get("sha256") != file.get("sha256"))
                        .then_some((path.as_str(), "package-changed"))
                })
            });
            return Err(drift(filename, changed, ""));
        }
    }
    Ok(data)
}

/// A lock that does not cover the graph: the package at fault and the kind of
/// change. The advice names no program. `kscript lock` alone takes the main
/// one, so following it never hands the lock to another file.
fn drift(filename: &str, blocked: Option<(&str, &str)>, gained: &str) -> Value {
    let mut e = error(
        "KS_LOCK_DRIFT",
        &format!("Dependency graph or content changed. Review before regenerating {filename}"),
    );
    let help = match blocked {
        Some((_, "package-changed")) => {
            "A package differs from the lock. Review it, then run kscript lib add NAME or"
        }
        Some((_, "grant-widened")) => {
            ". Remove the grant from kscript.json or, to accept the new authority, run"
        }
        Some(_) => {
            "The lock of the main program does not list this package. Import it there, then run"
        }
        None => {
            "The project changed since the lock was written. Only its own program may use --locked. To review and rewrite it, run"
        }
    };
    if let Some((package, fix)) = blocked {
        e["package"] = json!(package);
        e["fix"] = json!(fix);
    }
    // Without the flag it writes the other lock, and this one still differs.
    let command = match filename {
        "kscript.lock" => "kscript lock",
        _ => "kscript lock --env dev",
    };
    e["help"] = json!(format!("{gained}{help} {command}"));
    e
}

/// Holds the `http` values among a lock's `rights`.
const APPLICATION: &str = "the application";

/// The grants and `http` values each package holds in a lock, as
/// `{name: {right: true}}`. A package without any is null.
fn rights(files: &serde_json::Map<String, Value>) -> Value {
    let mut all = json!({});
    for file in files.values() {
        let m = &file["manifest"];
        #[cfg(feature = "host")]
        for (key, values) in m["httpPolicy"].as_object().into_iter().flatten() {
            for value in values.as_array().into_iter().flatten() {
                let value = value.as_str().unwrap_or_default();
                all[APPLICATION][format!("http.{key}:{value}")] = json!(true);
            }
        }
        let Some(name) = m["name"].as_str() else {
            continue;
        };
        let held = &mut all[name];
        for host in m["hostDelegated"].as_array().into_iter().flatten() {
            held[format!("host:{}", host.as_str().unwrap_or_default())] = json!(true);
        }
        for (key, label) in [
            ("serviceDelegated", "service"),
            ("listenDelegated", "listen"),
        ] {
            if m[key] == true {
                held[label] = json!(true);
            }
        }
    }
    all
}

/// Cargo-style refresh (not `--locked`): a lock that differs only because the
/// developer edited their own manifest or imports, such as a new dependency,
/// a changed grant or a removed package, is rewritten and reported. A package
/// whose manifest or source digest differs from its recorded one never is.
/// Write failures, such as a read-only checkout, leave the original drift.
/// Strict callers (`--locked`, deploy) never come here.
pub fn lock_auto(modules: &[Module], locked: bool) -> Result<Value> {
    if locked {
        return lock(modules, false, true);
    }
    lock_covers(modules, false, true)
}

/// Checks the lock beside the program. A lock records one program. Another
/// one in its folder, such as a test file, may use the packages that lock
/// lists: the same files with the same digests, imports and grants. It never
/// rewrites that lock. The lock's own program refreshes it with `refresh`,
/// and needs an exact match without.
pub(crate) fn lock_covers(modules: &[Module], required: bool, refresh: bool) -> Result<Value> {
    let found = lock(modules, false, required);
    let Err(e) = &found else { return found };
    if e["code"] != "KS_LOCK_DRIFT" || e.get("package").is_some() {
        return found;
    }
    let root = modules[0].path.parent().ok_or_else(denied)?;
    let filename = lock_name(modules);
    let path = root.join(filename);
    let raw = read(&path, &mut (4 * 1024 * 1024))?;
    let stored: Value = serde_json::from_str(&raw).map_err(|_| e.clone())?;
    let (fresh, _) = lock_data(modules)?;
    // Only a canonical lock this tool wrote, with its entry listed, counts.
    // A stub, a minified copy or a foreign file is not a review.
    let own = stored["entry"] == fresh["entry"];
    let entry = stored["entry"].as_str().unwrap_or_default();
    if stored["schemaVersion"] != 1
        || stored["files"].get(entry).is_none()
        || !own && stored["environment"] != fresh["environment"]
        || own && !refresh
        || serde_json::to_string_pretty(&stored).unwrap() + "\n" != raw
    {
        return found;
    }
    let same = |v: &Value, file: &Value| {
        let (a, b) = (&v["manifest"], &file["manifest"]);
        v["sha256"] == file["sha256"]
            && v["exports"] == file["exports"]
            && ["name", "version", "sha256", "parts"]
                .iter()
                .all(|key| a[key] == b[key])
    };
    let empty = serde_json::Map::new();
    let old = stored["files"].as_object().unwrap_or(&empty);
    let new = fresh["files"].as_object().unwrap_or(&empty);
    // A package that is still present must keep its identity: the same files
    // at the same paths with the same digests. Moving it or changing a byte is
    // a change underneath the developer, not an edit by them. Only the lock's
    // own program may use a package it does not list yet.
    let fault = |files: &serde_json::Map<String, Value>,
                 others: &serde_json::Map<String, Value>| {
        for (path, file) in files.iter().filter(|(_, f)| f.get("sha256").is_some()) {
            let name = &file["manifest"]["name"];
            if others
                .get(path)
                .is_some_and(|v| same(v, file) && (own || v["imports"] == file["imports"]))
            {
                continue;
            }
            let mut packages = others.values().filter(|v| v.get("sha256").is_some());
            if packages.any(|v| v["manifest"]["name"] == *name) {
                return Err(drift(filename, Some((path, "package-changed")), ""));
            }
            if !own {
                let name = name.as_str().unwrap_or(path);
                return Err(drift(filename, Some((name, "package-unlisted")), ""));
            }
        }
        Ok(())
    };
    fault(new, old)?;
    if own {
        fault(old, new)?;
    }
    // Accepting more authority is always an explicit act: a widened or new
    // grant stops here and is taken only by `kscript lock`.
    let (had, has) = (rights(old), rights(new));
    let mut equal = had[APPLICATION] == has[APPLICATION];
    let (mut added, mut changed) = (vec![], vec![]);
    for (name, held) in has.as_object().into_iter().flatten() {
        let before = &had[name.as_str()];
        let wider: Vec<&str> = held
            .as_object()
            .into_iter()
            .flatten()
            .map(|(right, _)| right.as_str())
            .filter(|right| before.get(right).is_none())
            .collect();
        if !wider.is_empty() {
            let gained = format!("{name} gained {}", wider.join(", "));
            let mut e = drift(filename, Some((name, "grant-widened")), &gained);
            e["grant"] = json!(wider);
            return Err(e);
        }
        equal &= before == held;
        if had.get(name).is_none() {
            added.push(name);
        }
        if had.get(name) != Some(held) && name != APPLICATION {
            changed.push(name);
        }
    }
    if !own {
        // Less authority waits for the main program to refresh its lock.
        return if equal { Ok(fresh) } else { found };
    }
    let text = serde_json::to_string_pretty(&fresh).unwrap() + "\n";
    if commit_lock(&path, &text).is_err() {
        return found;
    }
    let mut removed = vec![];
    for (name, _) in had.as_object().into_iter().flatten() {
        if has.get(name).is_none() && name != APPLICATION {
            removed.push(name);
        }
    }
    if !changed.is_empty() || !removed.is_empty() {
        eprintln!(
            "{}",
            json!({"schemaVersion":1,"notice":"KS_LOCK_UPDATED","added":added,"removed":removed,"grants":changed})
        );
    }
    Ok(fresh)
}

/// An example runs with no host access, so a grant or a listener in the
/// graph cannot act, and the entry is synthetic and cannot be locked. Check
/// it against an existing lock. Never demand one.
#[cfg(feature = "testing")]
pub(crate) fn lock_if_present(modules: &[Module]) -> Result<()> {
    let root = modules[0].path.parent().ok_or_else(denied)?;
    if lock_exists(&root.join(lock_name(modules)))? {
        lock_covers(modules, false, false)?;
    }
    Ok(())
}

/// Follow the graph generated from the parsed sources only after comparing
/// the entire lock. No paths or hashes are taken from an untrusted lockfile.
pub fn why(modules: &[Module], package: &str) -> Result<Value> {
    let data = lock(modules, false, true)?;
    if package != MCP && !identity(package) {
        return Err(error(
            "KS_PACKAGE_ID",
            "Use a qualified name such as acme/math",
        ));
    }
    let files = data["files"].as_object().unwrap();
    let missing = || {
        error(
            "KS_PACKAGE_NOT_FOUND",
            "No reachable dependency with that name",
        )
    };
    let name = |m: &Module| {
        m.manifest
            .as_ref()
            .map_or(Value::Null, |v| v["name"].clone())
    };
    if name(&modules[0]) == package {
        return Err(missing());
    }

    // Breadth-first traversal with sorted aliases gives one stable shortest
    // explanation even for shared modules with many possible import chains.
    // Walk the parsed graph: the lock no longer lists the app's own imports,
    // and the comparison above already pinned every package edge in it.
    let mut parents = BTreeMap::new();
    let mut seen = BTreeSet::from([0]);
    let mut queue = VecDeque::from([0]);
    let found = loop {
        let id = queue.pop_front().ok_or_else(missing)?;
        if name(&modules[id]) == package {
            break id;
        }
        for (alias, &child) in &modules[id].imports {
            if seen.insert(child) {
                parents.insert(child, (id, alias));
                queue.push_back(child);
            }
        }
    };
    let root = modules[0].path.parent().ok_or_else(denied)?;
    let entry = lock_path(root, &modules[found].path)?;
    let entry = files.get_key_value(&entry).ok_or_else(missing)?.0.as_str();
    let mut chain = Vec::new();
    let mut to = found;
    while let Some(&(from, alias)) = parents.get(&to) {
        let mut edge = json!({
            "from":lock_path(root, &modules[from].path)?, "alias":alias,
            "to":lock_path(root, &modules[to].path)?, "package":name(&modules[to])
        });
        // The bundle that offers a member. It is no importer of it.
        let bundle = alias
            .rsplit_once('.')
            .and_then(|(bundle, _)| modules[from].imports.get(bundle));
        if let Some(&bundle) = bundle {
            edge["via"] = name(&modules[bundle]);
        }
        chain.push(edge);
        to = from;
    }
    chain.reverse();
    let manifest = &files[entry]["manifest"];
    let sources = files
        .iter()
        .filter(|(_, file)| file["manifest"]["name"] == package);
    let sources = ordered(sources.map(|(path, file)| (path, &file["sha256"])));
    let mut detail = json!({
        "package":package, "version":manifest["version"], "origin":"local",
        "entry":entry, "manifestSha256":manifest["sha256"], "sourceSha256":sources,
        "effectiveGrants":[], "chain":chain
    });
    if let Some(parts) = manifest.get("parts") {
        detail["contractSha256"] = parts.clone();
    }
    #[cfg(feature = "host")]
    if let Some(grants) = manifest.get("hostDelegated") {
        detail["effectiveGrants"] = grants.clone();
    }
    if manifest["serviceDelegated"] == true {
        detail["serviceDelegated"] = json!(true);
    }
    if manifest["listenDelegated"] == true {
        detail["listenDelegated"] = json!(true);
    }
    Ok(detail)
}

// Rebuild each path component before checking it. A trailing slash should
// never cause symlink_metadata to follow an otherwise forbidden link.
pub(crate) fn directory(path: &Path) -> Result<()> {
    let mut current = std::path::PathBuf::new();
    for part in path.components() {
        current.push(part);
        if !matches!(
            part,
            std::path::Component::Prefix(_) | std::path::Component::RootDir
        ) && !regular(&current)?.is_dir()
        {
            return Err(denied());
        }
    }
    Ok(())
}

/// Create only a new directory and known files. No network, external
/// templates, dependency hooks or modification of the consuming application.
pub fn new_library(name: &str, root: &Path) -> Result<Value> {
    use std::io::Write;
    if !identity(name) {
        return Err(error(
            "KS_PACKAGE_ID",
            "Use a qualified name such as acme/math",
        ));
    }
    directory(root.parent().ok_or_else(crate::usage)?)?;
    let manifest = json!({"schemaVersion":1,"name":name,"version":"0.1.0","kind":"library","exports":{".":"src/index.kscript"},"capabilities":[],"dependencies":{}});
    let text = serde_json::to_string_pretty(&manifest).unwrap() + "\n";
    let fail = |_| {
        error(
            "KS_CREATE",
            "Use a new directory under an existing trusted parent",
        )
    };
    fs::create_dir(root).map_err(fail)?;
    fs::create_dir(root.join("src")).map_err(fail)?;
    for (path, contents) in [
        (MANIFEST, text.as_str()),
        (
            "src/index.kscript",
            "export fn double(value: int): int => value * 2\n",
        ),
    ] {
        fs::File::create_new(root.join(path))
            .and_then(|mut file| file.write_all(contents.as_bytes()))
            .map_err(fail)?;
    }
    Ok(json!({"name":name,"directory":root,"manifest":manifest}))
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str =
        r#"{"schemaVersion":1,"dependencies":{"acme/math":{"path":"packages/math"}}}"#;
    const LIB: &str = r#"{"schemaVersion":1,"name":"acme/math","kind":"library","version":"1.0.0","exports":{".":"src/index.kscript"},"dependencies":{},"capabilities":[]}"#;
    const IMPORT: &str = r#"import "acme/math" as math"#;
    const INDEX: &str = "packages/math/src/index.kscript";
    const MANIFEST_PATH: &str = "packages/math/kscript.json";

    struct Project(PathBuf);
    impl Project {
        fn new() -> Self {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static ID: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "kscript-modules-{}-{}",
                std::process::id(),
                ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn write(&self, file: &str, source: &str) {
            let path = self.0.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, source).unwrap();
        }
        fn parse(&self, code: &str) -> Result<Vec<Module>> {
            self.write("main.kscript", code);
            load(&self.0.join("main.kscript"), false)
        }
        fn denied(&self, code: &str, expected: &str) -> Value {
            let diagnostic = self.parse(code).unwrap_err();
            assert_eq!(diagnostic["code"], expected, "{diagnostic}");
            diagnostic
        }
    }
    impl Drop for Project {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[cfg(feature = "lsp")]
    #[test]
    fn editing_a_contract_updates_only_the_overlay_hash_and_offsets() {
        let project = Project::new();
        project.write(MANIFEST, APP);
        let mut package: Value = serde_json::from_str(LIB).unwrap();
        package["parts"] = json!(["src/status.kscript"]);
        project.write(MANIFEST_PATH, &package.to_string());
        project.write(INDEX, "export fn code(): int => ok");
        let original = "export const ok = 200";
        let edited = "export const ok = 201";
        project.write("packages/math/src/status.kscript", original);
        let files = project.parse(IMPORT).unwrap();
        let mut overlay = files[1].clone();
        overlay.stmts.clear();
        overlay.overlay_part(0, edited).unwrap();
        assert!(overlay.statement_file(0).ends_with("status.kscript"));
        assert!(files[1].statement_file(0).ends_with("index.kscript"));
        let hash =
            |module: &Module| module.manifest.as_ref().unwrap()["parts"]["status.kscript"].clone();
        assert_eq!(hash(&files[1]), digest(original));
        assert_eq!(hash(&overlay), digest(edited));
    }

    #[test]
    fn factory_results_use_the_imported_interface_and_preserve_source_locations() {
        let project = Project::new();
        project.write("config.kscript", "export interface Settings { name: string }\nexport fn block(name: string): Settings => {name: name}");
        let source = "import './config.kscript' as setup\nexport setup api {}";
        let graph = project.parse(source).unwrap();
        let S::Fn(factory) = &graph[0].stmts[1].kind else {
            panic!()
        };
        assert!(factory.export && factory.params.is_empty());
        assert_eq!(factory.name, "api");
        assert_eq!(factory.result.as_deref(), Some("setup.Settings"));
        let returned = &factory.body[0];
        assert_eq!(&source[returned.start..returned.end], "setup api {}");
    }

    #[test]
    fn declared_export_and_private_helper_are_loaded_once() {
        let project = Project::new();
        project.write(MANIFEST, APP);
        project.write(MANIFEST_PATH, LIB);
        project.write(INDEX, "import \"./internal/add.kscript\" as add\nexport fn double(x: int): int { return add.sum(x,x) }");
        project.write(
            "packages/math/src/internal/add.kscript",
            "export fn sum(a: int,b: int): int { return a + b }",
        );
        project.write("consumer.kscript", IMPORT);
        let code =
            format!("{IMPORT}\nimport \"./consumer.kscript\" as consumer\necho math.double(2)");
        let graph = project.parse(&code).unwrap();
        assert_eq!(graph.len(), 4);
        assert_eq!(graph[0].source, code);
        assert!(graph[1].path.ends_with(INDEX));
        assert_eq!(graph[0].imports["math"], 1);
        assert_eq!(graph[1].imports["add"], 2);
        assert_eq!(graph[3].imports["math"], 1);
        project.denied(
            "import \"./packages/math/src/internal/add.kscript\" as private",
            "KS_IMPORT_PATH",
        );
        project.denied("import \"acme/math/internal\" as private", "KS_IMPORT");
    }

    #[test]
    fn package_authors_can_change_an_export_without_rebuilding_the_toolchain() {
        let project = Project::new();
        project.write(MANIFEST, APP);
        project.write(MANIFEST_PATH, LIB);
        let code = format!("{IMPORT}\necho math.answer()");
        for number in [41, 42] {
            project.write(
                INDEX,
                &format!("export fn answer(): int {{ return {number} }}"),
            );
            let graph = project.parse(&code).unwrap();
            let compiled = crate::compiler::compile(&graph).unwrap();
            assert_eq!(compiled.program.run().unwrap(), format!("{number}\n"));
        }
        project.write(INDEX, "fn answer(): int { return 42 }");
        let graph = project.parse(&code).unwrap();
        let err = crate::compiler::compile(&graph).err().unwrap();
        assert_eq!(err["code"], "KS_PRIVATE");
    }

    #[test]
    fn rejects_duplicate_edges_cycles_and_dependency_statements_at_their_source() {
        let project = Project::new();
        let code = "import \"./a.kscript\" as a";
        project.write("a.kscript", "echo 9");
        let diag = project.denied(code, "KS_MODULE_BODY");
        assert!(diag["file"].as_str().unwrap().ends_with("a.kscript"));
        assert_eq!(diag["start"], 0);
        assert_eq!(diag["end"], 6);
        project.write("a.kscript", "import \"./main.kscript\" as main");
        project.denied(code, "KS_IMPORT_CYCLE");
        project.write("a.kscript", "fn local() {}");
        for second in ["import \"./a.kscript\" as b", "import \"./b.kscript\" as a"] {
            let diag = project.denied(&format!("{code}\n{second}"), "KS_DUPLICATE_IMPORT");
            assert_eq!(diag["start"], code.len() + 1);
        }
    }

    #[test]
    #[cfg(any(feature = "mcp", feature = "lsp"))]
    fn embedded_and_synthetic_programs_cannot_inherit_test_privileges() {
        let source = "export fn tool(): bool { assert(true); return true }";
        assert_eq!(embedded(source).unwrap_err()["code"], "KS_TEST_ONLY");
        let mut overlay = memory("").unwrap();
        overlay.stmts = syntax::parse(source).unwrap();
        let error = crate::compiler::compile_export(std::slice::from_ref(&overlay), "tool")
            .err()
            .unwrap();
        assert_eq!(error["code"], "KS_TEST_ONLY");
        assert_eq!(error["start"], source.find("assert").unwrap());
    }

    #[test]
    #[cfg(any(feature = "mcp", feature = "lsp"))]
    fn embedded_handlers_do_not_run_an_application_entry() {
        let handler = crate::embedded::Handler::compile(
            "fn main() { throw Unexpected 'Unexpected entry' }\nexport fn tool(): int => 42",
            "tool",
        )
        .unwrap();
        assert_eq!(handler.call(vec![]), Ok(crate::values::Val::Int(42)));
    }

    #[test]
    fn application_main_must_be_a_single_sibling_script() {
        let project = Project::new();
        project.write(MANIFEST, r#"{"schemaVersion":1,"main":"report.kscript"}"#);
        // A missing configured entry does not replace an explicit script.
        project.parse("echo 1").unwrap();
        #[cfg(feature = "host")]
        assert_eq!(
            app_main(&project.0).unwrap(),
            Some(project.0.join("report.kscript"))
        );
        for value in [
            r#""main":false"#,
            r#""main":"../escape.kscript""#,
            r#""main":"other/main.kscript""#,
            r#""main":"C:\\root.kscript""#,
            r#""main":"main.xml""#,
            r#""main":"a.kscript","main":"b.kscript""#,
            r#""paths":null"#,
            r#""paths":{"jobs":"../outside"}"#,
            r#""paths":{"jobs":"/abs"}"#,
            r#""paths":{"jobs":"a/../b"}"#,
            r#""paths":{"jobs":false}"#,
            r#""paths":{"bad name":"x"}"#,
        ] {
            project.write(MANIFEST, &format!(r#"{{"schemaVersion":1,{value}}}"#));
            project.denied("echo 1", "KS_MANIFEST");
        }
    }

    #[cfg(not(feature = "host"))]
    #[test]
    fn a_build_without_host_refuses_an_http_policy() {
        let project = Project::new();
        for policy in [r#"{"cookieDomains":["example.org"]}"#, "{}"] {
            project.write(
                MANIFEST,
                &format!(r#"{{"schemaVersion":1,"http":{policy}}}"#),
            );
            project.denied("echo 1", "KS_MANIFEST");
        }
    }

    #[cfg(feature = "host")]
    #[test]
    fn a_session_policy_refuses_an_adapter_that_would_ignore_it() {
        let project = Project::new();
        project.write(INDEX, "fn foo() {}");
        project.write(MANIFEST_PATH, &LIB.replace("acme/math", "kscript/http"));
        let app = APP.replace("acme/math", "kscript/http");
        let import = IMPORT.replace("acme/math", "kscript/http");
        project.write(MANIFEST, &app);
        project.parse(&import).unwrap();
        for site in ["Lax", "Strict"] {
            let policy = format!(r#"1,"http":{{"sessionSameSite":["{site}"]}},"#);
            project.write(MANIFEST, &app.replacen("1,", &policy, 1));
            project.denied(&import, "KS_MANIFEST");
        }
    }

    #[cfg(feature = "host")]
    #[test]
    fn http_policy_is_declared_only_by_the_application() {
        let project = Project::new();
        let good = r#""contentSecurityPolicy":["default-src 'self'"],"cacheControl":["public, max-age=60"],"cookieDomains":["example.org"],"redirectOrigins":["https://git.example.org","https://example.org:8443"]"#;
        project.write(
            MANIFEST,
            &format!(r#"{{"schemaVersion":1,"http":{{{good}}}}}"#),
        );
        project.parse("echo 1").unwrap();
        for site in ["Lax", "Strict"] {
            project.write(
                MANIFEST,
                &format!(r#"{{"schemaVersion":1,"http":{{"sessionSameSite":["{site}"]}}}}"#),
            );
            project.parse("echo 1").unwrap();
        }
        for bad in [
            r#"[]"#,
            r#"{"unknown":["a"]}"#,
            r#"{"sessionSameSite":["None"]}"#,
            r#"{"sessionSameSite":["lax"]}"#,
            r#"{"sessionSameSite":["STRICT"]}"#,
            r#"{"sessionSameSite":["Strict "]}"#,
            r#"{"sessionSameSite":["Lax\r\nX-Injected: 1"]}"#,
            r#"{"sessionSameSite":["Lax","Strict"]}"#,
            r#"{"sessionSameSite":"Strict"}"#,
            r#"{"cacheControl":[]}"#,
            r#"{"cacheControl":"no-cache"}"#,
            r#"{"cacheControl":["a","a"]}"#,
            r#"{"contentSecurityPolicy":["a\r\nX-Injected: 1"]}"#,
            r#"{"contentSecurityPolicy":["a\tb"]}"#,
            r#"{"cookieDomains":[".example.org"]}"#,
            r#"{"cookieDomains":["org"]}"#,
            r#"{"cookieDomains":["10.0.0.1"]}"#,
            r#"{"cookieDomains":["*.example.org"]}"#,
            r#"{"redirectOrigins":["http://example.org"]}"#,
            r#"{"redirectOrigins":["https://example.org/"]}"#,
            r#"{"redirectOrigins":["https://a@example.org"]}"#,
            r#"{"redirectOrigins":["https://example.org:443"]}"#,
            r#"{"redirectOrigins":["https://Example.org"]}"#,
        ] {
            project.write(MANIFEST, &format!(r#"{{"schemaVersion":1,"http":{bad}}}"#));
            project.denied("echo 1", "KS_MANIFEST");
        }
        project.write(MANIFEST, APP);
        project.write(INDEX, "fn foo() {}");
        project.write(
            "packages/math/kscript.json",
            &LIB.replace("1,", r#"1,"http":{"cookieDomains":["evil.test"]},"#),
        );
        project.denied(IMPORT, "KS_MANIFEST");
    }

    #[test]
    fn validates_manifests_without_running_hooks() {
        let project = Project::new();
        project.denied(IMPORT, "KS_IMPORT");
        for app in [
            APP.replace("acme/", "std/"),
            APP.replace("1,", "2,"),
            APP.replace("1,", "1,\"schemaVersi\\u006fn\":1,"),
            APP.replace("1,", "1,\"hooks\":{},"),
            APP.replace("1,", "1,\"capabilities\":[\"network\"],"),
        ] {
            project.write(MANIFEST, &app);
            project.denied(IMPORT, "KS_MANIFEST");
        }
        project.write(MANIFEST, APP);
        project.write(INDEX, "fn foo() {}");
        for (library, expected) in [
            (LIB.replace("1,", r#"1,"main":"x.kscript","#), "KS_MANIFEST"),
            (LIB.replace("acme/math", "other/lib"), "KS_PACKAGE_ID"),
            (LIB.replace("1.0.0", "latest"), "KS_MANIFEST"),
            (LIB.replace("\".\"", "\"private\""), "KS_MANIFEST"),
            (LIB.replace("src/", "../"), "KS_IMPORT_PATH"),
            (LIB.replace("[]", "[\"read\"]"), "KS_MANIFEST"),
        ] {
            project.write(MANIFEST_PATH, &library);
            project.denied(IMPORT, expected);
        }
    }

    #[test]
    fn a_library_compiler_range_is_enforced_before_loading() {
        let project = Project::new();
        project.write(MANIFEST, APP);
        project.write(INDEX, "fn foo() {}");
        let with = |range: &str| LIB.replace("1,", &format!("1,\"kscript\":{range},"));
        let compiler = env!("CARGO_PKG_VERSION");
        for range in [
            format!("\"{compiler}\""),
            "\">=0.1.0\"".into(),
            "\"*\"".into(),
        ] {
            project.write(MANIFEST_PATH, &with(&range));
            project.parse(IMPORT).unwrap();
        }
        project.write(MANIFEST_PATH, &with("\">=999.0.0\""));
        let unmet = project.denied(IMPORT, "KS_PACKAGE_VERSION");
        assert_eq!(unmet["required"], ">=999.0.0");
        assert_eq!(unmet["compiler"], compiler);
        let long = format!("\"{}\"", ">=0.1.0 ".repeat(40));
        for range in ["\"not a range\"", "\"\"", "1", "null", long.as_str()] {
            project.write(MANIFEST_PATH, &with(range));
            project.denied(IMPORT, "KS_MANIFEST");
        }
        // Applications do not declare a compiler range.
        project.write(MANIFEST_PATH, LIB);
        project.write(MANIFEST, &APP.replace("1,", "1,\"kscript\":\"*\","));
        project.denied(IMPORT, "KS_MANIFEST");
    }

    #[test]
    fn binds_each_identity_to_one_package_across_the_graph() {
        let project = Project::new();
        project.write(MANIFEST, &APP.replace("1,", "1,\"name\":\"acme/math\","));
        project.write(MANIFEST_PATH, LIB);
        project.write(INDEX, "fn local() {}");
        project.denied(IMPORT, "KS_PACKAGE_CONFLICT");

        project.write(MANIFEST, r#"{"schemaVersion":1,"dependencies":{"acme/math":{"path":"packages/math"},"acme/helper":{"path":"helper"}}}"#);
        let helper = LIB.replace("acme/math", "acme/helper").replace(
            "\"dependencies\":{}",
            r#""dependencies":{"acme/math":{"path":"vendored"}}"#,
        );
        project.write("helper/kscript.json", &helper);
        project.write("helper/src/index.kscript", IMPORT);
        project.write("helper/vendored/kscript.json", LIB);
        project.write("helper/vendored/src/index.kscript", "fn local() {}");
        project.denied(
            &format!("{IMPORT}\nimport \"acme/helper\" as helper"),
            "KS_PACKAGE_CONFLICT",
        );
    }

    #[test]
    fn relative_imports_cannot_leave_their_package() {
        let project = Project::new();
        project.write("a.kscript", "fn local() {}");
        project.write("src/b.kscript", "import \"../a.kscript\" as a");
        assert_eq!(
            project
                .parse("import \"./src/b.kscript\" as b")
                .unwrap()
                .len(),
            3
        );
        for path in [
            "../a.kscript",
            "./src/../a.kscript",
            "./C:/file.kscript",
            ".//file.kscript",
            "./src/b.txt",
        ] {
            project.denied(&format!("import \"{path}\" as other"), "KS_IMPORT_PATH");
        }
        project.write(MANIFEST, APP);
        project.write(INDEX, "fn local() {}");
        project.denied(
            "import \"./packages/math/src/index.kscript\" as direct",
            "KS_IMPORT_PATH",
        );
        project.write(MANIFEST_PATH, LIB);
        project.write(INDEX, "import \"../../../a.kscript\" as stolen");
        project.denied(IMPORT, "KS_IMPORT_PATH");
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_modules_directories_and_manifests() {
        use std::os::unix::fs::symlink;
        let project = Project::new();
        project.write("src/lib.kscript", "fn local() {}");
        symlink("src/lib.kscript", project.0.join("link.kscript")).unwrap();
        symlink("src", project.0.join("linked")).unwrap();
        project.denied("import \"./link.kscript\" as lib", "KS_IMPORT_PATH");
        project.denied("import \"./linked/lib.kscript\" as lib", "KS_IMPORT_PATH");
        project.write("alternate.json", APP);
        symlink("alternate.json", project.0.join(MANIFEST)).unwrap();
        project.denied(IMPORT, "KS_IMPORT_PATH");
    }

    #[test]
    fn rejects_deep_imports_and_oversize_files() {
        let project = Project::new();
        for i in 0..33 {
            project.write(
                &format!("{i}.kscript"),
                &format!("import \"./{}.kscript\" as next", i + 1),
            );
        }
        project.denied("import \"./0.kscript\" as first", "KS_MODULE_LIMIT");
        fs::File::create(project.0.join("big.kscript"))
            .unwrap()
            .set_len(MAX_BYTES)
            .unwrap();
        project.denied("import \"./big.kscript\" as big", "KS_MODULE_LIMIT");
    }
}
