//! Packages from git repositories: `lib add` by address or by the name of a
//! package of a listed repository, `lib update` for them, and the list of
//! repositories. The whole graph is resolved and checked before a file of the
//! project changes. A package gets no right, and nothing of it runs.
use super::change::{Change, exact, missing};
use super::git::{Repository, address, hash};
use super::install::{self, Check, Release};
use super::*;
use crate::version::Version;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const SOURCE: usize = 256 * 1024;
/// How often resolution starts again with one more range to meet.
const ROUNDS: usize = 64;
/// How many versions are read to find one that this compiler can load.
const TRIED: usize = 16;
/// How many packages one command may lead to.
const PACKAGES: usize = 64;

/// Each chosen package by name, with how it came to be wanted.
type Chosen = BTreeMap<String, (Found, Vec<String>)>;

/// A repository, and the folder in it of a package.
type Key = (String, Option<String>);

/// What `lib add` was given, apart from the catalogue and local folders.
pub(super) enum Spec<'a> {
    Address {
        url: &'a str,
        dir: Option<&'a str>,
        version: Option<&'a str>,
    },
    Name {
        name: &'a str,
        version: Option<&'a str>,
    },
}

/// `URL[#DIR][@VERSION]` or `owner/name[@VERSION]`.
pub(super) fn spec(text: &str) -> Option<Spec<'_>> {
    if let Some((scheme, rest)) = text.split_once("://") {
        // The first `@` of the path: before it may be a user, and a tag may
        // hold a slash.
        let start = scheme.len() + 3 + rest.find('/')?;
        let (place, version) = match text[start..].split_once('@') {
            Some((path, version)) => (&text[..start + path.len()], Some(version)),
            None => (text, None),
        };
        let (url, dir) = match place.split_once('#') {
            Some((url, dir)) => (url, Some(dir)),
            None => (place, None),
        };
        return Some(Spec::Address { url, dir, version });
    }
    let (name, version) = match text.split_once('@') {
        Some((name, version)) => (name, Some(version)),
        None => (text, None),
    };
    (identity(name) && !name.starts_with("kscript/")).then_some(Spec::Name { name, version })
}

fn unavailable(id: &str, message: &str) -> Value {
    let mut e = error("KS_PACKAGE_VERSION", message);
    e["package"] = json!(id);
    e
}

/// Where a line or a dependency says its package is.
fn origin(id: &str, line: &Value) -> Key {
    let url = line["git"].as_str().map(str::to_owned);
    let url = url.unwrap_or_else(|| format!("https://github.com/{id}"));
    (url, line["dir"].as_str().map(str::to_owned))
}

/// A version tag of one package of a repository, or what was named instead.
#[derive(Clone)]
struct Candidate {
    /// The version that its tag names, as `Version` reads it.
    version: Option<String>,
    tag: Option<String>,
    commit: String,
}

fn parsed(version: &str) -> Option<Version> {
    Version::parse(version).ok()
}

/// The version tags of the package in `dir`, newest first.
fn versions(tags: &BTreeMap<String, String>, dir: Option<&str>) -> Vec<Candidate> {
    let mut found: Vec<Candidate> = tags
        .iter()
        .filter_map(|(tag, commit)| {
            let rest = match dir {
                Some(dir) => tag.strip_prefix(dir)?.strip_prefix('/')?,
                None => tag,
            };
            let version = Version::parse(rest).ok()?;
            Some(Candidate {
                version: Some(version.text),
                tag: Some(tag.clone()),
                commit: commit.clone(),
            })
        })
        .collect();
    found.sort_by(|a, b| {
        let version = |c: &Candidate| c.version.as_deref().and_then(parsed);
        match (version(b), version(a)) {
            (Some(b), Some(a)) => b.compare(&a),
            _ => std::cmp::Ordering::Equal,
        }
    });
    found
}

fn stable(version: &str) -> bool {
    !version.split('+').next().unwrap_or_default().contains('-')
}

/// `latest`, `1` or `1.2`: the numbers that a version has to start with.
fn series(selector: &str) -> Option<Vec<&str>> {
    if matches!(selector, "latest" | "stable") {
        return Some(vec![]);
    }
    let selector = selector.strip_prefix('v').unwrap_or(selector);
    let parts: Vec<&str> = selector.split('.').collect();
    let number = |part: &&str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    (parts.len() < 3 && parts.iter().all(number)).then_some(parts)
}

