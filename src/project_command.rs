//! Library-owned CLI commands. A pure, typed graph produces a data plan.
//! Only explicit CLI grants can send that plan to a child process.
use super::*;
use crate::{compiler, values::Val};
#[path = "command_registry.rs"]
mod registry;

pub(crate) fn dispatch(command: &str, args: &[String]) -> Result<Option<Value>> {
    let root = &env::current_dir().map_err(|_| denied())?;
    if !has_manifest(root)? {
        return Ok(None);
    }
    let app = Rc::new(Package::load(root.to_owned(), None, PathBuf::new())?);
    let omit = app.selection(false)?;
    let mut selected = BTreeMap::new();
    let mut budget = MAX_BYTES;
    for (name, dep) in &app.dependencies {
        let (Some(pin), Some(path)) = (&dep.pin, &dep.path) else {
            continue;
        };
        if !dep.labels.is_disjoint(&omit) {
            continue;
        }
        let package = resolve_path(&app, root, path, true)?;
        let manifest = read(&package.join(MANIFEST), &mut budget)?;
        if digest(&manifest) != pin["manifestSha256"] {
            return Err(error(
                "KS_LOCK_DRIFT",
                "Review the installed command manifest",
            ));
        }
        let data: Value = serde_json::from_str(&manifest).map_err(|_| manifest_error())?;
        let spec = &data["commands"][command];
        if !spec.is_object() {
            continue;
        }
        if data["name"] != *name || !command_spec(spec) {
            return Err(manifest_error());
        }
        selected.insert(name.clone(), spec.clone());
    }
    let Some(spec) = selected.values().next() else {
        return Ok(None);
    };
    if selected
        .values()
        .any(|item| item["file"] != spec["file"] || item["option"] != spec["option"])
    {
        return Err(error(
            "KS_COMMAND_CONFLICT",
            "Selected libraries disagree on command input",
        ));
    }
    if env::var_os("KSCRIPT_ENV").is_some() && crate::environment(&mut vec![])? == "prod" {
        return Err(error(
            "KS_TOOL_ENVIRONMENT",
            "Developer commands are disabled in production",
        ));
    }
    if crate::global_root()?
        .join("tools")
        .join(format!("{command}.json"))
        .try_exists()
        .map_err(|_| denied())?
    {
        return Err(error(
            "KS_COMMAND_CONFLICT",
            "An installed tool also declares this command",
        ));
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
    let program = registry.compile(target)?;
    // The selector occupies slot zero. Scoped handlers can allocate scratch locals.
    let mut locals = vec![Val::Null; program.bodies[0].slots];
    locals[0] = Val::Str(selector.to_owned().into());
    let plan = || program.call_export(locals);
    #[cfg(feature = "host")]
    let plan = || crate::system::with_plan_deadline(plan);
    let result = plan()
        .and_then(|val| stdio::to_json(&val))
        .map_err(|code| error(&code, "The project or library rejected this command input"))?;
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
    }
    if variables.len() != pass.len() || required.len() != pass.len() {
        return Err(grant());
    }
    let input = request["input"].as_str().ok_or_else(grant)?.to_owned();
    let args = stdio::from_json(request["args"].clone()).map_err(|_| grant())?;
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
