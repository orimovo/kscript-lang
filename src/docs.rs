//! `kscript docs`: the offline guide and library reference.
//!
//! The host gathers installed catalogue data and the compiler's description
//! of each library. The kscript/docs library renders every page. Package
//! text and rendered output are untrusted data: the host fixes the routes'
//! file names, content types, headers, sizes and the loopback address.
use crate::json::json;
use crate::{
    Result,
    catalogue::Catalogue,
    compiler, diagnostic, docs_guide,
    embedded::Handler,
    modules::{self, Module},
    stdio,
    syntax::S,
    values::Val,
    vm::{Op, Program},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};

const LIBRARY: &str = "kscript/docs";
const QUICKSTART: &str = "/quickstart.md";
const DEFAULT_PORT: u16 = 4180;
const MAX_ROUTES: usize = 1024;
const MAX_ROUTE: usize = 256;
const MAX_SITE: usize = 64 * 1024 * 1024;
const MAX_REQUEST: usize = 8192;
/// What is taken of a request that was answered before it was read to its end,
/// and for how long, before the connection closes.
const MAX_REST: usize = 1 << 20;
const REST_TIME: Duration = Duration::from_secs(1);
const TIMEOUT: Duration = Duration::from_secs(5);

fn invalid_page() -> Value {
    diagnostic(
        "KS_DOCS_PAGE",
        "The docs library returned an invalid route or page",
    )
}

/// The compiler's view of one catalogue library: exported functions, types
/// and constant names, each with its doc comment and the host grants its
/// code can reach. Constant values and default expressions stay out.
pub(crate) fn describe(catalogue: &Catalogue, name: &str) -> Result<Value> {
    let (raw, _) = catalogue.package(name)?;
    let manifest: Value = serde_json::from_str(raw).map_err(|_| invalid_page())?;
    let mut info = json!({
        "name": name,
        "version": manifest["version"],
        "dependencies": manifest["dependencies"]
            .as_object()
            .map(|o| o.keys().collect::<Vec<_>>())
            .unwrap_or_default(),
    });
    let graph = modules::catalogue_graph(catalogue, name, true)?;
    let compiled = compiler::compile(&graph)?;
    let root = &graph[1];
    let mut functions = Vec::new();
    for symbol in compiled.symbols.as_array().into_iter().flatten() {
        if symbol["module"] != 1 || symbol["exported"] != true {
            continue;
        }
        let id = symbol["id"].as_u64().unwrap_or(0) as usize;
        let mut item = json!({
            "name": symbol["name"],
            "parameters": symbol["parameters"],
            "result": symbol["result"],
            "requires": requires(&compiled.program, id),
        });
        if let Some(guards) = symbol.get("guards") {
            item["guards"] = guards.clone();
        }
        // A struct in a contract part gives a function of its own, whose
        // offsets point into that part.
        let name = symbol["name"].as_str().unwrap_or_default();
        if let Some((source, start)) =
            declaration(root, |s| matches!(s, S::Fn(f) if f.name == name))
        {
            comment(&mut item, source, start);
        }
        functions.push(item);
    }
    let mut types = Vec::new();
    for descriptor in compiled.types.as_array().into_iter().flatten() {
        if descriptor["module"] != 1 || descriptor["exported"] != true {
            continue;
        }
        let mut item = descriptor.clone();
        crate::omit_hidden(&mut item);
        if let Some(map) = item.as_object_mut() {
            map.remove("id");
            map.remove("module");
            map.remove("exported");
        }
        if let Some(name) = descriptor["name"].as_str()
            && let Some((source, start)) =
                declaration(root, |s| matches!(s, S::Type(t) if t.name == name))
        {
            comment(&mut item, source, start);
        }
        types.push(item);
    }
    let mut constants = Vec::new();
    for stmt in &root.stmts {
        if let S::Constant { name, ty, .. } = &stmt.kind {
            let mut item = json!({"name": name, "type": ty});
            if let Some((source, start)) = declaration(
                root,
                |s| matches!(s, S::Constant { name: n, .. } if n == name),
            ) {
                comment(&mut item, source, start);
            }
            constants.push(item);
        }
    }
    let mut add_ons = Vec::new();
    for stmt in &root.stmts {
        if let S::AddOn(a) = &stmt.kind
            && a.export
            && a.body.is_some()
        {
            let mut item = compiler::describe_add_on(a);
            if let Some((source, start)) =
                declaration(root, |s| matches!(s, S::AddOn(b) if b.name == a.name))
            {
                comment(&mut item, source, start);
            }
            add_ons.push(item);
        }
    }
    let mut members = Vec::new();
    for stmt in &root.stmts {
        if let S::Reexport { path, member, .. } = &stmt.kind {
            let mut item = json!({"name": member, "package": path});
            comment(&mut item, &root.source, stmt.start);
            members.push(item);
        }
    }
    if !members.is_empty() {
        info["members"] = json!(members);
    }
    info["functions"] = json!(functions);
    info["addOns"] = json!(add_ons);
    info["types"] = json!(types);
    info["constants"] = json!(constants);
    Ok(info)
}

// Find the declaration's own file text, which differs for contract parts.
fn declaration(module: &Module, matches: impl Fn(&S) -> bool) -> Option<(&str, usize)> {
    let index = module.stmts.iter().position(|s| matches(&s.kind))?;
    let file = module.statement_file(index);
    let source = if file == module.path {
        module.source.as_str()
    } else {
        module.parts.iter().find(|(p, _)| p == file)?.1.as_str()
    };
    Some((source, module.stmts[index].start))
}