/// What `typed` leaves of the versions, newest first. A branch is never
/// followed, and a release candidate is taken only when it is named.
fn selected(
    id: &str,
    typed: Option<&str>,
    tags: &BTreeMap<String, String>,
    dir: Option<&str>,
) -> Result<Vec<Candidate>> {
    let selector = typed.unwrap_or("latest");
    if hash(selector) {
        return Ok(vec![Candidate {
            version: None,
            tag: None,
            commit: selector.to_owned(),
        }]);
    }
    let all = versions(tags, dir);
    if let Ok(wanted) = Version::parse(selector) {
        let same: Vec<Candidate> = all
            .into_iter()
            .filter(|c| {
                let version = c.version.as_deref().and_then(parsed);
                version.is_some_and(|v| v.compare(&wanted).is_eq())
            })
            .collect();
        if same.iter().any(|c| c.commit != same[0].commit) {
            return Err(unavailable(
                id,
                "Two tags of this version point to different commits. Name the commit",
            ));
        }
        return Ok(same);
    }
    if let Some(series) = series(selector) {
        let fits = |c: &Candidate| {
            c.version
                .as_ref()
                .is_some_and(|v| stable(v) && series.iter().zip(v.split('.')).all(|(a, b)| *a == b))
        };
        return Ok(all.into_iter().filter(fits).collect());
    }
    let named = dir.map(|dir| format!("{dir}/{selector}"));
    let tag = named
        .filter(|tag| tags.contains_key(tag))
        .unwrap_or_else(|| selector.to_owned());
    let commit = tags.get(&tag).ok_or_else(|| {
        unavailable(
            id,
            "The repository has no tag of this name. A commit is its 40 characters, and a branch is never followed",
        )
    })?;
    Ok(vec![Candidate {
        version: None,
        commit: commit.clone(),
        tag: Some(tag),
    }])
}

/// One package at one commit, as it was read.
struct Found {
    id: String,
    key: Key,
    info: Value,
    line: Value,
    manifest: String,
    source: String,
    parts: Vec<String>,
    licence: Option<String>,
}

impl Found {
    fn version(&self) -> &str {
        self.line["version"].as_str().unwrap_or_default()
    }

    /// The packages that it shares, with what each says of them.
    fn needs(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.info["dependencies"].as_object().into_iter().flatten()
    }

    fn files(&self) -> Result<Vec<(&str, &str)>> {
        let names = part_names(&self.info)?;
        let mut files = vec![
            (MANIFEST, self.manifest.as_str()),
            ("src/index.kscript", self.source.as_str()),
        ];
        files.extend(names.into_iter().zip(self.parts.iter().map(String::as_str)));
        files.extend(self.licence.as_deref().map(|text| ("LICENSE", text)));
        Ok(files)
    }
}

/// Allowed without being named: exactly this host, on the usual ports.
const APPROVED: [&str; 2] = ["https://github.com", "ssh://github.com"];

/// The server of an address: its scheme, host and port, without a user.
fn server(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let authority = rest
        .split_once('/')
        .map_or(rest, |(authority, _)| authority);
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let usual = match scheme {
        "https" => ":443",
        _ => ":22",
    };
    let host = host.strip_suffix(usual).unwrap_or(host);
    format!("{scheme}://{}", host.to_ascii_lowercase())
}

/// The repositories of one command, each read once, from the servers that the
/// person named and no other.
struct Sources {
    /// Named in the command, or in the list of this computer.
    named: BTreeSet<String>,
    until: Instant,
    read: BTreeMap<String, (Repository, BTreeMap<String, String>)>,
}

impl Sources {
    /// `typed` is the address that the command holds, if it holds one. What a
    /// project lists or locks names no server: it may come from anywhere.
    fn new(typed: Option<&str>) -> Result<Self> {
        let mut named: BTreeSet<String> = of_computer()?.iter().map(|url| server(url)).collect();
        named.extend(APPROVED.map(str::to_owned));
        named.extend(typed.map(server));
        Ok(Self {
            named,
            until: Instant::now() + Duration::from_secs(super::git::SECONDS),
            read: BTreeMap::new(),
        })
    }

    /// Refuses an address before anything is sent to it. `chain` is how a
    /// package came to ask for it.
    fn allowed(&self, url: &str, package: Option<&str>, chain: &[String]) -> Result<()> {
        // It goes into a command that the person may copy.
        if !address(url) {
            Repository::new(url, self.until)?;
        }
        if self.named.contains(&server(url)) {
            return Ok(());
        }
        let mut e = error(
            "KS_GRANT",
            "A server that you have not named. Nothing was sent to it",
        );
        e["address"] = json!(url);
        if let Some(by) = chain.last() {
            e["package"] = json!(by);
            e["chain"] = json!(chain);
        } else if let Some(package) = package {
            e["package"] = json!(package);
        }
        e["help"] = json!(format!(
            "Nothing was changed. To allow this server on this computer: kscript lib repo add {url} --global"
        ));
        Err(e)
    }

    fn open(&mut self, url: &str) -> Result<&(Repository, BTreeMap<String, String>)> {
        if !self.read.contains_key(url) {
            self.allowed(url, None, &[])?;
            let repository = Repository::new(url, self.until)?;
            let tags = repository.tags()?;
            self.read.insert(url.to_owned(), (repository, tags));
        }
        Ok(&self.read[url])
    }

    /// The folders of a repository that hold packages with versions.
    fn folders(&mut self, url: &str) -> Result<BTreeSet<String>> {
        let (_, tags) = self.open(url)?;
        let folder = |tag: &String| {
            let (dir, version) = tag.split_once('/')?;
            (identifier_part(dir) && Version::parse(version).is_ok()).then(|| dir.to_owned())
        };
        Ok(tags.keys().filter_map(folder).collect())
    }

