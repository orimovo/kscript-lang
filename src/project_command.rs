//! Library-owned CLI commands. A pure, typed graph produces a data plan.
//! Only explicit CLI grants can send that plan to a child process.
use super::*;
use crate::{compiler, values::Val};
#[cfg(any(feature = "host", test))]
#[path = "command_env.rs"]
mod command_env;
#[path = "command_registry.rs"]
mod registry;

pub(crate) fn dispatch(command: &str, args: &[String]) -> Result<Option<Value>> {
    let root = &env::current_dir().map_err(|_| denied())?;
    if !has_manifest(root)? {
        return Ok(None);
    }
    let app = Rc::new(Package::load(root.to_owned(), None, PathBuf::new())?);
    let omit = app.selection(false)?;
    let qualified = command.contains('/');
    let mut selected = providers(&app, &omit, command)?;
    // Keep lock filenames tied to the declared alias, never a CLI path.
    let alias = if qualified {
        selected
            .values_mut()
            .next()
            .and_then(|spec| spec.as_object_mut()?.remove("alias"))
    } else {
        None
    };
    let requested = command;
    let command = alias.as_ref().and_then(Value::as_str).unwrap_or(command);
    let Some(spec) = selected.values().next() else {
        return Ok(None);
    };
    if env::var_os("KSCRIPT_ENV").is_some() && crate::environment(&mut vec![])? == "prod" {
        return Err(error(
            "KS_TOOL_ENVIRONMENT",
            "Developer commands are disabled in production",
        ));
    }
    let mut conflicts = available(Some(requested))?;
    if !conflicts.is_empty() {
        conflicts.extend(selected.keys().map(|id| json!({"package":id})));
        return Err(tools_registry::conflict(&conflicts));
    }
    let option = spec["option"].as_str().ok_or_else(manifest_error)?;
    let opts = Options::parse(args, option)?;
    let registry = registry::Registry::discover(&app, &omit, &selected)?;
    if opts.list {
        return Ok(Some(registry.list(command)));
    }
    if opts.write {
        registry.verify(command, true, false)?;
        return Ok(Some(json!({"command":command,"locked":true})));
    }
    let (selector, target) = registry.select(opts.selector, option)?;
    registry.verify(command, false, opts.executable.is_some())?;
    let mut result = registry.evaluate(selector, target, true)?;
    #[cfg(feature = "host")]
    if let Some(names) = command_env::names(&result).filter(|n| !n.is_empty()) {
        let mut all: BTreeSet<String> = names.into_keys().collect();
        all.extend(
            result["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned)),
        );
        result["passEnv"] = json!(all);
    }
    if let Some(executable) = opts.executable {
        return execute(executable, &opts.pass, &result).map(Some);
    }
    Ok(Some(result))
}

struct Options<'a> {
    selector: Option<&'a str>,
    list: bool,
    write: bool,
    executable: Option<&'a str>,
    pass: BTreeSet<&'a str>,
}

impl<'a> Options<'a> {
    fn parse(args: &'a [String], option: &str) -> Result<Self> {
        let usage = || {
            error(
                "KS_COMMAND_USAGE",
                &format!(
                    "Use --list, --lock, or {option} NAME with --plan or --exec ABSOLUTE_FILE [--pass-env KEY]"
                ),
            )
        };
        let list = args == ["--list"];
        let write = args == ["--lock"];
        let mut args = args.iter().map(String::as_str);
        if list || write {
            return Ok(Self {
                list,
                write,
                selector: None,
                executable: None,
                pass: BTreeSet::new(),
            });
        }
        let mut selector = None;
        let mut plan = false;
        let mut executable = None;
        let mut pass = BTreeSet::new();
        while let Some(flag) = args.next() {
            match flag {
                "--plan" if !plan => plan = true,
                "--exec" if executable.is_none() => {
                    executable = Some(args.next().ok_or_else(usage)?)
                }
                "--pass-env" if pass.insert(args.next().ok_or_else(usage)?) => {}
                s if selector.is_none() && s == option => {
                    selector = Some(args.next().ok_or_else(usage)?)
                }
                s if selector.is_none() && identifier_part(s) => selector = Some(s),
                s if selector.is_none() => {
                    selector = Some(
                        s.strip_prefix(option)
                            .and_then(|s| s.strip_prefix('='))
                            .ok_or_else(usage)?,
                    )
                }
                _ => return Err(usage()),
            }
        }
        if (plan && executable.is_some()) || (executable.is_none() && !pass.is_empty()) {
            return Err(usage());
        }
        if selector.is_some_and(|s| s.len() > 128 || !identifier_part(s)) {
            return Err(usage());
        }
        Ok(Self {
            selector,
            list,
            write,
            executable,
            pass,
        })
    }
}