// Doc comment text, with fenced blocks separated as examples. Never runs them.
fn comment(item: &mut Value, source: &str, start: usize) {
    let start = start.min(source.len());
    // `///` lines and attributes first, else the older plain `//` run.
    let meta = crate::doc::metadata(source, start);
    let text = meta
        .as_ref()
        .and_then(|m| m["docs"].as_str())
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| crate::lsp::doc_comment(source, start));
    let mut prose = Vec::new();
    let mut examples = Vec::new();
    let mut fence: Option<Vec<&str>> = None;
    for line in text.lines() {
        match (&mut fence, line.starts_with("```")) {
            (None, true) => fence = Some(Vec::new()),
            (Some(lines), true) => {
                examples.push(lines.join("\n"));
                fence = None;
            }
            (Some(lines), false) => lines.push(line),
            (None, false) => prose.push(line),
        }
    }
    if let Some(lines) = fence {
        prose.extend(lines);
    }
    item["docs"] = json!(prose.join("\n").trim());
    // `@example` bodies follow the fenced ones, as code text.
    for example in meta
        .iter()
        .flat_map(|m| m["examples"].as_array().into_iter().flatten())
    {
        if let Some(code) = example["code"].as_str() {
            examples.push(code.to_owned());
        }
    }
    item["examples"] = json!(examples);
    // `@deprecated(use: name)` is {"use": name}. The other attributes keep
    // the names `kscript describe` uses.
    item["deprecated"] = Value::Null;
    for (key, value) in meta.iter().filter_map(|m| m.as_object()).flatten() {
        match key.as_str() {
            "docs" | "examples" => {}
            // The typed list stays. `@param` text joins the matching name.
            "parameters" => {
                let typed = item["parameters"].as_array_mut();
                for parameter in typed.into_iter().flatten() {
                    let documented = value.as_array().into_iter().flatten();
                    if let Some(found) = documented
                        .into_iter()
                        .find(|d| d["name"] == parameter["name"])
                    {
                        parameter["docs"] = found["docs"].clone();
                    }
                }
            }
            _ => item[key] = value.clone(),
        }
    }
}

// The host grants the function's own code can reach through direct calls.
// A function value passed in by the caller is outside this analysis.
fn requires(program: &Program, body: usize) -> Vec<&'static str> {
    let mut seen = BTreeSet::new();
    let mut found = BTreeSet::new();
    let mut pending = vec![body];
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        for op in program
            .bodies
            .get(id)
            .map(|b| b.ops.as_slice())
            .unwrap_or_default()
        {
            match op {
                Op::Call(next, _) | Op::Invoke(next, _, _) | Op::Closure(next, _, _) => {
                    pending.push(*next as usize)
                }
                Op::Attach(_, next, _) => pending.push(*next as usize),
                // These need no grant when the program runs.
                #[cfg(feature = "host")]
                Op::Host(k)
                    if matches!(
                        &*program.strings[*k],
                        "hostByteLength"
                            | "hostDigest"
                            | "hostInRequest"
                            | "hostRunning"
                            | "hostTerminal"
                            | "hostPrintError"
                            | "hostClock"
                            | "hostOs"
                            | "hostScript"
                            | "hostTemp"
                            | "hostUser"
                            | "hostMachine"
                            | "hostSleep"
                            | "hostExtend"
                            | "hostRandom"
                            | "hostSetClock"
                            | "hostGuard"
                            | "hostTestRequest"
                            | "hostLog"
                            | "hostLogs"
                            | "hostLogged"
                            | "hostTestRun"
                            | "hostTestBuild"
                            | "hostTestExec"
                            | "hostTestReplace"
                            | "hostTestCalls"
                            | "hostTestListen"
                            | "hostTestHeard"
                            | "hostTestServer"
                            | "hostTestSocket"
                            | "hostTestCli"
                            | "hostTestCheck"
                            | "hostTestFake"
                            | "hostTestSent"
                            | "hostTestSteps"
                            | "hostTestMark"
                            | "hostTestPrinted"
                            | "hostTestBudget"
                            | "hostTestRelease"
                            | "hostNote"
                            | "hostSeal"
                    ) => {}
                #[cfg(feature = "host")]
                Op::Host(k) if &*program.strings[*k] == "hostCopy" => {
                    found.extend(["read", "write"]);
                }
                #[cfg(feature = "host")]
                Op::Host(k) if &*program.strings[*k] == "hostServiceSave" => {
                    found.extend(["service", "write"]);
                }
                #[cfg(feature = "host")]
                Op::Host(k) if &*program.strings[*k] == "hostServiceReplace" => {
                    found.extend(["service", "edit"]);
                }
                #[cfg(feature = "host")]
                Op::Host(k) => {
                    found.insert(match &*program.strings[*k] {
                        "hostRead" | "hostReadBytes" | "hostReadLines" | "hostReadOrNull"
                        | "hostStat" | "hostCreated" | "hostList" => "read",
                        "hostWrite" | "hostCreateFolder" => "write",
                        "hostReplace" | "hostAppend" | "hostMove" | "hostDelete" => "edit",
                        "hostAsk" | "hostAskHidden" | "hostAskKey" | "hostOwn" | "hostOwnWait" => {
                            "ask"
                        }
                        "hostExchange" | "hostRedisRead" => "connect",
                        "hostService" | "hostServiceRead" | "hostServiceBytes" => "service",
                        "hostProcess" => "exec",
                        "hostEnv" => "env",
                        s if s.starts_with("hostSetting") => "settings",
                        "hostApp" => "app-data",
                        _ => "listen",
                    });
                }
                _ => {}
            }
        }
    }
    found.into_iter().collect()
}

/// Every installed library, sorted by name. A library the compiler rejects
/// is still listed with its diagnostic code.
pub(crate) fn libraries(catalogue: &Catalogue) -> Result<Vec<Value>> {
    let mut result = Vec::new();
    for name in catalogue.library_names()? {
        result.push(describe(catalogue, &name).unwrap_or_else(|e| {
            let version = catalogue
                .package(&name)
                .ok()
                .and_then(|(raw, _)| serde_json::from_str::<Value>(raw).ok())
                .map(|m| m["version"].clone())
                .unwrap_or(Value::Null);
            json!({"name": name, "version": version, "error": e["code"]})
        }));
    }
    Ok(result)
}

/// What the user chose with flags or `--config`.
#[derive(Default)]
pub(crate) struct Options {
    published: bool,
    hide: Vec<String>,
    versions: Option<String>,
    stylesheet: Vec<String>,
    files: Option<PathBuf>,
    /// Routes whose page a file of the person's own is, added or replaced.
    pages: BTreeMap<String, String>,
    before: String,
    after: String,
}