    /// The package of `key` at one commit, or nothing where it has none.
    fn read(&mut self, key: &Key, at: &Candidate) -> Result<Option<Found>> {
        let (url, dir) = key;
        let (repository, _) = self.open(url)?;
        repository.fetch(&at.commit, at.tag.as_deref())?;
        let folder = dir.as_ref().map_or(String::new(), |dir| format!("{dir}/"));
        let get =
            |file: &str, limit| repository.read(&at.commit, &format!("{folder}{file}"), limit);
        let Some(manifest) = get(MANIFEST, 65536)? else {
            return Ok(None);
        };
        let info: Value = serde_json::from_str(&manifest).map_err(|_| manifest_error())?;
        let id = info["name"].as_str().ok_or_else(manifest_error)?.to_owned();
        let must = |file: &str, limit| {
            get(file, limit)?.ok_or_else(|| {
                let mut e = unavailable(&id, "That commit has no such file");
                e["file"] = json!(file);
                e
            })
        };
        let source = must("src/index.kscript", SOURCE)?;
        let parts = part_names(&info)?
            .into_iter()
            .map(|part| must(part, SOURCE))
            .collect::<Result<Vec<_>>>()?;
        let licence = get("LICENSE", 65536)?;
        let mut line = json!({
            "version": info["version"],
            "commit": at.commit,
            "sha256": publisher::sha256(&digest(&manifest), &package_digest(&source, &parts)),
        });
        // The repository of the same name on GitHub needs no address.
        if *url != format!("https://github.com/{id}") || dir.is_some() {
            line["git"] = json!(url);
        }
        if let Some(dir) = dir {
            line["dir"] = json!(dir);
        }
        if !publisher::line(&id, &line) {
            let mut e = unavailable(
                &id,
                "A package from git is called owner/name, not like kscript, and has a version such as 1.2.0",
            );
            e["address"] = json!(url);
            return Err(e);
        }
        Ok(Some(Found {
            id,
            key: key.clone(),
            info,
            line,
            manifest,
            source,
            parts,
            licence,
        }))
    }

    /// The newest of what is named that meets every range and that this
    /// compiler can load.
    fn pick(
        &mut self,
        key: &Key,
        typed: Option<&str>,
        ranges: &[(String, String)],
        called: &str,
    ) -> Result<Found> {
        let (url, dir) = key;
        let tags = self.open(url)?.1.clone();
        let exact = typed.is_some_and(|t| series(t).is_none());
        let candidates = selected(called, typed, &tags, dir.as_deref())?;
        if candidates.is_empty() {
            let folders = self.folders(url)?;
            let mut e = unavailable(called, "The repository has no tag of such a version");
            e["address"] = json!(url);
            if dir.is_none() && !folders.is_empty() {
                e["message"] = json!("This repository has several packages: add one as URL#NAME");
                e["packages"] = json!(folders);
            }
            return Err(e);
        }
        let meets = |version: &str| met(version, ranges);
        let fitting = candidates
            .iter()
            .filter(|c| c.version.as_deref().is_none_or(meets));
        let mut unmet = None;
        for candidate in fitting.take(TRIED) {
            let Some(found) = self.read(key, candidate)? else {
                return Err(unavailable(called, "That commit has no kscript.json here"));
            };
            if let Some(version) = candidate.version.as_deref().and_then(parsed)
                && !parsed(found.version()).is_some_and(|v| v.compare(&version).is_eq())
            {
                return Err(unavailable(
                    &found.id,
                    "The kscript.json at this tag names another version",
                ));
            }
            if !meets(found.version()) {
                continue;
            }
            let compiler = found.info["kscript"].as_str();
            match compiler.map(crate::modules::compiler_meets) {
                Some(Err(mut e)) => {
                    e["package"] = json!(found.id);
                    if exact {
                        return Err(e);
                    }
                    unmet.get_or_insert(e);
                }
                _ => return Ok(found),
            }
        }
        Err(unmet.unwrap_or_else(|| {
            let mut e = unavailable(called, "No version meets every range that asks for it");
            e["ranges"] = json!(
                ranges
                    .iter()
                    .map(|(range, chain)| json!({"range": range, "from": chain}))
                    .collect::<Vec<_>>()
            );
            e
        }))
    }
}

/// Whether the version is in every range.
fn met(version: &str, ranges: &[(String, String)]) -> bool {
    let version = parsed(version);
    ranges.iter().all(|(range, _)| {
        version
            .as_ref()
            .is_some_and(|v| v.satisfies_package(range).unwrap_or(false))
    })
}

/// A package that was asked for.
struct Want {
    key: Key,
    /// What was typed, for one that the person named.
    typed: Option<String>,
    /// How it came to be wanted.
    chain: Vec<String>,
    /// The name that a dependency gave it.
    name: Option<String>,
    /// The person named it, so its line may move.
    named: bool,
}

/// The line of a package of the project that came from git.
fn line<'a>(data: &'a Value, app: &Package, id: &str) -> Option<&'a Value> {
    app.dependencies.get(id)?.published.as_ref()?;
    data["dependencies"].get(id)
}