#[cfg(not(feature = "host"))]
fn execute(_: &str, _: &BTreeSet<&str>, _: &Value) -> Result<Value> {
    Err(error(
        "KS_GRANT",
        "Command execution requires a host-enabled CLI",
    ))
}

#[cfg(feature = "host")]
fn execute(executable: &str, pass: &BTreeSet<&str>, request: &Value) -> Result<Value> {
    use crate::process;
    use std::time::{Duration, Instant};
    let grant = || {
        error(
            "KS_GRANT",
            "Grant the exact executable and each required variable by name",
        )
    };
    let path = process::grant(executable).map_err(|_| grant())?;
    let program = request["program"]
        .as_str()
        .filter(|s| identifier_part(s))
        .ok_or_else(grant)?;
    if path.file_name().and_then(|s| s.to_str())
        != Some(&format!("{program}{}", env::consts::EXE_SUFFIX))
    {
        return Err(grant());
    }
    let required = request["required"].as_array().ok_or_else(grant)?;
    let mut variables = BTreeMap::new();
    let mut granted = BTreeSet::new();
    for key in required {
        let key = key
            .as_str()
            .filter(|key| {
                pass.contains(key)
                    && !key.is_empty()
                    && key
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            })
            .ok_or_else(grant)?;
        let value = env::var_os(key).filter(|v| !v.is_empty()).ok_or_else(|| {
            error(
                "KS_ENV_MISSING",
                &format!("Missing required variable {key}"),
            )
        })?;
        variables.insert(key, value);
        granted.insert(key);
    }
    if variables.len() != required.len() {
        return Err(grant());
    }
    // Named values in the plan: each needs its own grant and is never put in
    // the child's environment.
    let used = command_env::names(request).ok_or_else(grant)?;
    // The plan declares every name it uses, so a review of the plan shows the
    // whole grant. A name is either a value in the plan or a child variable.
    if !command_env::declares(request) {
        return Err(error(
            "KS_GRANT",
            "The plan must list the named values it uses in values",
        ));
    }
    for name in used.keys() {
        if granted.contains(name.as_str()) || !pass.contains(name.as_str()) {
            return Err(error(
                "KS_GRANT",
                &format!("Grant {name} with --pass-env, and not as both a variable and a value"),
            ));
        }
        granted.insert(name.as_str());
    }
    if &granted != pass {
        return Err(grant());
    }
    let (args, input, _files) =
        command_env::expand(request, |name| env::var_os(name)).map_err(|code| match code {
            "KS_ENV_MISSING" => error(code, "A granted variable is missing or empty"),
            _ => grant(),
        })?;
    // After expansion, which has validated every value.
    command_env::required_files(request, |name| env::var_os(name)).map_err(|code| match code {
        "KS_ENV_MISSING" => error(code, "A granted variable is missing or empty"),
        "KS_IO" => error(
            code,
            "A file the plan requires is missing, empty or not a regular file",
        ),
        _ => grant(),
    })?;
    let args = stdio::from_json(json!(args)).map_err(|_| grant())?;
    let result = process::invoke(
        &path,
        &args,
        Instant::now() + Duration::from_secs(300),
        Some(input),
        variables,
    )
    .map_err(|code| error(code, "Command process failed"))?;
    let result = stdio::to_json(&result).map_err(|code| error(&code, "Invalid command result"))?;
    // Never echo process streams, which may contain credentials.
    if result["code"] != 0 {
        return Err(error(
            "KS_COMMAND_EXIT",
            &format!("{program} exited with status {}", result["code"]),
        ));
    }
    Ok(json!({"program":program,"code":0}))
}

fn providers(app: &Package, omit: &Labels, command: &str) -> Result<BTreeMap<String, Value>> {
    let root = &app.root;
    let mut selected = BTreeMap::new();
    let mut budget = MAX_BYTES;
    for (name, dep) in &app.dependencies {
        let (Some(pin), Some(path)) = (&dep.pin, &dep.path) else {
            continue;
        };
        if !dep.labels.is_disjoint(omit) || command.contains('/') && command != name {
            continue;
        }
        let package = resolve_path(app, root, path, true)?;
        let manifest = read(&package.join(MANIFEST), &mut budget)?;
        if digest(&manifest) != pin["manifestSha256"] {
            return Err(error(
                "KS_LOCK_DRIFT",
                "Review the installed command manifest",
            ));
        }
        let data: Value = serde_json::from_str(&manifest).map_err(|_| manifest_error())?;
        if command == name {
            let Some(entries) = data["commands"].as_object() else {
                continue;
            };
            if entries.len() != 1 || data["name"] != *name {
                return Err(manifest_error());
            }
            let (alias, spec) = entries.iter().next().unwrap();
            if !valid(alias) || alias == "ide" || !spec.is_object() || !command_spec(spec) {
                return Err(manifest_error());
            }
            let mut spec = spec.clone();
            spec["alias"] = json!(alias);
            selected.insert(name.clone(), spec);
            continue;
        }
        let spec = &data["commands"][command];
        if !spec.is_object() {
            continue;
        }
        if data["name"] != *name || !command_spec(spec) {
            return Err(manifest_error());
        }
        selected.insert(name.clone(), spec.clone());
    }
    if let Some(spec) = selected.values().next()
        && selected
            .values()
            .any(|item| item["file"] != spec["file"] || item["option"] != spec["option"])
    {
        return Err(error(
            "KS_COMMAND_CONFLICT",
            "Selected libraries disagree on command input",
        ));
    }
    Ok(selected)
}

