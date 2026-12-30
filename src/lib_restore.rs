//! `"commitLibraries": false`: git does not hold the libraries that KScript
//! installed, and a command downloads the ones that are not there. The pins and
//! lines of kscript.json decide every byte. All of them are read and checked
//! before the first folder appears, and each folder arrives whole. Nothing is
//! written over, and kscript.json changes only where a person asked for it.
use super::change::{Change, busy, folder, missing};
use super::install::Release;
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

const IGNORE: &str = "libraries/.gitignore";
const HEADER: &str = "# Written by kscript: kscript.json says \"commitLibraries\": false.\n";
/// How long a second command waits for the one that downloads.
const WAIT: std::time::Duration = std::time::Duration::from_secs(600);

/// The verified `kscript-libraries-v1.json` of the release with this tag.
type Fetch<'a> = &'a dyn Fn(&str) -> Result<Value>;

/// Whether this process may download when it needs a library. The editor, the
/// assistant server, the debugger and a reload never do.
static ON: AtomicBool = AtomicBool::new(false);

pub(crate) fn allow(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// The first library that is not there brings all of them.
pub(crate) fn on_demand(root: &Path) -> Result<()> {
    if !ON.swap(false, Ordering::Relaxed) {
        return Ok(());
    }
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let omit = app.selection(true)?;
    download(root, &omit, &release_of)
}

/// The catalogue of a published release, checked against the publisher.
fn release_of(_tag: &str) -> Result<Value> {
    Err(error(
        "KS_CATALOG",
        "This KScript cannot download a library release yet",
    ))
}

/// Whether kscript can bring this library back: it installed it, into the
/// folder that it installs to.
fn downloadable(id: &str, dep: &Dependency) -> bool {
    match (&dep.pin, &dep.published, &dep.path) {
        (Some(_), None, Some(at)) => id.starts_with("kscript/") && *at == folder(id),
        (None, Some(line), Some(at)) => line["commit"].is_string() && *at == publisher::folder(id),
        _ => false,
    }
}

fn wanted<'a>(root: &Path, app: &'a Package, omit: &Labels) -> Vec<(&'a str, &'a Dependency)> {
    let gone = |(id, dep): &(&String, &Dependency)| {
        downloadable(id, dep)
            && dep.labels.is_disjoint(omit)
            && dep.path.as_ref().is_some_and(|at| missing(&root.join(at)))
    };
    let all = app.dependencies.iter().filter(gone);
    all.map(|(id, dep)| (id.as_str(), dep)).collect()
}

/// One change of `libraries/` at a time. A second command waits for the first,
/// and then finds what it brought.
fn begin(root: &Path) -> Result<Change> {
    let since = std::time::Instant::now();
    loop {
        match Change::begin(root) {
            Err(e) if e == busy() && since.elapsed() < WAIT => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            done => return done,
        }
    }
}

fn download(root: &Path, omit: &Labels, fetch: Fetch) -> Result<()> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    if !app.external || wanted(root, &app, omit).is_empty() {
        return Ok(());
    }
    let mut change = begin(root)?;
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let wanted = wanted(root, &app, omit);
    if wanted.is_empty() {
        return Ok(());
    }
    for (id, files) in gather(&wanted, fetch)? {
        let files: Vec<_> = files
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        change.place(
            id,
            app.dependencies[id].path.clone().unwrap_or_default(),
            Value::Null,
            &files,
            false,
            false,
            None,
        )?;
    }
    change.settle()?;
    ignore(root, &app)
}

type Files = Vec<(String, String)>;

fn owned(release: &Release) -> Result<Files> {
    let files = release.files()?.into_iter();
    Ok(files.map(|(a, b)| (a.to_owned(), b.to_owned())).collect())
}

/// A package of a downloaded catalogue.
fn read(data: &Value, id: &str) -> Option<Release> {
    let slug = id.replace('/', "-");
    let text = |name: &str| data["files"][format!("{slug}/{name}")].as_str();
    let manifest = text(MANIFEST)?;
    let info: Value = serde_json::from_str(manifest).ok()?;
    let parts = part_names(&info).ok()?;
    let parts = parts.into_iter().map(|part| text(part).map(str::to_owned));
    Some(Release {
        id: id.to_owned(),
        manifest: manifest.to_owned(),
        source: text("src/index.kscript")?.to_owned(),
        parts: parts.collect::<Option<_>>()?,
        info,
    })
}