fn moves(line: &Value, found: &Found) -> bool {
    line["commit"] != found.line["commit"]
}

/// A line moves only while it holds no right and its folder is as it was added.
fn may_move(root: &Path, id: &str, old: &Value) -> Result<()> {
    let plain = old.as_object().is_some_and(|line| {
        line.keys().all(|key| {
            matches!(
                key.as_str(),
                "version" | "commit" | "sha256" | "git" | "dir"
            )
        })
    });
    if !plain {
        let mut e = install::conflict(
            id,
            "This line holds rights. Remove it, add the new commit, read the code and write them again",
        );
        e["help"] = json!("New code would run under rights that were given to the old.");
        return Err(e);
    }
    let at = publisher::folder(id);
    if !missing(&root.join(&at)) && !exact(&root.join(&at), old) {
        return Err(super::change::occupied(id, &at));
    }
    Ok(())
}

/// Every package that the wants lead to, and the catalogue libraries that they
/// share. One version of each, chosen before anything is written.
fn resolve(
    sources: &mut Sources,
    app: &Package,
    data: &Value,
    wants: &[Want],
) -> Result<(Chosen, BTreeSet<String>)> {
    // The ranges that are known: of the packages that the project has, then of
    // those that this command reads.
    let mut ranges: BTreeMap<Key, Vec<(String, String)>> = BTreeMap::new();
    for (id, dep) in &app.dependencies {
        if wants
            .iter()
            .any(|w| w.named && line(data, app, id).is_some_and(|l| origin(id, l) == w.key))
        {
            continue;
        }
        let Some(path) = dep.path.as_ref().filter(|_| dep.published.is_some()) else {
            continue;
        };
        let Ok(text) = read(&app.root.join(path).join(MANIFEST), &mut 65536) else {
            continue;
        };
        let info: Value = serde_json::from_str(&text).map_err(|_| manifest_error())?;
        for (needed, spec) in info["dependencies"].as_object().into_iter().flatten() {
            if let (Some(_), Some(range)) = (spec["git"].as_str(), spec["version"].as_str()) {
                let entry = ranges.entry(origin(needed, spec)).or_default();
                entry.push((range.to_owned(), id.clone()));
            }
        }
    }
    'again: for _ in 0..ROUNDS {
        let mut chosen: Chosen = BTreeMap::new();
        let mut keys: BTreeMap<Key, String> = BTreeMap::new();
        let mut shared = BTreeSet::new();
        let mut loose: Vec<(String, Vec<String>)> = vec![];
        let mut queue: VecDeque<Want> = wants
            .iter()
            .map(|w| Want {
                key: w.key.clone(),
                typed: w.typed.clone(),
                chain: w.chain.clone(),
                name: w.name.clone(),
                named: w.named,
            })
            .collect();
        while let Some(want) = queue.pop_front() {
            let none = vec![];
            let asked = ranges.get(&want.key).unwrap_or(&none);
            let called = want.name.clone().unwrap_or_else(|| want.key.0.clone());
            if let Some(id) = keys.get(&want.key) {
                match met(chosen[id].0.version(), asked) {
                    true => continue,
                    false => continue 'again,
                }
            }
            // One that the project has stays where it is.
            let held = want.name.as_ref().filter(|_| !want.named);
            if let Some(id) = held
                && app.dependencies.contains_key(id)
            {
                let old = line(data, app, id).filter(|old| origin(id, old) == want.key);
                let Some(old) = old else {
                    return Err(clash(id, &want.chain));
                };
                if !met(old["version"].as_str().unwrap_or_default(), asked) {
                    let mut e =
                        install::conflict(id, "The version that the project has does not fit");
                    e["chain"] = json!(want.chain);
                    e["help"] = json!(format!("Run kscript lib update {id}, then add again."));
                    return Err(e);
                }
                continue;
            }
            sources.allowed(&want.key.0, want.name.as_deref(), &want.chain)?;
            let found = sources.pick(&want.key, want.typed.as_deref(), asked, &called)?;
            let id = found.id.clone();
            if want.name.as_ref().is_some_and(|name| *name != id) {
                let mut e =
                    install::conflict(&id, "The package there has another name than asked for");
                e["chain"] = json!(want.chain);
                return Err(e);
            }
            if chosen.contains_key(&id) {
                return Err(clash(&id, &want.chain));
            }
            if app.dependencies.contains_key(&id)
                && line(data, app, &id).is_none_or(|old| origin(&id, old) != want.key)
            {
                return Err(clash(&id, &want.chain));
            }
            let mut chain = want.chain.clone();
            chain.push(id.clone());
            for (needed, spec) in found.needs() {
                if spec["shared"] != true {
                    return Err(publisher::refused());
                }
                if needed.starts_with("kscript/") {
                    shared.insert(needed.clone());
                    continue;
                }
                let (Some(_), Some(range)) = (spec["git"].as_str(), spec["version"].as_str())
                else {
                    loose.push((needed.clone(), chain.clone()));
                    continue;
                };
                if !identity(needed) || !publisher::origin(spec) {
                    return Err(manifest_error());
                }
                if chain.contains(needed) {
                    let mut e = error("KS_IMPORT_CYCLE", "Packages that need each other");
                    let mut cycle = chain.clone();
                    cycle.push(needed.clone());
                    e["chain"] = json!(cycle);
                    return Err(e);
                }
                let key = origin(needed, spec);
                let entry = ranges.entry(key.clone()).or_default();
                let asked = (range.to_owned(), chain.join(" -> "));
                if !entry.contains(&asked) {
                    entry.push(asked);
                }
                queue.push_back(Want {
                    key,
                    typed: None,
                    chain: chain.clone(),
                    name: Some(needed.clone()),
                    named: false,
                });
            }
            if chosen.len() >= PACKAGES {
                return Err(error(
                    "KS_MODULE_LIMIT",
                    "Too many packages need each other",
                ));
            }
            keys.insert(want.key.clone(), id.clone());
            chosen.insert(id, (found, want.chain));
        }
        if let Some((id, chain)) = loose
            .into_iter()
            .find(|(id, _)| !app.dependencies.contains_key(id) && !chosen.contains_key(id))
        {
            let mut e = unavailable(
                &id,
                "A package needs this one and does not say where it is. Add it first",
            );
            e["chain"] = json!(chain);
            return Err(e);
        }
        cycle(&chosen)?;
        return Ok((chosen, shared));
    }
    Err(error(
        "KS_PACKAGE_VERSION",
        "No set of versions meets every range. Name a version with @",
    ))
}