#[cfg(feature = "host")]
pub(crate) fn launch(
    args: &mut Vec<String>,
    named: &mut bool,
    lifecycle: &mut Option<Lifecycle>,
) -> Result<Option<Value>> {
    let first = args.first().map_or("", String::as_str);
    let shorthand = first.ends_with(".kscript") && !first.starts_with('-');
    if (!shorthand && !matches!(first, "" | "run" | "serve" | "build" | "--env"))
        || args.iter().any(|s| matches!(s.as_str(), "--help" | "-h"))
        || env::var("KSCRIPT_ENV").as_deref() == Ok("prod")
    {
        return Ok(None);
    }
    let explicit = if shorthand {
        Some(first)
    } else {
        args.get(1)
            .map(String::as_str)
            .filter(|s| !s.starts_with('-') && first != "--env")
    };
    if let Some(file) = explicit {
        let path = Path::new(file);
        if !file.ends_with(".kscript")
            || path
                .parent()
                .is_some_and(|p| !p.as_os_str().is_empty() && p != Path::new("."))
        {
            return Ok(None);
        }
    }
    let root = env::current_dir().map_err(|_| denied())?;
    if !has_manifest(&root)?
        || !(lock_exists(&root.join("kscript.command-deploy.lock"))?
            || root
                .join("environments")
                .try_exists()
                .map_err(|_| denied())?
            || root
                .join("environments.kscript")
                .try_exists()
                .map_err(|_| denied())?)
    {
        return Ok(None);
    }
    let app = Rc::new(Package::load(root, None, PathBuf::new())?);
    if !app.dependencies.contains_key("kscript/run") {
        return Ok(None);
    }
    let omit = app.selection(false)?;
    let specs = providers(&app, &omit, "deploy")?;
    if !specs.contains_key("kscript/run") {
        return Ok(None);
    }
    if shorthand || matches!(first, "" | "--env") {
        args.insert(0, "run".into());
    }
    if args.iter().filter(|s| *s == "--env").count() > 1 {
        return Err(crate::usage());
    }
    let requested = if let Some(pos) = args.iter().position(|s| s == "--env") {
        let name = args.get(pos + 1).ok_or_else(crate::usage)?.clone();
        args.drain(pos..pos + 2);
        Some(name)
    } else {
        env::var("KSCRIPT_ENV").ok()
    };
    let one_off = args.get(1).is_some_and(|s| !s.starts_with('-'));
    *named = true;
    if requested.as_deref() == Some("none") {
        return Ok(None);
    }
    let registry = registry::Registry::discover(&app, &omit, &specs)?;
    if args == &["run", "--list"] {
        return Ok(Some(registry.list("run")));
    }
    let mut selected = requested;
    if selected.is_none() {
        selected = dotenv(&app.root, ".env")?.remove("KSCRIPT_ENV");
    }
    if selected.is_none() {
        selected = registry.dotenv_target()?;
    }
    let (name, target) = registry.select(selected.as_deref(), "--env")?;
    if target.provider != "kscript/run" {
        return Err(error("KS_COMMAND_TARGET", "Select a named run environment"));
    }
    let preview = args == &["run", "--plan"];
    registry.verify("deploy", false, !preview)?;
    let setup = registry.evaluate(name, target, false)?;
    let invalid = || error("KS_ENVIRONMENT", "Invalid launch setup");
    let entry = setup["entry"].as_str().ok_or_else(invalid)?;
    if !entry.is_empty() {
        if !local_path(entry) || !entry.ends_with(".kscript") {
            return Err(invalid());
        }
        let path = resolve_path(&app, &app.root, entry, false)?;
        if args.get(1).is_none_or(|s| s.starts_with('-')) && !preview {
            args.insert(1, path.to_str().ok_or_else(invalid)?.to_owned());
        }
    }
    let variable = |s: &str| {
        s.len() <= 128
            && s != "KSCRIPT_ENV"
            && s.as_bytes().first().is_some_and(|b| !b.is_ascii_digit())
            && s.bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    };
    let required = setup["required"].as_array().ok_or_else(invalid)?;
    if setup["name"] != name
        || !matches!(setup["runtime"].as_str(), Some("host" | "docker"))
        || !matches!(setup["kind"].as_str(), Some("site" | "script" | "service"))
        || !setup["port"]
            .as_u64()
            .is_some_and(|p| p <= 65535 && (p > 0) == (setup["kind"] == "site"))
        || required.iter().any(|v| !v.as_str().is_some_and(variable))
        || setup["variables"]
            .as_object()
            .ok_or_else(invalid)?
            .iter()
            .any(|(k, v)| !variable(k) || !v.is_string())
    {
        return Err(invalid());
    }
    if preview {
        let services = setup["services"].as_object().ok_or_else(invalid)?;
        let mut keys = BTreeSet::new();
        for spec in services.values() {
            if let Some(names) = spec.get("required") {
                for v in names.as_array().ok_or_else(invalid)? {
                    keys.insert(v.as_str().filter(|s| variable(s)).ok_or_else(invalid)?);
                }
            }
        }
        let before = setup["before"].as_array().ok_or_else(invalid)?.len();
        let after = setup["after"].as_array().ok_or_else(invalid)?.len();
        let mut pass = keys.clone();
        for v in required {
            keys.insert(v.as_str().ok_or_else(invalid)?);
        }
        if before + after > 0 {
            pass = keys.clone();
            pass.extend(
                setup["variables"]
                    .as_object()
                    .ok_or_else(invalid)?
                    .keys()
                    .map(String::as_str),
            );
        }
        return Ok(Some(json!({
            "name":name,"entry":entry,"kind":setup["kind"],"runtime":setup["runtime"],
            "port":setup["port"],"providers":setup["providers"],"required":keys,
            "reload":setup["reload"],"before":before,"after":after,"passEnv":pass,
            "services":services.keys().collect::<Vec<_>>()
        })));
    }
    if args[0] == "build" {
        return Ok(None);
    }
    if setup["runtime"] != "host" {
        return Err(error(
            "KS_GRANT",
            "Use deploy with an explicit executable grant for container plans",
        ));
    }
    let file = setup["envFile"].as_str().ok_or_else(invalid)?;
    if !file.is_empty() && (!file.starts_with(".env") || !local_path(file) || file.contains('/')) {
        return Err(invalid());
    }
    let default_file = format!(".env.{name}");
    let values = dotenv(
        &app.root,
        if file.is_empty() { &default_file } else { file },
    )?;
    let base = dotenv(&app.root, ".env")?;
    for item in required {
        let key = item.as_str().ok_or_else(invalid)?;
        if setup["variables"][key].as_str().is_none_or(str::is_empty)
            && env::var_os(key).is_none_or(|v| v.is_empty())
            && values
                .get(key)
                .or_else(|| base.get(key))
                .is_none_or(String::is_empty)
        {
            return Err(error(
                "KS_ENV_MISSING",
                &format!("Missing required variable {key}"),
            ));
        }
    }
    if one_off {
        return Ok(None);
    }
    *lifecycle = Lifecycle::prepare(args, &app.root, &setup, |key| {
        setup["variables"][key]
            .as_str()
            .map(str::to_owned)
            .or_else(|| env::var(key).ok())
            .or_else(|| values.get(key).or_else(|| base.get(key)).cloned())
    })?;
    // Consuming lifecycle grants must never turn an option value or
    // reordered script into a replacement application entry.
    if entry.is_empty() && args.get(1).is_some_and(|s| !s.starts_with('-')) {
        return Err(crate::usage());
    }
    if setup["kind"] == "site" {
        args[0] = "serve".into();
        if !args
            .iter()
            .any(|s| matches!(s.as_str(), "--port" | "--listen" | "--listen-public"))
        {
            let port = setup["port"]
                .as_u64()
                .filter(|p| (1..=65535).contains(p))
                .ok_or_else(invalid)?;
            let end = args.len() - usize::from(args.last().is_some_and(|s| s == "--locked"));
            args.splice(end..end, ["--port".into(), port.to_string()]);
        }
    }
    Ok(None)
}

// Only inspect project-local data. Never evaluate shell syntax or publish
// the values to the process environment or the plan preview.
#[cfg(feature = "host")]
fn dotenv(root: &Path, file: &str) -> Result<BTreeMap<String, String>> {
    let path = root.join(file);
    let mut values = BTreeMap::new();
    if lock_exists(&path)? {
        let mut budget = 65536;
        for line in read(&path, &mut budget)?.lines() {
            if let Some((key, value)) = line.trim().split_once('=') {
                values.insert(
                    key.trim().to_owned(),
                    value.trim().trim_matches(['\'', '"']).to_owned(),
                );
            }
        }
    }
    Ok(values)
}