pub(crate) struct Site {
    pub pages: BTreeMap<String, Vec<u8>>,
}

const MAX_FILE: u64 = 4 * 1024 * 1024;
const MAX_FILES: usize = 512;
const MAX_CONFIG: u64 = 64 * 1024;

fn config_error() -> Value {
    diagnostic("KS_DOCS_CONFIG", "Fix the docs options or the config file")
}

/// A site path: segments of letters, digits and `-_.`, none starting with a dot.
fn route_ok(path: &str) -> bool {
    path.len() <= MAX_ROUTE
        && path.starts_with('/')
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
        && path[1..].split('/').enumerate().all(|(i, s)| {
            !s.starts_with('.') && (!s.is_empty() || i == path[1..].split('/').count() - 1)
        })
        && content_type(path).is_some()
}

/// The renderer may produce only text routes in lowercase.
fn library_route_ok(path: &str) -> bool {
    route_ok(path)
        && !path.bytes().any(|b| b.is_ascii_uppercase())
        && content_type(path).is_some_and(|t| t.starts_with("text/") || t == "application/json")
}

/// The host chooses the content type from the route alone.
fn content_type(path: &str) -> Option<&'static str> {
    if path.ends_with('/') {
        return Some("text/html; charset=utf-8");
    }
    let name = path.rsplit('/').next()?;
    Some(match name.rsplit_once('.')?.1 {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "md" | "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "woff2" => "font/woff2",
        "png" => "image/png",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        _ => return None,
    })
}

/// Terminal and bidi control characters never reach text output.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|&c| {
            (!c.is_control() || matches!(c, '\n' | '\t'))
                && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
        })
        .collect()
}

fn url_ok(url: &str) -> bool {
    url.len() <= 512
        && url
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~:/?#=&+%".contains(&b))
        && match url.strip_prefix("https://") {
            Some(rest) => {
                let host = rest.split(['/', '?', '#']).next().unwrap_or("");
                !host.is_empty()
                    && !host.starts_with('.')
                    && !host.contains("..")
                    && host
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
            }
            None => url.starts_with('/') && !url.starts_with("//") && !url.contains(':'),
        }
}