fn clash(id: &str, chain: &[String]) -> Value {
    let mut e = install::conflict(id, "One name from two places. A project has one of each");
    e["chain"] = json!(chain);
    e
}

/// Refuses packages that need each other, also through ones read earlier.
fn cycle(chosen: &Chosen) -> Result<()> {
    fn walk<'a>(
        id: &'a str,
        chosen: &'a Chosen,
        path: &mut Vec<&'a str>,
        done: &mut BTreeSet<&'a str>,
    ) -> Result<()> {
        if path.contains(&id) {
            path.push(id);
            let mut e = error("KS_IMPORT_CYCLE", "Packages that need each other");
            e["chain"] = json!(path.iter().map(|id| id.to_string()).collect::<Vec<_>>());
            return Err(e);
        }
        let Some((found, _)) = chosen.get(id) else {
            return Ok(());
        };
        if !done.insert(id) {
            return Ok(());
        }
        path.push(id);
        for (needed, _) in found.needs() {
            walk(needed, chosen, path, done)?;
        }
        path.pop();
        Ok(())
    }
    let mut done = BTreeSet::new();
    chosen
        .keys()
        .try_for_each(|id| walk(id, chosen, &mut vec![], &mut done))
}

/// What a command put in the project.
pub(super) struct Added {
    /// One for each package that was read or brought along.
    pub(super) installed: Vec<Value>,
    pub(super) needs: Vec<Value>,
}

/// Writes what was resolved, all of it or nothing.
fn apply(
    root: &Path,
    change: Change,
    app: &Package,
    mut data: Value,
    chosen: &Chosen,
    shared: BTreeSet<String>,
    dry: bool,
) -> Result<Added> {
    let mut change = change;
    let omit: Vec<_> = app.selection(false)?.into_iter().collect();
    let mut installed = vec![];
    let mut checked = vec![];
    for (id, (found, _)) in chosen {
        let old = line(&data, app, id).cloned();
        let at = publisher::folder(id);
        let gone = missing(&root.join(&at));
        let status = match &old {
            Some(old) if moves(old, found) => {
                may_move(root, id, old)?;
                if old["version"] == found.line["version"] {
                    // A release does not change. Somebody moved its tag.
                    return Err(error(
                        "KS_LOCK_DRIFT",
                        "The tag of this version points to another commit than your line",
                    ));
                }
                "updated"
            }
            Some(old) if old["sha256"] != found.line["sha256"] => {
                return Err(error(
                    "KS_LOCK_DRIFT",
                    "That commit no longer has the bytes of the line",
                ));
            }
            Some(_) if gone => "restored",
            Some(_) => "present",
            None => "added",
        };
        let mut item = json!({"package": id, "version": found.version(), "status": status});
        if status == "updated" {
            item["from"] = old
                .as_ref()
                .map_or(Value::Null, |old| old["version"].clone());
        }
        installed.push(item);
        if status == "present" {
            continue;
        }
        // A line that comes back stays as it is, with its rights.
        let pin = match status {
            "restored" => old.clone().unwrap_or_default(),
            _ => {
                data["dependencies"][id] = found.line.clone();
                found.line.clone()
            }
        };
        let was = old.as_ref().filter(|_| !gone);
        change.place(id, at, pin, &found.files()?, false, false, was)?;
        checked.push(id.clone());
    }
    // The libraries of this release that they share, and what those share.
    let mut queue: VecDeque<String> = shared.into_iter().collect();
    let mut seen = BTreeSet::new();
    let catalogue = (!queue.is_empty()).then(Catalogue::load).transpose()?;
    while let (Some(id), Some(catalogue)) = (queue.pop_front(), catalogue.as_ref()) {
        if !seen.insert(id.clone()) || app.dependencies.contains_key(&id) {
            continue;
        }
        let release = Release::read(catalogue, &id)
            .map_err(|_| unavailable(&id, "No such library in this KScript release"))?;
        release.compiler()?;
        queue.extend(install::shares(&release.info).cloned());
        data["dependencies"][&id] = release.declaration();
        installed.push(json!({"package": id, "version": release.version(), "status": "added"}));
        change.stage(&release, false, None, None)?;
        checked.push(id);
    }
    let mut check = Check::new(root, &data, &change, &omit)?;
    for id in &checked {
        let source = format!("import {} as it\n", json!(id));
        if let Some(mut e) = check.refusal(Some(source))? {
            let chain = chosen.get(id).map(|(_, chain)| chain.clone());
            e["package"] = json!(id);
            if let Some(chain) = chain.filter(|c| !c.is_empty()) {
                e["chain"] = json!(chain);
            }
            return Err(change.named(e));
        }
    }
    let needs = std::mem::take(&mut check.needs);
    if !dry && !checked.is_empty() {
        change.commit(&data, &omit)?;
    }
    Ok(Added { installed, needs })
}