/// Every file of every wanted library, each checked against what the project
/// records, or an error and nothing.
fn gather<'a>(wanted: &[(&'a str, &Dependency)], fetch: Fetch) -> Result<Vec<(&'a str, Files)>> {
    let installed = Catalogue::load().ok();
    let mut found = vec![];
    // The libraries of each release, which is downloaded once.
    let mut releases: BTreeMap<&str, Vec<(&str, &Dependency)>> = BTreeMap::new();
    let mut unnamed: Vec<&str> = vec![];
    let mut lines = vec![];
    for &(id, dep) in wanted {
        if let Some(line) = &dep.published {
            lines.push((id, line));
            continue;
        }
        let here = installed
            .as_ref()
            .and_then(|libraries| Release::read(libraries, id).ok())
            .filter(|release| release.pinned(dep));
        match (here, &dep.catalog) {
            (Some(release), _) => found.push((id, owned(&release)?)),
            (None, Some(tag)) => releases.entry(tag).or_default().push((id, dep)),
            (None, None) => unnamed.push(id),
        }
    }
    if !unnamed.is_empty() {
        return Err(no_release(&unnamed));
    }
    let count: usize = releases.values().map(Vec::len).sum::<usize>() + lines.len();
    if count > 0 {
        let from = releases.keys().copied().collect::<Vec<_>>().join(", ");
        let from = match from.is_empty() {
            true => "git".to_owned(),
            false => from,
        };
        let what = if count == 1 { "library" } else { "libraries" };
        eprintln!("kscript: downloading {count} {what} from {from}");
    }
    for (tag, all) in releases {
        let data = fetch(tag).map_err(|mut e| {
            e["release"] = json!(tag);
            e["help"] = json!("Check the network, then run this again. Nothing was changed.");
            e
        })?;
        for (id, dep) in all {
            let release = read(&data, id).filter(|release| release.pinned(dep));
            let Some(release) = release else {
                let mut e = error(
                    "KS_LOCK_DRIFT",
                    "The release that the pin names does not hold the pinned bytes",
                );
                e["package"] = json!(id);
                e["release"] = json!(tag);
                return Err(e);
            };
            found.push((id, owned(&release)?));
        }
    }
    if !lines.is_empty() {
        let files = super::published::locked(&lines)?;
        found.extend(lines.iter().map(|(id, _)| *id).zip(files));
    }
    Ok(found)
}

fn no_release(ids: &[&str]) -> Value {
    let mut e = error(
        "KS_PACKAGE_VERSION",
        "These libraries cannot be downloaded: kscript.json names no release that holds their pinned bytes",
    );
    e["packages"] = json!(ids);
    e["help"] = json!(format!(
        "Nothing was changed. This moves their versions: kscript lib update {}",
        ids.join(" ")
    ));
    e
}

/// The `catalog/N.M` of the installed libraries.
fn installed_tag() -> Option<String> {
    crate::catalogue::listed("kscript-libraries-v1.json")
        .ok()
        .and_then(|(tag, _)| tag)
}

/// Writes into each pin that has none the release of the installed libraries,
/// where those are the pinned bytes. Gives the libraries that are still without.
fn name_releases(root: &Path) -> Result<Vec<String>> {
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    let path = root.join(MANIFEST);
    let (libraries, tag) = (Catalogue::load().ok(), installed_tag());
    let mut text = None;
    let mut without = vec![];
    for (id, dep) in &app.dependencies {
        if dep.catalog.is_some() || dep.published.is_some() || !downloadable(id, dep) {
            continue;
        }
        let same = libraries
            .as_ref()
            .and_then(|libraries| Release::read(libraries, id).ok())
            .is_some_and(|release| release.pinned(dep));
        let next = match (&tag, same) {
            (Some(tag), true) => {
                let text = match text.take() {
                    Some(text) => text,
                    None => super::read(&path, &mut 65536)?,
                };
                super::super::manifest::name_release(&text, id, tag)
            }
            _ => None,
        };
        match next {
            Some(next) => text = Some(next),
            None => without.push(id.clone()),
        }
    }
    if let Some(text) = text {
        crate::modules::write_manifest(&path, &text)?;
    }
    Ok(without)
}