impl Options {
    fn hide(&mut self, list: &str) -> Result<()> {
        for entry in list.split(',') {
            let entry = entry.trim();
            if entry.is_empty()
                || entry.len() > 128
                || !entry
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_./*".contains(&b))
            {
                return Err(config_error());
            }
            self.hide.push(entry.to_owned());
        }
        if self.hide.len() > 256 {
            return Err(config_error());
        }
        Ok(())
    }

    fn stylesheet(&mut self, url: &str) -> Result<()> {
        if !url_ok(url) || self.stylesheet.len() >= 8 {
            return Err(config_error());
        }
        self.stylesheet.push(url.to_owned());
        Ok(())
    }

    fn versions(&mut self, url: &str) -> Result<()> {
        if !url_ok(url) {
            return Err(config_error());
        }
        self.versions = Some(url.to_owned());
        Ok(())
    }

    /// Read a JSON config. Unknown keys are refused so a typo is never ignored.
    fn config(&mut self, file: &Path) -> Result<()> {
        let meta = fs::symlink_metadata(file).map_err(|_| config_error())?;
        if !meta.is_file() || meta.len() > MAX_CONFIG {
            return Err(config_error());
        }
        let text = fs::read_to_string(file).map_err(|_| config_error())?;
        let data: Value = serde_json::from_str(&text).map_err(|_| config_error())?;
        for (key, value) in data.as_object().ok_or_else(config_error)? {
            match (key.as_str(), value) {
                ("published", Value::Bool(flag)) => self.published |= flag,
                ("hide", Value::Array(items)) => {
                    for item in items {
                        self.hide(item.as_str().ok_or_else(config_error)?)?;
                    }
                }
                ("versions", Value::String(url)) => self.versions(url)?,
                ("stylesheet", Value::String(url)) => self.stylesheet(url)?,
                ("stylesheet", Value::Array(items)) => {
                    for item in items {
                        self.stylesheet(item.as_str().ok_or_else(config_error)?)?;
                    }
                }
                ("pages", Value::Object(pages)) => {
                    for (route, name) in pages {
                        if !route_ok(route) || self.pages.len() >= MAX_FILES {
                            return Err(config_error());
                        }
                        let page = beside(file, name.as_str().ok_or_else(config_error)?)?;
                        self.pages.insert(route.clone(), page);
                    }
                }
                ("before", Value::String(name)) => self.before = beside(file, name)?,
                ("after", Value::String(name)) => self.after = beside(file, name)?,
                ("files", Value::String(dir)) => {
                    let base = file.parent().unwrap_or(Path::new("."));
                    self.files = Some(base.join(dir));
                }
                _ => return Err(config_error()),
            }
        }
        Ok(())
    }
}

/// The text of a plain file that a config names, from its own folder.
fn beside(config: &Path, name: &str) -> Result<String> {
    let path = config.parent().unwrap_or(Path::new(".")).join(name);
    let meta = fs::symlink_metadata(&path).map_err(|_| config_error())?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err(config_error());
    }
    fs::read_to_string(path).map_err(|_| config_error())
}

/// Extra files for the site root, such as fonts. Links, dot files and
/// unknown types are refused, and every size is bounded.
fn overlay(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    fn walk(
        dir: &Path,
        prefix: &str,
        depth: usize,
        found: &mut BTreeMap<String, Vec<u8>>,
        total: &mut u64,
    ) -> Result<()> {
        let mut entries = fs::read_dir(dir)
            .map_err(|_| config_error())?
            .collect::<io::Result<Vec<_>>>()
            .map_err(|_| config_error())?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| config_error())?;
            if name.starts_with('.') {
                continue;
            }
            let route = format!("{prefix}/{name}");
            let meta = fs::symlink_metadata(entry.path()).map_err(|_| config_error())?;
            if meta.is_dir() && depth < 8 {
                walk(&entry.path(), &route, depth + 1, found, total)?;
            } else if meta.is_file()
                && meta.len() <= MAX_FILE
                && found.len() < MAX_FILES
                && route_ok(&route)
            {
                *total += meta.len();
                if *total > MAX_SITE as u64 {
                    return Err(config_error());
                }
                found.insert(route, fs::read(entry.path()).map_err(|_| config_error())?);
            } else {
                return Err(config_error());
            }
        }
        Ok(())
    }
    let meta = fs::symlink_metadata(dir).map_err(|_| config_error())?;
    if !meta.is_dir() {
        return Err(config_error());
    }
    let (mut found, mut total) = (BTreeMap::new(), 0);
    walk(dir, "", 0, &mut found, &mut total)?;
    Ok(found)
}

/// The routes an entry hides: `name` for one page, `name/*` for those below it.
fn hidden(entry: &str, paths: &[String]) -> Vec<String> {
    let entry = entry.trim_matches('/');
    paths
        .iter()
        .filter(|path| {
            let path = path.trim_matches('/');
            match entry.strip_suffix("/*") {
                Some(base) => path.starts_with(&format!("{base}/")),
                None => path == entry,
            }
        })
        .cloned()
        .collect()
}

fn title(text: &str) -> String {
    docs_guide::headings(text)
        .into_iter()
        .find(|(level, _)| *level == 1)
        .map_or_else(String::new, |(_, t)| t)
}

/// The page that lists one library.
fn library_path(library: &Value) -> String {
    let name = library["name"].as_str().unwrap_or_default();
    format!("/lib/{}/", name.rsplit('/').next().unwrap_or_default())
}

/// Token runs for the `kscript` blocks of the pages, from the grammar the
/// renderer exports. A library without `grammar` shows plain code.
struct Colours {
    runs: Value,
    guide: BTreeMap<&'static str, Vec<String>>,
    libraries: BTreeMap<String, Vec<String>>,
}

impl Colours {
    fn new(graph: &[modules::Module], libraries: &Value) -> Self {
        let guide = docs_guide::CHAPTERS
            .iter()
            .map(|c| (c.slug, crate::highlight::kscript_blocks(&c.body())))
            .collect::<BTreeMap<_, _>>();
        let libraries = libraries
            .as_array()
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .map(|library| {
                let mut blocks = Vec::new();
                crate::highlight::examples_in(library, &mut blocks);
                (library_path(library), blocks)
            })
            .collect::<BTreeMap<_, _>>();
        let grammar = Handler::compile_graph(graph, "grammar")
            .ok()
            .and_then(|export| export.call(vec![]).ok())
            .and_then(|grammar| stdio::to_json(&grammar).ok());
        let runs = grammar.map_or_else(
            || json!({}),
            |grammar| {
                let blocks = guide.values().chain(libraries.values()).flatten();
                crate::highlight::highlight(&grammar, blocks.cloned().collect())
            },
        );
        Self {
            runs,
            guide,
            libraries,
        }
    }

    /// Those of one page. All of them together outgrow what one value can hold
    /// when the catalogue grows.
    fn of(&self, path: &str, chapter: &str) -> Value {
        let blocks = self.guide.get(chapter).or_else(|| self.libraries.get(path));
        blocks
            .into_iter()
            .flatten()
            .filter_map(|code| Some((code.clone(), self.runs.get(code)?.clone())))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }
}

impl Site {
    /// Render every route once. Routes, files and sizes are checked here.
    pub(crate) fn render(options: &Options, only: Option<&str>) -> Result<Self> {
        let catalogue = Catalogue::load()?;
        catalogue.package(LIBRARY)?;
        let graph = modules::catalogue_graph(&catalogue, LIBRARY, false)?;
        let compile =
            |export| Handler::compile_graph(&graph, export).map_err(|code| crate::failure(&code));
        let (routes, page) = (compile("routes")?, compile("page")?);
        let chapters = docs_guide::CHAPTERS
            .iter()
            .map(|c| {
                let body = c.body();
                // Every level, so the renderer's duplicate numbering matches the
                // anchors the search index names. Text is plain data.
                let headings = docs_guide::headings(&body)
                    .into_iter()
                    .map(|(level, text)| json!({"level": level, "text": plain(&text)}))
                    .collect::<Vec<_>>();
                json!({"slug": c.slug, "group": c.group, "label": plain(c.label), "source": c.source,
                       "title": plain(&title(&body)), "headings": headings})
            })
            .collect::<Vec<_>>();
        let mut site = json!({
            "version": env!("CARGO_PKG_VERSION"),
            "catalogue": catalogue.signed(),
            "libraries": libraries(&catalogue)?,
            "chapters": chapters,
            "reference": docs_guide::reference()?,
            "options": {
                "published": options.published,
                "versions": options.versions,
                "stylesheet": options.stylesheet,
            },
            "hidden": [],
        });
        let fail = |code: String| crate::failure(&code);
        let colours = Colours::new(&graph, &site["libraries"]);
        let value =
            |site: &Value| stdio::own_json(site.clone()).map_err(|code| crate::failure(&code));
        let listed =
            stdio::to_json(&routes.call_own(vec![value(&site)?]).map_err(fail)?).map_err(fail)?;
        let listed = listed.as_array().ok_or_else(invalid_page)?;
        if listed.len() > MAX_ROUTES {
            return Err(invalid_page());
        }
        let mut order = Vec::new();
        for route in listed {
            let (Some(path), Some(chapter)) = (route["path"].as_str(), route["chapter"].as_str())
            else {
                return Err(invalid_page());
            };
            if !library_route_ok(path)
                || order.iter().any(|(p, _): &(String, &str)| p == path)
                || (!chapter.is_empty() && !docs_guide::CHAPTERS.iter().any(|c| c.slug == chapter))
            {
                return Err(invalid_page());
            }
            order.push((path.to_owned(), chapter));
        }
        let paths = order.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>();
        let mut gone = BTreeSet::new();
        for entry in &options.hide {
            match entry.as_str() {
                "playground" | "edit-links" => {}
                _ => {
                    let matched = hidden(entry, &paths);
                    // Home can never be hidden, and an entry must match a page.
                    if matched.is_empty() || matched.iter().any(|p| p == "/") {
                        return Err(config_error());
                    }
                    gone.extend(matched);
                }
            }
        }
        site["hidden"] = json!(gone);
        site["options"]["editLinks"] =
            json!(!options.published && !options.hide.iter().any(|h| h == "edit-links"));
        let libraries = site["libraries"].as_array().cloned().unwrap_or_default();
        let site = value(&site)?;
        let mut pages = BTreeMap::new();
        let mut total = 0;
        for (path, chapter) in order {
            if gone.contains(&path) || only.is_some_and(|p| p != path) {
                continue;
            }
            let text = docs_guide::CHAPTERS
                .iter()
                .find(|c| c.slug == chapter)
                .map_or_else(String::new, |c| c.body());
            // All descriptions together are most of what one value can hold. A
            // guide page shows none and a library page its own.
            let shown = if !chapter.is_empty() && path != QUICKSTART {
                Some(Vec::new())
            } else {
                libraries
                    .iter()
                    .find(|library| library_path(library) == path)
                    .map(|own| vec![own.clone()])
            };
            let mut site = site.clone();
            if let Val::Map(site) = &mut site {
                let site = site.make_mut();
                if let Some(shown) = shown {
                    site.insert("libraries".into(), value(&Value::Array(shown))?);
                }
                site.insert("highlight".into(), value(&colours.of(&path, chapter))?);
            }
            let args = vec![
                site,
                Val::Str(path.clone().into()),
                Val::Str(text.as_str().into()),
            ];
            let rendered = page.call_own(args).map_err(|code| {
                // Name the route so a failing page can be found without a trace.
                let mut error = crate::failure(&code);
                error["path"] = json!(path);
                error
            })?;
            let Val::Str(body) = rendered else {
                return Err(invalid_page());
            };
            total += body.len();
            if total > MAX_SITE {
                return Err(invalid_page());
            }
            let body = if content_type(&path).is_some_and(|t| t.starts_with("text/plain")) {
                plain(&body)
            } else {
                body.to_string()
            };
            pages.insert(path, body.into_bytes());
        }
        if only.is_some() && pages.is_empty() {
            return Err(invalid_page());
        }
        if only.is_none()
            && let Some(dir) = &options.files
        {
            for (path, bytes) in overlay(dir)? {
                total += bytes.len();
                if total > MAX_SITE {
                    return Err(invalid_page());
                }
                pages.insert(path, bytes);
            }
        }
        if only.is_none() {
            for (path, page) in &options.pages {
                pages.insert(path.clone(), page.clone().into_bytes());
            }
            if !options.before.is_empty() || !options.after.is_empty() {
                for (path, bytes) in &mut pages {
                    if !content_type(path).is_some_and(|t| t.starts_with("text/html")) {
                        continue;
                    }
                    let mut page = String::from_utf8_lossy(bytes).into_owned();
                    // Around what stands in the body of each page.
                    if let Some(at) = page.find("<body")
                        && let Some(end) = page[at..].find('>')
                    {
                        page.insert_str(at + end + 1, &options.before);
                    }
                    if let Some(at) = page.rfind("</body>") {
                        page.insert_str(at, &options.after);
                    }
                    *bytes = page.into_bytes();
                }
            }
        }
        Ok(Self { pages })
    }

    /// Write each page beneath a new or empty directory. Nothing outside it
    /// is created, followed or replaced.
    pub(crate) fn export(&self, out: &Path) -> Result<Value> {
        let denied = || diagnostic("KS_DOCS_EXPORT", "Choose a new or empty directory");
        let make = |path: &Path| {
            #[cfg_attr(not(unix), allow(unused_mut))]
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            builder.create(path).map_err(|_| denied())
        };
        match fs::symlink_metadata(out) {
            Ok(meta) if meta.is_dir() => {
                if fs::read_dir(out).map_err(|_| denied())?.next().is_some() {
                    return Err(denied());
                }
            }
            Ok(_) => return Err(denied()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => make(out)?,
            Err(_) => return Err(denied()),
        }
        for (path, body) in &self.pages {
            let mut file = PathBuf::from(out);
            let relative = path.trim_start_matches('/');
            let mut segments = relative.split('/').peekable();
            while let Some(segment) = segments.next() {
                if segments.peek().is_none() {
                    file.push(if segment.is_empty() {
                        "index.html"
                    } else {
                        segment
                    });
                    break;
                }
                file.push(segment);
                match fs::symlink_metadata(&file) {
                    Ok(meta) if meta.is_dir() => {}
                    Err(e) if e.kind() == io::ErrorKind::NotFound => make(&file)?,
                    _ => return Err(denied()),
                }
            }
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&file)
                .and_then(|mut f| f.write_all(body))
                .map_err(|_| denied())?;
        }
        Ok(json!({"directory": out, "pages": self.pages.len()}))
    }

    /// Serve the rendered pages on loopback until interrupted.
    pub(crate) fn serve(&self, port: u16) -> Result<ExitCode> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .map_err(|_| diagnostic("KS_DOCS_PORT", "The docs port is unavailable"))?;
        let port = listener
            .local_addr()
            .map_err(|_| crate::failure("KS_DOCS_IO"))?
            .port();
        let hosts = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
        println!("http://127.0.0.1:{port}/");
        io::stdout().flush().ok();
        // A failed or slow client affects only its own connection.
        for stream in listener.incoming().flatten() {
            let _ = self.respond(stream, &hosts);
        }
        Ok(ExitCode::SUCCESS)
    }

    fn respond(&self, mut stream: TcpStream, hosts: &[String; 2]) -> io::Result<()> {
        // One deadline covers the whole request, so a slow client cannot hold
        // the single worker for longer than TIMEOUT.
        let deadline = Instant::now() + TIMEOUT;
        let remaining = || {
            deadline
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())
                .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))
        };
        stream.set_write_timeout(Some(TIMEOUT))?;
        let mut data = Vec::new();
        let mut chunk = [0; 1024];
        let head = loop {
            if data.len() > MAX_REQUEST {
                break None;
            }
            if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                break Some(end);
            }
            stream.set_read_timeout(Some(remaining()?))?;
            match stream.read(&mut chunk)? {
                0 => return Ok(()),
                n => data.extend_from_slice(&chunk[..n]),
            }
        };
        let (status, path, head_only) = match head.and_then(|end| request(&data[..end], hosts)) {
            None if head.is_none() => ("431 Request Header Fields Too Large", None, false),
            None => ("400 Bad Request", None, false),
            Some((method, _)) if method != "GET" && method != "HEAD" => {
                ("405 Method Not Allowed", None, false)
            }
            Some((method, path)) => match self.pages.get(path) {
                Some(_) => ("200 OK", Some(path), method == "HEAD"),
                None => ("404 Not Found", None, method == "HEAD"),
            },
        };
        let (kind, body) = match path {
            Some(p) => (
                content_type(p).unwrap_or("text/plain"),
                self.pages[p].as_slice(),
            ),
            None => ("text/plain; charset=utf-8", status.as_bytes()),
        };
        // An image or a font never needs to run script, even if it is opened directly.
        let sandbox = if kind.starts_with("text/html") {
            ""
        } else {
            "; sandbox"
        };
        let header = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\
             X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\n\
             Cross-Origin-Resource-Policy: same-origin\r\n\
             Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; \
             img-src 'self'; font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; \
             frame-ancestors 'none'{sandbox}\r\n\r\n",
            body.len()
        );
        stream.write_all(header.as_bytes())?;
        if !head_only {
            stream.write_all(body)?;
        }
        stream.flush()?;
        if head.is_none_or(|end| data.len() > end + 4) || status.starts_with("405") {
            take_rest(stream);
        }
        Ok(())
    }
}

/// Closing with bytes unread resets the connection, and the client may lose the
/// answer with it. So this end says that it is done and reads what still comes,
/// within both limits: a client cannot hold the server with it.
fn take_rest(mut stream: TcpStream) {
    let until = Instant::now() + REST_TIME;
    if stream.shutdown(std::net::Shutdown::Write).is_err() {
        return;
    }
    let mut chunk = [0; 4096];
    let mut left = MAX_REST;
    while left > 0 {
        let time = until.saturating_duration_since(Instant::now());
        if time.is_zero() || stream.set_read_timeout(Some(time)).is_err() {
            return;
        }
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => left = left.saturating_sub(n),
        }
    }
}

// Accept only an origin-form path and a Host header naming this listener.
// Anything else, including DNS rebinding through another name, is refused.
fn request<'a>(head: &'a [u8], hosts: &[String; 2]) -> Option<(&'a str, &'a str)> {
    let text = std::str::from_utf8(head).ok()?;
    let mut lines = text.split("\r\n");
    let mut parts = lines.next()?.split(' ');
    let (method, target, version) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || !version.starts_with("HTTP/1.") {
        return None;
    }
    let mut host = None;
    for line in lines {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("host") {
            if host.is_some() {
                return None;
            }
            host = Some(value.trim());
        }
    }
    if !hosts.iter().any(|h| Some(h.as_str()) == host) {
        return None;
    }
    let path = target.split(['?', '#']).next()?;
    route_ok(path).then_some((method, path))
}

fn print_result(text: &str, json_mode: bool, key: &str) {
    let text = plain(text);
    if json_mode {
        println!("{}", json!({"schemaVersion":1,"result":{key:text}}));
    } else {
        print!("{text}");
    }
}

/// Set for the docs that `serve --with-docs` starts.
pub(crate) const BESIDE: &str = "KSCRIPT_DOCS_BESIDE";

/// Ends this process when the server that started it is gone.
fn end_with_the_server() {
    if std::env::var_os(BESIDE).is_some() {
        std::thread::spawn(|| {
            let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
            std::process::exit(0);
        });
    }
}

pub(crate) fn run(args: &[String], json_mode: bool, human: bool) -> Result<ExitCode> {
    end_with_the_server();
    let usage = || crate::usage();
    let mut options = Options::default();
    let (mut port, mut export, mut quickstart, mut reference, mut print) =
        (DEFAULT_PORT, None, false, false, None::<Option<&str>>);
    if let [flag, words @ ..] = args
        && flag == "--search"
        && !words.is_empty()
    {
        print_result(&search(&words.join(" ")), json_mode, "matches");
        return Ok(ExitCode::SUCCESS);
    }
    if let [flag] = args
        && flag == "--project"
    {
        crate::project_docs::write(Path::new("."))?;
        crate::terminal::result(&[], &json!({"file":".kscript/docs/project.md"}), human);
        return Ok(ExitCode::SUCCESS);
    }
    let mut rest = args.iter().map(String::as_str).peekable();
    while let Some(flag) = rest.next() {
        match flag {
            "--quickstart" => quickstart = true,
            "--reference" => reference = true,
            "--published" => options.published = true,
            "--print" => print = Some(rest.next_if(|v| !v.starts_with('-'))),
            _ => {
                let value = rest.next_if(|v| !v.starts_with('-')).ok_or_else(usage)?;
                match flag {
                    "--port" | "-p" => port = value.parse().map_err(|_| usage())?,
                    "--export" | "--export-to" => export = Some(value),
                    "--hide" => options.hide(value)?,
                    "--config" => options.config(Path::new(value))?,
                    "--versions" => options.versions(value)?,
                    "--stylesheet" => options.stylesheet(value)?,
                    _ => return Err(usage()),
                }
            }
        }
    }
    let modes = [quickstart, reference, print.is_some(), export.is_some()];
    if modes.iter().filter(|m| **m).count() > 1 {
        return Err(usage());
    }
    if quickstart {
        let site = Site::render(&options, Some(QUICKSTART))?;
        print_result(
            &String::from_utf8_lossy(&site.pages[QUICKSTART]),
            json_mode,
            "quickstart",
        );
    } else if reference {
        println!(
            "{}",
            json!({"schemaVersion":1,"result":docs_guide::reference()?})
        );
    } else if let Some(word) = print {
        match word {
            None => {
                let list = docs_guide::CHAPTERS
                    .iter()
                    .map(|c| format!("{}\t{}\n", c.slug, c.label))
                    .collect::<String>();
                print_result(&list, json_mode, "pages");
            }
            Some(name) => match docs_guide::CHAPTERS.iter().find(|c| c.slug == name) {
                Some(chapter) => print_result(&chapter.body(), json_mode, "markdown"),
                None => {
                    let catalogue = Catalogue::load()?;
                    // A name that nothing has is looked for as a word.
                    if !name.starts_with("kscript/") {
                        print_result(&search(name), json_mode, "matches");
                        return Ok(ExitCode::SUCCESS);
                    }
                    let value = describe(&catalogue, name)?;
                    print_result(
                        &serde_json::to_string_pretty(&value).unwrap_or_default(),
                        json_mode,
                        "describe",
                    );
                }
            },
        }
    } else if let Some(out) = export {
        let value = Site::render(&options, None)?.export(Path::new(out))?;
        crate::terminal::result(&[], &value, human);
    } else {
        let mut site = Site::render(&options, None)?;
        // Read when the docs start: restart them to see a change.
        if Path::new("kscript.json").is_file() {
            let page = escape(&crate::project_docs::markdown(Path::new(".")));
            let page = format!(
                "<!doctype html><meta charset=\"utf-8\"><title>This project</title>\
                 <p><a href=\"/\">Docs</a></p><pre>{page}</pre>"
            );
            site.pages.insert("/project/".into(), page.into_bytes());
        }
        site.serve(port)?;
    }
    Ok(ExitCode::SUCCESS)
}

/// The lines of the guide and the library functions that hold every word,
/// with where each one stands. Headings come first.
fn search(words: &str) -> String {
    let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
    let holds = |line: &str| {
        let line = line.to_lowercase();
        words.iter().all(|word| line.contains(word))
    };
    let (mut headings, mut lines, mut functions) = (vec![], vec![], vec![]);
    for chapter in docs_guide::CHAPTERS {
        let mut found = 0;
        for line in chapter.body().lines().filter(|line| holds(line)) {
            let shown = crate::terminal::clean(line.trim());
            let shown: String = shown.chars().take(120).collect();
            if line.starts_with('#') {
                headings.push(format!("{}\t{shown}", chapter.slug));
            } else if found < 3 {
                lines.push(format!("{}\t{shown}", chapter.slug));
                found += 1;
            }
        }
    }
    if let Ok(catalogue) = Catalogue::load() {
        for (file, source) in catalogue.under("") {
            let Some(package) = file.strip_suffix("/src/index.kscript") else {
                continue;
            };
            let package = package.strip_prefix("kscript-").unwrap_or(package);
            for line in source.as_str().unwrap_or_default().lines() {
                let export = line.strip_prefix("export ");
                if let Some(export) = export.filter(|e| holds(e)) {
                    let shown: String = export.chars().take(120).collect();
                    functions.push(format!("kscript/{package}\t{shown}"));
                }
            }
        }
    }
    let all: Vec<_> = headings
        .into_iter()
        .chain(functions.into_iter().take(30))
        .chain(lines.into_iter().take(40))
        .collect();
    if all.is_empty() {
        return "Nothing matches. kscript docs --print lists the pages.\n".into();
    }
    format!(
        "{}\nRead a page with: kscript docs --print NAME\n",
        all.join("\n")
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;")
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "host")]
    #[test]
    fn a_host_operation_requires_its_own_grant() {
        for (name, grant) in [
            ("hostRead", &["read"][..]),
            ("hostReadBytes", &["read"]),
            ("hostWrite", &["write"]),
            ("hostExchange", &["connect"]),
            ("hostRedisRead", &["connect"]),
            ("hostService", &["service"]),
            ("hostServiceRead", &["service"]),
            ("hostServiceBytes", &["service"]),
            ("hostServiceSave", &["service", "write"]),
            ("hostServiceReplace", &["edit", "service"]),
            ("hostProcess", &["exec"]),
            ("hostSend", &["listen"]),
            ("hostByteLength", &[]),
            ("hostDigest", &[]),
            ("hostInRequest", &[]),
            ("hostRunning", &[]),
            ("hostStat", &["read"]),
            ("hostCreated", &["read"]),
            ("hostList", &["read"]),
            ("hostReadLines", &["read"]),
            ("hostReadOrNull", &["read"]),
            ("hostApp", &["app-data"]),
            ("hostCreateFolder", &["write"]),
            ("hostCopy", &["read", "write"]),
            ("hostReplace", &["edit"]),
            ("hostAppend", &["edit"]),
            ("hostMove", &["edit"]),
            ("hostDelete", &["edit"]),
            ("hostAsk", &["ask"]),
            ("hostAskHidden", &["ask"]),
            ("hostAskKey", &["ask"]),
            ("hostOwn", &["ask"]),
            ("hostOwnWait", &["ask"]),
            ("hostGuard", &[]),
            ("hostTerminal", &[]),
            ("hostPrintError", &[]),
            ("hostLog", &[]),
            ("hostLogs", &[]),
            ("hostTestRequest", &[]),
            ("hostSleep", &[]),
            ("hostOs", &[]),
            ("hostScript", &[]),
            ("hostTemp", &[]),
            ("hostUser", &[]),
            ("hostMachine", &[]),
            ("hostTestRun", &[]),
            ("hostTestBuild", &[]),
            ("hostTestExec", &[]),
            ("hostTestReplace", &[]),
            ("hostTestCalls", &[]),
            ("hostTestListen", &[]),
            ("hostTestHeard", &[]),
            ("hostTestServer", &[]),
            ("hostTestSocket", &[]),
            ("hostTestCli", &[]),
            ("hostTestCheck", &[]),
            ("hostTestFake", &[]),
            ("hostTestSent", &[]),
            ("hostTestSteps", &[]),
            ("hostTestMark", &[]),
            ("hostTestPrinted", &[]),
            ("hostTestBudget", &[]),
            ("hostTestRelease", &[]),
            ("hostNote", &[]),
            ("hostSeal", &[]),
        ] {
            let program = super::Program {
                bodies: vec![crate::vm::Body {
                    slots: 0,
                    ops: vec![super::Op::Host(0)],
                    #[cfg(any(feature = "host", feature = "parallel-exec"))]
                    joins: vec![],
                }],
                strings: vec![name.into()],
                ..Default::default()
            };
            assert_eq!(super::requires(&program, 0), grant, "{name}");
            #[cfg(feature = "debug")]
            if !grant.is_empty() && !name.starts_with("hostAsk") {
                assert!(crate::debug::right(name).is_some(), "{name}");
            }
            // A window whose handler lacks one says so, and so does `build --app`.
            let options = crate::programs::options(name);
            for right in grant.iter().filter(|g| !["ask", "listen"].contains(g)) {
                let flag = format!("--{right}");
                assert!(
                    options.iter().any(|o| o.split(' ').next() == Some(&flag)),
                    "{name} {right}"
                );
            }
        }
    }

    #[test]
    fn a_description_omits_hidden_fields_and_values() {
        let mut root = crate::modules::memory_source("", true).unwrap();
        root.source = "type Token with [string] { hidden: true, oneOf: ['tk-1'] }\n\
                       export interface User {\n  name: string\n  password?: hidden string\n  token: Token\n}\n"
            .into();
        root.stmts = crate::syntax::parse(&root.source).unwrap();
        let graph = vec![root];
        let compiled = crate::compiler::compile(&graph).unwrap();
        for descriptor in compiled.types.as_array().unwrap() {
            let mut item = descriptor.clone();
            crate::omit_hidden(&mut item);
            // Nothing is added to a type that had no such entry.
            let keys = |v: &serde_json::Value| v.as_object().unwrap().len();
            assert!(keys(&item) <= keys(descriptor), "{item}");
            let text = item.to_string();
            match item["kind"].as_str() {
                Some("interface") => {
                    assert_eq!(item["fields"].as_object().unwrap().len(), 1, "{text}");
                    assert_eq!(item["optional"].as_array().map_or(0, Vec::len), 0, "{text}");
                }
                _ => assert!(!text.contains("tk-1"), "{text}"),
            }
        }
    }

    use super::*;

    #[test]
    fn routes_are_lowercase_origin_paths_with_known_types() {
        for good in [
            "/",
            "/guide/install/",
            "/lib/html/",
            "/assets/docs.css",
            "/assets/search.json",
            QUICKSTART,
            "/assets/fonts/A.woff2",
        ] {
            assert!(route_ok(good), "{good}");
        }
        for bad in [
            "",
            "guide/",
            "//x/",
            "/a//b/",
            "/../x/",
            "/./",
            "/.git/",
            "/x/..",
            "/a b/",
            "/x.exe",
            "/x",
            "/%2e%2e/",
            "/x\\y/",
            "/a/.hidden.css",
        ] {
            assert!(!route_ok(bad), "{bad}");
        }
        assert!(!route_ok(&format!("/{}/", "a".repeat(MAX_ROUTE))));
        // The renderer may name only lowercase text routes.
        assert!(library_route_ok("/lib/html/"));
        for bad in ["/Index.html", "/x.svg", "/assets/f.woff2", "/A/"] {
            assert!(!library_route_ok(bad), "{bad}");
        }
    }

    #[test]
    fn requests_need_the_listener_host_and_a_valid_route() {
        let hosts = ["127.0.0.1:9".to_owned(), "localhost:9".to_owned()];
        let parse = |s: &'static str| request(s.as_bytes(), &hosts);
        assert_eq!(
            parse("GET /lib/html/?q=1 HTTP/1.1\r\nHost: 127.0.0.1:9"),
            Some(("GET", "/lib/html/"))
        );
        assert_eq!(
            parse("HEAD / HTTP/1.0\r\nhost: localhost:9"),
            Some(("HEAD", "/"))
        );
        for bad in [
            "GET / HTTP/1.1\r\nHost: evil.example:9",
            "GET / HTTP/1.1\r\nHost: 127.0.0.1:9\r\nHost: evil.example",
            "GET / HTTP/1.1",
            "GET http://127.0.0.1:9/ HTTP/1.1\r\nHost: 127.0.0.1:9",
            "GET /../etc/passwd HTTP/1.1\r\nHost: 127.0.0.1:9",
            "GET / HTTP/2\r\nHost: 127.0.0.1:9",
            "GET  / HTTP/1.1\r\nHost: 127.0.0.1:9",
            "GET / HTTP/1.1\r\nBroken\r\nHost: 127.0.0.1:9",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn export_refuses_existing_content_and_links() {
        let root = std::env::temp_dir().join(format!("kscript-docs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let site = Site {
            pages: BTreeMap::from([
                ("/".to_owned(), b"home".to_vec()),
                ("/guide/install/".to_owned(), b"install".to_vec()),
                ("/assets/docs.css".to_owned(), b"css".to_vec()),
            ]),
        };
        let out = root.join("out");
        assert_eq!(site.export(&out).unwrap()["pages"], 3);
        assert_eq!(
            fs::read_to_string(out.join("guide/install/index.html")).unwrap(),
            "install"
        );
        assert_eq!(
            fs::read_to_string(out.join("assets/docs.css")).unwrap(),
            "css"
        );
        let code = |p: &Path| site.export(p).unwrap_err()["code"].clone();
        assert_eq!(code(&out), "KS_DOCS_EXPORT");
        fs::write(root.join("file"), "").unwrap();
        assert_eq!(code(&root.join("file")), "KS_DOCS_EXPORT");
        #[cfg(unix)]
        {
            fs::create_dir(root.join("empty")).unwrap();
            std::os::unix::fs::symlink(root.join("empty"), root.join("link")).unwrap();
            assert_eq!(code(&root.join("link")), "KS_DOCS_EXPORT");
            assert_eq!(fs::read_dir(root.join("empty")).unwrap().count(), 0);
        }
        fs::remove_dir_all(&root).unwrap();
    }
}