/// The repositories that this computer lists.
fn of_computer() -> Result<Vec<String>> {
    let global = crate::global_root()?;
    if !has_manifest(&global).unwrap_or(false) {
        return Ok(vec![]);
    }
    let text = read(&global.join(MANIFEST), &mut 65536)?;
    let data: Value = serde_json::from_str(&text).map_err(|_| manifest_error())?;
    Ok(repositories(&data))
}

/// The repositories that the project lists, then those of this computer.
fn listed(data: &Value) -> Result<Vec<String>> {
    let mut all = repositories(data);
    all.extend(of_computer()?);
    let mut seen = BTreeSet::new();
    all.retain(|url| seen.insert(url.clone()));
    Ok(all)
}

fn repositories(data: &Value) -> Vec<String> {
    let list = data["repositories"].as_array().into_iter().flatten();
    list.filter_map(Value::as_str).map(str::to_owned).collect()
}

/// The one package of this name in the listed repositories. One that cannot be
/// read stops the search: another might have the name instead of it.
fn named(sources: &mut Sources, name: &str, data: &Value) -> Result<Key> {
    let mut found: Vec<Key> = vec![];
    for url in listed(data)? {
        let folders = sources.folders(&url)?;
        let dirs: Vec<Option<String>> = match folders.is_empty() {
            true => vec![None],
            false => folders.into_iter().map(Some).collect(),
        };
        for dir in dirs {
            let tags = sources.open(&url)?.1.clone();
            let all = versions(&tags, dir.as_deref());
            let newest = all
                .iter()
                .find(|c| c.version.as_deref().is_some_and(stable))
                .or(all.first());
            let Some(newest) = newest else { continue };
            let key = (url.clone(), dir);
            if sources.read(&key, newest)?.is_some_and(|p| p.id == name) {
                found.push(key);
            }
        }
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => {
            let mut e = unavailable(name, "No listed repository has a package of this name");
            e["help"] = json!(
                "Give the full address, or list its repository first: kscript lib repo add URL"
            );
            Err(e)
        }
        _ => {
            let mut e = install::conflict(name, "Two listed repositories have this name");
            e["addresses"] = json!(found.iter().map(|k| k.0.clone()).collect::<Vec<_>>());
            e["help"] = json!("Give the address of the one that you mean.");
            Err(e)
        }
    }
}

/// `lib add` of a package from git.
pub(super) fn add(root: &Path, spec: Spec<'_>) -> Result<Value> {
    // Held while the project is read, resolved and written.
    let change = Change::begin(root)?;
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let data = install::manifest(root, &app)?;
    let typed = match &spec {
        Spec::Address { url, .. } => Some(*url),
        Spec::Name { .. } => None,
    };
    let remember_typed = typed.map(str::to_owned);
    let mut sources = Sources::new(typed)?;
    let (key, version, name) = match spec {
        Spec::Address { url, dir, version } => {
            if !address(url) || dir.is_some_and(|d| !identifier_part(d)) {
                Repository::new(url, sources.until)?;
                return Err(crate::usage());
            }
            let dir = dir.map(str::to_owned);
            // A tag of a folder names it too: `@slugs/v1.2.0`.
            let dir = dir.or_else(|| {
                let (folder, _) = version?.split_once('/')?;
                identifier_part(folder).then(|| folder.to_owned())
            });
            let version = version.map(|v| {
                let folder = dir.as_deref().and_then(|d| v.strip_prefix(d));
                folder.and_then(|v| v.strip_prefix('/')).unwrap_or(v)
            });
            ((url.to_owned(), dir), version, None)
        }
        Spec::Name { name, version } => {
            // One that the project has comes from where its line says.
            let key = match line(&data, &app, name) {
                Some(old) => origin(name, old),
                None => named(&mut sources, name, &data)?,
            };
            (key, version, Some(name.to_owned()))
        }
    };
    let wants = [Want {
        key: key.clone(),
        typed: version.map(str::to_owned),
        chain: vec![],
        name,
        named: true,
    }];
    let (chosen, shared) = resolve(&mut sources, &app, &data, &wants)?;
    let added = apply(root, change, &app, data, &chosen, shared, false)?;
    let (found, _) = chosen
        .values()
        .find(|(found, _)| found.key == key)
        .ok_or_else(manifest_error)?;
    let mut reply = json!({
        "package": found.id, "version": found.version(), "commit": found.line["commit"],
        "sha256": found.line["sha256"], "installed": added.installed, "needs": added.needs
    });
    if let Some(url) = found.line["git"].as_str() {
        reply["git"] = json!(url);
    }
    // Only now that all of it is in the project, and only what was typed. The
    // add is done, so a list that cannot be written is told, not an error.
    if let Some(url) = remember_typed {
        match remember(&url) {
            Ok(true) => reply["remembered"] = json!(url),
            Ok(false) => {}
            Err(_) => reply["notRemembered"] = json!(url),
        }
    }
    Ok(reply)
}