/// `libraries/.gitignore` names the folders that kscript can download, and no
/// other: a library of the project's own stays in git. A file of yours there is
/// left alone, and one of ours goes when the setting does.
fn ignore(root: &Path, app: &Package) -> Result<()> {
    let path = root.join(IGNORE);
    let there = !missing(&path);
    if there && !regular(&path)?.is_file() {
        return Err(denied());
    }
    let had = there.then(|| super::read(&path, &mut 65536)).transpose()?;
    let ours = had.as_ref().is_some_and(|text| text.starts_with(HEADER));
    if !app.external {
        if ours {
            fs::remove_file(&path).map_err(|_| denied())?;
        }
        return Ok(());
    }
    let folders: Vec<&str> = app
        .dependencies
        .iter()
        .filter(|(id, dep)| downloadable(id, dep))
        .filter_map(|(_, dep)| dep.path.as_deref()?.strip_prefix("libraries/"))
        .collect();
    if folders.is_empty() {
        return Ok(());
    }
    if let Some(had) = had.as_ref().filter(|_| !ours) {
        let lines: BTreeSet<&str> = had.lines().map(str::trim).collect();
        let lacks: Vec<String> = folders
            .iter()
            .map(|name| format!("/{name}/"))
            .filter(|line| !lines.contains(line.as_str()))
            .collect();
        if !lacks.is_empty() {
            eprintln!(
                "kscript: {IGNORE} is yours and is left alone. Add to it: {}",
                lacks.join(" ")
            );
        }
        return Ok(());
    }
    let mut text = HEADER.to_owned();
    for name in &folders {
        text.push_str(&format!("/{name}/\n"));
    }
    text.push_str("/.change/\n");
    if had.as_ref() == Some(&text) {
        return Ok(());
    }
    if missing(&root.join("libraries")) {
        fs::create_dir(root.join("libraries")).map_err(|_| denied())?;
    }
    let next = root.join(format!("libraries/.gitignore-{}", std::process::id()));
    store(&next, text.as_bytes())?;
    fs::rename(&next, &path).map_err(|_| denied())?;
    if had.is_none() {
        let paths: Vec<String> = folders.iter().map(|n| format!("libraries/{n}")).collect();
        eprintln!(
            "kscript: wrote {IGNORE}. Already committed? git rm -r --cached {}",
            paths.join(" ")
        );
    }
    Ok(())
}

fn in_ci() -> bool {
    std::env::var_os("CI").is_some_and(|value| !value.is_empty())
}

/// What `lib get` does before it reads the selection. It never writes
/// kscript.json with `--locked` or in CI.
pub(crate) fn get(root: &Path, omit: &[String], locked: bool) -> Result<Value> {
    Change::recover(root)?;
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    if !app.external {
        ignore(root, &app)?;
        return lib_get(root, omit);
    }
    download(root, &omit.iter().cloned().collect(), &release_of)?;
    let without = match locked || in_ci() {
        true => vec![],
        false => name_releases(root)?,
    };
    ignore(root, &app)?;
    let mut reply = lib_get(root, omit)?;
    if !without.is_empty() {
        reply["notDownloadable"] = json!(without);
        eprintln!(
            "kscript: a clone cannot download {}: its release is not known. This moves them: kscript lib update {}",
            without.join(" "),
            without.join(" ")
        );
    }
    Ok(reply)
}

/// Before `lib add`, `remove` and `update`: what is missing comes first. What
/// cannot is what such a command may repair, so it is no failure here.
pub(crate) fn before_change(root: &Path) {
    let load = || Package::load(root.to_owned(), None, PathBuf::new());
    if let Ok(omit) = load().and_then(|app| app.selection(true)) {
        let _ = download(root, &omit, &release_of);
    }
}

/// After a change of the libraries: the pins name their release, and git is
/// told what it need not hold.
pub(crate) fn after_change(root: &Path) -> Result<()> {
    if missing(&root.join(MANIFEST)) {
        return Ok(());
    }
    let app = Package::load(root.to_owned(), None, PathBuf::new())?;
    if app.external && !in_ci() {
        name_releases(root)?;
    }
    ignore(root, &app)
}

#[cfg(test)]
#[path = "lib_restore_tests.rs"]
mod tests;