/// What `lib update` did with the packages from git.
#[derive(Default)]
pub(super) struct Updated {
    pub(super) updated: Vec<Value>,
    pub(super) added: Vec<Value>,
    pub(super) kept: Vec<Value>,
    pub(super) needs: Vec<Value>,
}

/// Moves each named package from git, or all of them, to the newest version
/// that fits, and brings back a folder that is gone.
pub(super) fn update(root: &Path, names: &[String], dry: bool) -> Result<Updated> {
    let mut reply = Updated::default();
    let change = Change::begin(root)?;
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let data = install::manifest(root, &app)?;
    let mut sources = Sources::new(None)?;
    let mut wants = vec![];
    for (id, dep) in &app.dependencies {
        if dep.published.is_none() || !(names.is_empty() || names.contains(id)) {
            continue;
        }
        let Some(old) = line(&data, &app, id) else {
            continue;
        };
        let at = publisher::folder(id);
        let gone = missing(&root.join(&at));
        let mut want = Want {
            key: origin(id, old),
            typed: None,
            chain: vec![],
            name: Some(id.clone()),
            named: true,
        };
        if gone {
            want.typed = old["commit"].as_str().map(str::to_owned);
        } else if let Err(e) = may_move(root, id, old) {
            if !names.is_empty() {
                return Err(e);
            }
            let reason = match exact(&root.join(&at), old) {
                true => "right",
                false => "changed",
            };
            let version = old["version"].as_str();
            reply.kept.push(super::update::outcome(id, version, reason));
            continue;
        }
        wants.push(want);
    }
    let (mut chosen, shared) = resolve(&mut sources, &app, &data, &wants)?;
    // A version never goes down.
    chosen.retain(|id, (found, _)| {
        let Some(old) = line(&data, &app, id) else {
            return true;
        };
        let gone = missing(&root.join(publisher::folder(id)));
        let newer = super::update::newer(found.version(), old["version"].as_str());
        if !gone && !newer {
            let version = old["version"].as_str();
            reply
                .kept
                .push(super::update::outcome(id, version, "current"));
        }
        gone || newer
    });
    let added = apply(root, change, &app, data, &chosen, shared, dry)?;
    for item in added.installed {
        match item["status"].as_str() {
            Some("updated") => reply.updated.push(
                json!({"package": item["package"], "from": item["from"], "to": item["version"]}),
            ),
            Some("present") => {}
            _ => reply
                .added
                .push(json!({"package": item["package"], "version": item["version"]})),
        }
    }
    reply.needs = added.needs;
    Ok(reply)
}

/// The files of exactly the commit that a line of the project records, by the
/// rules of `lib add`: a server that this computer has not accepted is not
/// contacted. Another byte is refused.
#[cfg(feature = "host")]
pub(super) fn locked(lines: &[(&str, &Value)]) -> Result<Vec<Vec<(String, String)>>> {
    let mut sources = Sources::new(None)?;
    let other = |id: &str| {
        let mut e = error(
            "KS_LOCK_DRIFT",
            "That commit no longer has the bytes of the line",
        );
        e["package"] = json!(id);
        e
    };
    // Every server is checked before the first one is contacted.
    for (id, line) in lines {
        sources.allowed(&origin(id, line).0, Some(id), &[])?;
    }
    lines
        .iter()
        .map(|(id, line)| {
            let commit = line["commit"]
                .as_str()
                .ok_or_else(manifest_error)?
                .to_owned();
            let at = Candidate {
                version: None,
                tag: None,
                commit,
            };
            let found = sources.read(&origin(id, line), &at)?;
            let found = found.filter(|found| {
                found.id == *id
                    && found.line["sha256"] == line["sha256"]
                    && found.line["version"] == line["version"]
            });
            let found = found.ok_or_else(|| other(id))?;
            let files = found.files()?.into_iter();
            Ok(files.map(|(a, b)| (a.to_owned(), b.to_owned())).collect())
        })
        .collect()
}

/// The packages of the project that came from git.
pub(super) fn from_git(root: &Path) -> Result<Vec<String>> {
    if !has_manifest(root)? {
        return Ok(vec![]);
    }
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let git = app
        .dependencies
        .iter()
        .filter(|(_, dep)| dep.published.is_some());
    Ok(git.map(|(id, _)| id.clone()).collect())
}

/// Whether the project has anything that the release catalogue moves.
pub(super) fn has_others(root: &Path) -> Result<bool> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let tools = tools_registry::registrations(root, false, None)?;
    let others = app.dependencies.values().any(|dep| dep.published.is_none());
    Ok(others || !tools.is_empty())
}

/// Puts an address that the person typed in the list of this computer, so
/// that `lib update` may ask its server again. Nothing to do for a server that
/// is allowed already.
fn remember(url: &str) -> Result<bool> {
    let known = |other: &String| server(other) == server(url);
    if APPROVED.contains(&server(url).as_str()) || of_computer()?.iter().any(known) {
        return Ok(false);
    }
    let root = crate::global_root()?;
    let _held = hold(&root)?;
    let mut data = manifest_of(&root)?;
    let mut all = repositories(&data);
    all.push(url.to_owned());
    data["repositories"] = json!(all);
    write(&root, &data)?;
    Ok(true)
}

/// One change of this computer's list at a time, so that none is lost. Waits
/// for the one before, which only reads and writes a file.
fn hold(root: &Path) -> Result<fs::File> {
    fs::create_dir_all(root).map_err(|_| denied())?;
    let path = root.join(".repositories.lock");
    if !missing(&path) && !regular(&path)?.is_file() {
        return Err(denied());
    }
    let mut options = fs::OpenOptions::new();
    let options = options.create(true).truncate(false).write(true);
    let file = options.open(&path).map_err(|_| denied())?;
    file.lock().map_err(|_| denied())?;
    Ok(file)
}

/// The kscript.json in `root`, or an empty one.
fn manifest_of(root: &Path) -> Result<Value> {
    if !has_manifest(root)? {
        return Ok(json!({"schemaVersion": 1}));
    }
    let text = read(&root.join(MANIFEST), &mut 65536)?;
    serde_json::from_str(&text).map_err(|_| manifest_error())
}

fn write(root: &Path, data: &Value) -> Result<()> {
    let next = serde_json::to_string_pretty(data).map_err(|_| manifest_error())? + "\n";
    crate::modules::write_manifest(&root.join(MANIFEST), &next)
}

/// `lib repo add`, `list` and `remove`.
pub(super) fn repo(action: &str, url: Option<&str>, global: bool) -> Result<Value> {
    let root = match global {
        true => crate::global_root()?,
        false => PathBuf::from("."),
    };
    // It has to answer, and be an address that git may be given. Asked before
    // the list is held, so that nothing waits for a server.
    if let ("add", Some(url)) = (action, url) {
        let until = Instant::now() + Duration::from_secs(super::git::SECONDS);
        Repository::new(url, until)?.tags()?;
    }
    let _held = (global && action != "list")
        .then(|| hold(&root))
        .transpose()?;
    let mut data = manifest_of(&root)?;
    let mut all = repositories(&data);
    match (action, url) {
        ("list", None) => return Ok(json!({"repositories": all})),
        ("add", Some(url)) => {
            if !all.iter().any(|have| have == url) {
                all.push(url.to_owned());
            }
        }
        ("remove", Some(url)) => {
            let before = all.len();
            all.retain(|have| have != url);
            if all.len() == before {
                return Err(error("KS_PACKAGE_VERSION", "This repository is not listed"));
            }
        }
        _ => return Err(crate::usage()),
    }
    let _change = match global {
        true => None,
        false => Some(Change::begin(&root)?),
    };
    match all.is_empty() {
        true => data
            .as_object_mut()
            .and_then(|fields| fields.remove("repositories")),
        false => {
            data["repositories"] = json!(all);
            None
        }
    };
    write(&root, &data)?;
    Ok(json!({"repositories": all}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_github_itself_is_allowed_without_being_named() {
        let allowed = |url: &str| APPROVED.contains(&server(url).as_str());
        for url in [
            "https://github.com/acme/slugs",
            "https://GitHub.com:443/acme/slugs",
            "ssh://git@github.com/acme/slugs",
            "ssh://git@github.com:22/acme/slugs",
        ] {
            assert!(allowed(url), "{url}");
        }
        for url in [
            "https://github.com:8443/acme/slugs",
            "https://github.com:22/acme/slugs",
            "ssh://git@github.com:443/acme/slugs",
            "https://www.github.com/acme/slugs",
            "https://gist.github.com/acme/slugs",
            "ssh://git@ssh.github.com/acme/slugs",
            "https://github.com./acme/slugs",
            "https://github.com.example.test/acme/slugs",
            "https://notgithub.com/acme/slugs",
        ] {
            assert!(!allowed(url), "{url}");
        }
    }
}
