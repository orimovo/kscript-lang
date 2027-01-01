//! Library-owned CLI commands. A pure, typed graph produces a data plan.
//! Only explicit CLI grants can send that plan to a child process.
use super::*;
use crate::{compiler, values::Val};
use std::collections::{BTreeMap, BTreeSet};
#[cfg(any(feature = "host", test))]
#[path = "command_env.rs"]
pub(super) mod command_env;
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
    if environment::asks_production() {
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
    let new_project = args == ["--lock", super::site::NEW_PROJECT];
    let opts = Options::parse(if new_project { &args[..1] } else { args }, option)?;
    #[cfg_attr(not(feature = "host"), allow(unused_mut))]
    let mut registry = registry::Registry::discover(&app, &omit, &selected)?;
    if opts.list {
        return Ok(Some(registry.list(command)));
    }
    if opts.write {
        // A program that no grant could name is told now, not at a deployment.
        // The blocks share one time limit, so a lock is not held for each.
        let check = || listed_programs(&registry);
        #[cfg(feature = "host")]
        let check = || crate::system::with_plan_deadline(check);
        check()?;
        #[cfg(feature = "host")]
        if command == "deploy" && !new_project {
            crate::system::with_plan_deadline(|| addressed(&app, &registry))?;
        }
        registry.verify(command, true, false)?;
        return Ok(Some(json!({"command":command,"locked":true})));
    }
    let (selector, target) = registry.select(opts.selector, option)?;
    registry.verify(command, false, !opts.executables.is_empty())?;
    #[cfg(feature = "host")]
    let settings = deployed(&app, &registry, selector, target)?;
    let selector = selector.to_owned();
    #[cfg(feature = "host")]
    registry.require(&selector, &settings["server"]);
    let (selector, target) = registry.select(Some(&selector), option)?;
    // A plan does not carry the queue that a local run takes.
    if target.provider == "kscript/run"
        && registry
            .evaluate(selector, target, false)
            .is_ok_and(|setup| setup["overrides"].get("jobs").is_some())
    {
        crate::runtime::report(format_args!(
            "config({{jobs: ..}}) is for --service local. A deployment takes its queue from the settings of its service"
        ));
    }
    let mut result = registry.evaluate(selector, target, true)?;
    // `steps(deploy:)` of a run environment stands around the plan, in a shape
    // that a CLI which does not know it cannot execute.
    let mut deploying = Value::Null;
    if result.get("deploying").is_some() {
        deploying = result["deploying"].take();
        result = result["then"].take();
    }
    let first = programs_first(&deploying)?;
    #[cfg(feature = "host")]
    let (refusal, unchecked) = match command {
        "deploy" => {
            let (name, target) = registry.select(Some(selector), option)?;
            match address(&app, &registry, name, target)? {
                Address::Missing(refusal) => (Some(refusal), None),
                Address::Unchecked(told) => (None, Some(told)),
                Address::Fine => (None, None),
            }
        }
        _ => (None, None),
    };
    if !opts.executables.is_empty() {
        #[cfg(feature = "host")]
        if let Some(refusal) = refusal {
            return Err(refusal);
        }
        return execute(&opts.executables, &opts.pass, &result, &opts.steps, &first).map(Some);
    }
    #[cfg(feature = "host")]
    if let Some(steps) = steps(&result)
        && let Some(names) = used_names(&steps)
        && (!names.is_empty() || result.get("steps").is_some())
    {
        let programs: BTreeSet<_> = steps
            .iter()
            .filter_map(|step| step["program"].as_str().map(str::to_owned))
            .collect();
        let mut all = names;
        for step in &steps {
            all.extend(
                step["required"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_owned)),
            );
        }
        // What a review of a plan with steps has to grant, in one place.
        if result.get("steps").is_some() {
            result["exec"] = json!(programs);
        }
        result["passEnv"] = json!(all);
    }
    if !deploying.is_null() {
        result["deploying"] = deploying;
    }
    #[cfg(feature = "host")]
    if !settings.is_null() {
        result["settings"] = settings;
    }
    #[cfg(feature = "host")]
    if let Some(refusal) = refusal {
        result["blockers"] = json!([refusal]);
    }
    #[cfg(feature = "host")]
    if let Some(told) = unchecked {
        result["notes"] = json!([told]);
    }
    Ok(Some(result))
}

/// Which settings of the entry its program carries, and which the server has to
/// give: names only. Null without an entry that declares settings. A value that
/// is wrong, or a secret in a file, stops the plan.
#[cfg(feature = "host")]
fn deployed(
    app: &Rc<Package>,
    registry: &registry::Registry,
    selector: &str,
    target: &registry::Target,
) -> Result<Value> {
    // Only the settings library, or a stand-in with its rights, has a block.
    let settings =
        |(name, dep): (&String, &Dependency)| name == "kscript/settings" || dep.grants.settings();
    if !app.dependencies.iter().any(settings) {
        return Ok(Value::Null);
    }
    // An entry that is not in this checkout, such as one of a finished image,
    // cannot be asked. The plan says so and not nothing.
    match deployed_program(app, registry, selector, target)? {
        None => Ok(Value::Null),
        Some(Ok(graph)) => compiler::settings_plan(&graph),
        Some(Err(error)) => Ok(json!({"unread": error["code"]})),
    }
}

/// The program that a run environment names, loaded as a deployment builds it.
#[cfg(feature = "host")]
fn deployed_program(
    app: &Rc<Package>,
    registry: &registry::Registry,
    selector: &str,
    target: &registry::Target,
) -> Result<Option<Result<Vec<Module>>>> {
    if target.provider != "kscript/run" {
        return Ok(None);
    }
    let setup = registry.evaluate(selector, target, false)?;
    let entry = setup["entry"].as_str().unwrap_or_default();
    if entry.is_empty() || !local_path(entry) {
        return Ok(None);
    }
    let set = setup["variables"].as_object().into_iter().flatten();
    // The program is built elsewhere. No file of this machine is part of it.
    environment::mode(environment::Mode::Build);
    environment::decided(
        &app.root,
        environment::Chosen {
            name: Some(selector.to_owned()),
            reason: "flag",
            set: set
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect(),
            config: setup.get("overrides").filter(|v| v.is_object()).cloned(),
            services: setup["providers"].as_array().is_some_and(|p| !p.is_empty()),
            file: None,
        },
    );
    let graph = resolve_path(app, &app.root, entry, false).and_then(|path| load(&path, false));
    Ok(Some(graph))
}

/// What a deployment knows of the site's address.
#[cfg(feature = "host")]
enum Address {
    Fine,
    /// Its pages would only fail: the refusal.
    Missing(Value),
    /// Nobody can say from here: what to tell.
    Unchecked(String),
}

/// A program that is asked here is compiled. One that cannot be, and may need
/// an address that nothing names, is said to be unchecked.
#[cfg(feature = "host")]
fn address(
    app: &Rc<Package>,
    registry: &registry::Registry,
    selector: &str,
    target: &registry::Target,
) -> Result<Address> {
    let manifest = app.manifest.as_deref();
    // The loader has moved `http.origin` into the policy.
    let named = manifest.is_some_and(|m| {
        !m["httpPolicy"]["origin"].is_null() || !m["environments"][selector]["origin"].is_null()
    });
    let unchecked = |why: String| match named || !app.dependencies.contains_key("kscript/auth") {
        true => Address::Fine,
        false => Address::Unchecked(format!(
            "The address of the site was not checked for {selector}: {why}. Without http.origin, or an origin under that environment, sign-in fails"
        )),
    };
    let cannot = |error: Value| {
        let code = error["code"].as_str().unwrap_or_default();
        unchecked(format!("its program cannot be read here ({code})"))
    };
    let graph = match deployed_program(app, registry, selector, target)? {
        None => return Ok(unchecked("no program of it is named here".to_owned())),
        Some(Err(error)) => return Ok(cannot(error)),
        Some(Ok(graph)) => graph,
    };
    Ok(match compiler::compile(&graph) {
        Err(error) => cannot(error),
        Ok(compiled) if super::site::missing(&graph, &compiled.program) => {
            let after = "then kscript lock, then kscript deploy --lock";
            Address::Missing(super::site::refusal(Some(selector), after))
        }
        Ok(_) => Address::Fine,
    })
}

/// The commands that the libraries of this project run as programs, with their
/// library. For a listing, so a project that cannot be read has none.
#[cfg(feature = "host")]
pub(crate) fn programs() -> Vec<(String, String)> {
    let names = || -> Result<Vec<_>> {
        let root = &env::current_dir().map_err(|_| denied())?;
        let app = Package::load(root.to_owned(), None, PathBuf::new())?;
        let mut budget = MAX_BYTES;
        let mut found = vec![];
        for (library, dep) in &app.dependencies {
            // One from GitHub adds no command.
            let manifest = match app.line_manifest(library)? {
                Some(manifest) => manifest,
                None => {
                    let Some(path) = dep.path.as_ref().filter(|_| dep.published.is_none()) else {
                        continue;
                    };
                    let manifest = resolve_path(&app, root, path, true)?.join(MANIFEST);
                    read(&manifest, &mut budget)?
                }
            };
            let data: Value = serde_json::from_str(&manifest).map_err(|_| manifest_error())?;
            for (name, spec) in data["commands"].as_object().into_iter().flatten() {
                if spec["program"].is_string() && valid(name) {
                    found.push((name.clone(), library.clone()));
                }
            }
        }
        Ok(found)
    };
    names().unwrap_or_default()
}

/// A command that a library runs as a program.
#[cfg(feature = "host")]
pub(crate) struct Program {
    pub(crate) library: String,
    pub(crate) function: String,
    /// Where the project keeps each folder of the library, by its name.
    pub(crate) folders: BTreeMap<String, String>,
}

#[cfg(feature = "host")]
pub(crate) fn program(command: &str) -> Result<Option<Program>> {
    let root = &env::current_dir().map_err(|_| denied())?;
    if !has_manifest(root)? {
        return Ok(None);
    }
    let app = Rc::new(Package::load(root.to_owned(), None, PathBuf::new())?);
    let found = providers(&app, &app.selection(false)?, command)?;
    let program = found.iter().find_map(|(library, spec)| {
        let function = spec["program"].as_str()?;
        Some((library.clone(), function.to_owned()))
    });
    let Some((library, function)) = program else {
        return Ok(None);
    };
    if environment::heads_for_production(&[])? {
        return Err(error(
            "KS_TOOL_ENVIRONMENT",
            "Developer commands are disabled in production",
        ));
    }
    let mut others = available(Some(command))?;
    if found.len() > 1 || !others.is_empty() {
        others.extend(found.keys().map(|id| json!({"package":id})));
        return Err(tools_registry::conflict(&others));
    }
    let package = match app.line_manifest(&library)? {
        Some(manifest) => Package::held(&app, &library, &manifest)?,
        None => {
            let path = app.dependencies[&library].path.as_deref();
            let root = resolve_path(&app, root, path.ok_or_else(manifest_error)?, true)?;
            Package::load(root, Some(&library), PathBuf::new())?
        }
    };
    let folders = package.folders.iter().map(|folder| {
        let name = folder_name(folder);
        let dir = app.paths.get(name).unwrap_or(folder);
        (name.to_owned(), dir.clone())
    });
    Ok(Some(Program {
        folders: folders.collect(),
        library,
        function,
    }))
}

struct Options<'a> {
    selector: Option<&'a str>,
    list: bool,
    write: bool,
    executables: BTreeSet<&'a str>,
    pass: BTreeSet<&'a str>,
    /// The programs of `steps(deploy:)`.
    steps: BTreeSet<&'a str>,
}

impl<'a> Options<'a> {
    fn parse(args: &'a [String], option: &str) -> Result<Self> {
        let usage = || {
            error(
                "KS_COMMAND_USAGE",
                &format!(
                    "Use --list, --lock, or {option} NAME with --plan or --exec ABSOLUTE_FILE [--exec ABSOLUTE_FILE] [--pass-env KEY]"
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
                executables: BTreeSet::new(),
                pass: BTreeSet::new(),
                steps: BTreeSet::new(),
            });
        }
        let mut selector = None;
        let mut plan = false;
        let mut executables = BTreeSet::new();
        let mut pass = BTreeSet::new();
        let mut steps = BTreeSet::new();
        while let Some(flag) = args.next() {
            match flag {
                "--plan" if !plan => plan = true,
                "--exec" if executables.insert(args.next().ok_or_else(usage)?) => {}
                "--pass-env" if pass.insert(args.next().ok_or_else(usage)?) => {}
                "--step-exec" if steps.insert(args.next().ok_or_else(usage)?) => {}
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
        let granted = !pass.is_empty() || !steps.is_empty();
        if (plan && !executables.is_empty()) || (executables.is_empty() && granted) {
            return Err(usage());
        }
        if selector.is_some_and(|s| s.len() > 128 || !identifier_part(s)) {
            return Err(usage());
        }
        Ok(Self {
            selector,
            list,
            write,
            executables,
            pass,
            steps,
        })
    }
}

/// Refuses a program that no grant could name, in every target. A target that
/// cannot be asked now is named, and it does not stop the lock.
fn listed_programs(registry: &registry::Registry) -> Result<()> {
    for (name, target) in &registry.targets {
        // A run environment is asked for its setup, which holds them also
        // when its plan cannot be made yet.
        let plan = target.provider != "kscript/run";
        match registry.evaluate(name, target, plan) {
            Ok(found) => {
                programs_first(&found["deploying"])?;
            }
            Err(failed) => crate::runtime::report(format_args!(
                "Could not check the deploy programs of {} ({})",
                crate::terminal::clean(name),
                plain_code(&failed)
            )),
        }
    }
    Ok(())
}

/// A block can throw a failure with a code of its own words. Only a diagnostic
/// code is printed.
fn plain_code(failed: &Value) -> &str {
    let plain = |byte: u8| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_';
    failed["code"]
        .as_str()
        .filter(|code| {
            code.strip_prefix("KS_")
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(plain))
        })
        .unwrap_or("KS_THROW")
}

/// The programs of `steps(deploy:)`: a command line, or a list of its words.
fn programs_first(listed: &Value) -> Result<Vec<Vec<String>>> {
    let invalid = || {
        error(
            "KS_GRANT",
            "steps(deploy:) takes at most 16 programs, each named without a folder",
        )
    };
    if listed.is_null() {
        return Ok(Vec::new());
    }
    let listed = listed.as_array().filter(|all| all.len() <= 16);
    let mut programs = Vec::new();
    for step in listed.ok_or_else(invalid)? {
        let words: Vec<String> = match step.as_str() {
            Some(line) => line.split_whitespace().map(str::to_owned).collect(),
            None => step
                .as_array()
                .ok_or_else(invalid)?
                .iter()
                .map(|word| word.as_str().map(str::to_owned).ok_or_else(invalid))
                .collect::<Result<_>>()?,
        };
        let named = words.first().is_some_and(|name| identifier_part(name));
        let size = words.iter().map(String::len).sum::<usize>();
        if !named || words.len() > 64 || size > 16384 || words.iter().any(|w| w.contains('\0')) {
            return Err(invalid());
        }
        programs.push(words);
    }
    Ok(programs)
}

/// Stops the lock when every environment that can be deployed would only serve
/// pages that fail. One that has its address is not held back by another: the
/// lock is of them all, and each deployment is refused for itself. Only a run
/// environment names a program, so no other provider holds the lock open. Only
/// one that a plan can be made of is deployed. They share one time limit.
#[cfg(feature = "host")]
fn addressed(app: &Rc<Package>, registry: &registry::Registry) -> Result<()> {
    let (mut lacking, mut served) = (Vec::new(), false);
    for (name, target) in &registry.targets {
        if registry.evaluate(name, target, true).is_ok() {
            match address(app, registry, name, target)? {
                Address::Missing(refusal) => lacking.push(refusal),
                Address::Unchecked(told) => {
                    crate::runtime::report(format_args!("NOTE {told}"));
                    served |= target.provider == "kscript/run";
                }
                Address::Fine => served |= target.provider == "kscript/run",
            }
        }
    }
    if !served && !lacking.is_empty() {
        return Err(lacking.swap_remove(0));
    }
    for refusal in lacking {
        let told = refusal["message"].as_str().unwrap_or_default();
        crate::runtime::report(format_args!("NOTE {told}. It is not deployed until then"));
    }
    Ok(())
}

#[cfg(not(feature = "host"))]
fn execute(
    _: &BTreeSet<&str>,
    _: &BTreeSet<&str>,
    _: &Value,
    _: &BTreeSet<&str>,
    _: &[Vec<String>],
) -> Result<Value> {
    Err(error(
        "KS_GRANT",
        "Command execution requires a host-enabled CLI",
    ))
}

#[cfg(feature = "host")]
const MAX_STEPS: usize = 16;
#[cfg(feature = "host")]
const STEP_SECONDS: u64 = 300;
#[cfg(feature = "host")]
const MAX_STEP_SECONDS: u64 = 900;

/// The programs a plan runs, in order: its `steps`, or the plan itself. None
/// when the list, or a step, is not in the closed shape.
#[cfg(feature = "host")]
fn steps(plan: &Value) -> Option<Vec<&Value>> {
    let Some(steps) = plan.get("steps") else {
        return Some(vec![plan]);
    };
    let steps = steps.as_array()?;
    let known = |key: &String| {
        matches!(
            key.as_str(),
            "program" | "args" | "input" | "required" | "values" | "files" | "timeout" | "digest"
        )
    };
    (plan.as_object()?.keys().all(|key| key == "steps")
        && (1..=MAX_STEPS).contains(&steps.len())
        && steps
            .iter()
            .all(|step| step.as_object().is_some_and(|step| step.keys().all(known))))
    .then(|| steps.iter().collect())
}

/// Every variable of the caller that the steps put into arguments and input.
#[cfg(feature = "host")]
fn used_names(steps: &[&Value]) -> Option<BTreeSet<String>> {
    let mut all = BTreeSet::new();
    for step in steps {
        all.extend(command_env::names(step)?.into_keys());
    }
    (all.len() <= command_env::MAX_NAMES).then_some(all)
}

/// One checked step: nothing in it depends on what an earlier step does, apart
/// from the digests.
#[cfg(feature = "host")]
struct Step<'a> {
    request: &'a Value,
    program: &'a str,
    path: &'a Path,
    variables: BTreeMap<&'a str, std::ffi::OsString>,
    timeout: std::time::Duration,
}

#[cfg(feature = "host")]
fn execute(
    executables: &BTreeSet<&str>,
    pass: &BTreeSet<&str>,
    plan: &Value,
    granted_steps: &BTreeSet<&str>,
    first: &[Vec<String>],
) -> Result<Value> {
    use crate::process;
    use std::time::{Duration, Instant};
    let grant = || {
        error(
            "KS_GRANT",
            "Grant the exact executable and each required variable by name",
        )
    };
    let missing = || error("KS_ENV_MISSING", "A granted variable is missing or empty");
    let mut programs = BTreeMap::new();
    for executable in executables {
        let path = process::grant(executable).map_err(|_| grant())?;
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_suffix(env::consts::EXE_SUFFIX))
            .ok_or_else(grant)?
            .to_owned();
        // Two files with one name leave open which one a step would start.
        if programs.insert(name, path).is_some() {
            return Err(grant());
        }
    }
    let requests = steps(plan).ok_or_else(|| {
        error(
            "KS_GRANT",
            "The plan's steps are not in a form this CLI can check",
        )
    })?;
    let used = used_names(&requests).ok_or_else(grant)?;
    let staged = plan.get("steps").is_some();
    // Everything is checked before the first program starts, so a missing grant
    // or value for a later step leaves nothing half done.
    let mut checked = Vec::new();
    let mut started = BTreeSet::new();
    let mut granted: BTreeSet<&str> = BTreeSet::new();
    let mut digests = BTreeSet::new();
    for request in requests {
        let program = request["program"]
            .as_str()
            .filter(|s| identifier_part(s))
            .ok_or_else(grant)?;
        let path = programs.get(program).ok_or_else(grant)?;
        started.insert(program);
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
            granted.insert(key);
        }
        if variables.len() != required.len() {
            return Err(grant());
        }
        // The plan declares every name it uses, so a review of the plan shows
        // the whole grant. A name is either a value in the plan or a child
        // variable.
        if !command_env::declares(request) {
            return Err(error(
                "KS_GRANT",
                "The plan must list the named values it uses in values",
            ));
        }
        if !command_env::digest_order(request, &mut digests) {
            return Err(error(
                "KS_GRANT",
                "A step can use a digest only after the step that gives it",
            ));
        }
        let timeout = match &request["timeout"] {
            Value::Null => STEP_SECONDS,
            value => value
                .as_u64()
                .filter(|s| (1..=MAX_STEP_SECONDS).contains(s))
                .ok_or_else(|| {
                    error(
                        "KS_VALUE_LIMIT",
                        "A step's timeout is 1 to 900 whole seconds",
                    )
                })?,
        };
        checked.push(Step {
            request,
            program,
            path,
            variables,
            timeout: Duration::from_secs(timeout),
        });
    }
    // Named values in the plan: each needs its own grant and is never put in
    // the child's environment.
    for name in &used {
        if granted.contains(name.as_str()) || !pass.contains(name.as_str()) {
            return Err(error(
                "KS_GRANT",
                &format!("Grant {name} with --pass-env, and not as both a variable and a value"),
            ));
        }
    }
    granted.extend(used.iter().map(String::as_str));
    if &granted != pass || started.len() != programs.len() {
        return Err(grant());
    }
    let mut files = command_env::Files::none();
    let mut known: BTreeMap<String, String> = digests
        .into_iter()
        .map(|name| (name, format!("sha256:{}", "0".repeat(64))))
        .collect();
    let expand = |step: &Step, files: &mut command_env::Files, known: &BTreeMap<_, _>| {
        command_env::expand(step.request, |name| env::var_os(name), files, known)
            .map_err(|code| match code {
                "KS_ENV_MISSING" => missing(),
                _ => grant(),
            })
            .and_then(|(args, input)| {
                // The limits that starting it applies, known before an earlier
                // step runs.
                if args.len() > process::MAX_ARGS
                    || args.iter().map(String::len).sum::<usize>() > process::MAX_ARG_BYTES
                    || input.len() > crate::values::MAX_BYTES
                {
                    return Err(error(
                        "KS_VALUE_LIMIT",
                        "The command's arguments or input are too long",
                    ));
                }
                if args.iter().any(|arg| arg.contains('\0')) {
                    return Err(grant());
                }
                Ok((args, input))
            })
    };
    for step in &checked {
        expand(step, &mut files, &known)?;
        command_env::required_paths(step.request, |name| env::var_os(name)).map_err(|code| {
            match code {
                "KS_ENV_MISSING" => missing(),
                _ => grant(),
            }
        })?;
    }
    // The programs of `steps(deploy:)` have grants of their own, and each one
    // runs before anything of the plan does.
    let mut given = BTreeMap::new();
    for executable in granted_steps {
        let path = process::grant(executable).map_err(|_| grant())?;
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_suffix(env::consts::EXE_SUFFIX))
            .ok_or_else(grant)?
            .to_owned();
        if given.insert(name, path).is_some() {
            return Err(grant());
        }
    }
    let wanted: BTreeSet<&str> = first.iter().map(|words| words[0].as_str()).collect();
    if wanted != given.keys().map(String::as_str).collect() {
        return Err(error(
            "KS_GRANT",
            "Grant each program of steps(deploy:) with --step-exec, and no other",
        ));
    }
    for words in first {
        // The secrets of the plan lie ready, and another command clears old folders.
        files.touch();
        let name = &words[0];
        let args = stdio::from_json(json!(words[1..])).map_err(|_| grant())?;
        let until = Instant::now() + Duration::from_secs(STEP_SECONDS);
        // In the project's folder, where the command was typed.
        let here = env::current_dir().map_err(|_| denied())?;
        let result =
            process::invoke_in(&here, &given[name], &args, until, None, BTreeMap::new())
                .map_err(|code| error(code, &format!("{name} failed before the deployment")))?;
        let result =
            stdio::to_json(&result).map_err(|code| error(&code, "Invalid command result"))?;
        if result["code"] != 0 {
            return Err(error(
                "KS_COMMAND_EXIT",
                &format!(
                    "{name} exited with status {}, so nothing was deployed",
                    result["code"]
                ),
            ));
        }
    }
    let mut report = Vec::new();
    let total = checked.len();
    for (index, step) in checked.into_iter().enumerate() {
        let at = |text: String| {
            if staged {
                format!("Step {} of {total}: {text}", index + 1)
            } else {
                text
            }
        };
        files.touch();
        let (args, input) = expand(&step, &mut files, &known)?;
        // Just before the program, as an earlier step can make the file.
        command_env::required_files(step.request, |name| env::var_os(name)).map_err(|code| {
            match code {
                "KS_ENV_MISSING" => missing(),
                "KS_IO" => error(
                    code,
                    &at("A file the plan requires is missing, empty or not a regular file".into()),
                ),
                _ => grant(),
            }
        })?;
        let args = stdio::from_json(json!(args)).map_err(|_| grant())?;
        let result = process::invoke(
            step.path,
            &args,
            Instant::now() + step.timeout,
            Some(input),
            step.variables,
        )
        .map_err(|code| error(code, &at("Command process failed".into())))?;
        let result =
            stdio::to_json(&result).map_err(|code| error(&code, "Invalid command result"))?;
        let program = step.program;
        // Never echo process streams, which may contain credentials.
        if result["code"] != 0 {
            return Err(error(
                "KS_COMMAND_EXIT",
                &at(format!("{program} exited with status {}", result["code"])),
            ));
        }
        if let Some(name) = step.request["digest"].as_str() {
            let digest = result["output"]
                .as_str()
                .and_then(command_env::digest_of)
                .ok_or_else(|| {
                    error(
                        "KS_COMMAND_EXIT",
                        &at(format!(
                            "{program} did not print exactly one SHA-256 digest"
                        )),
                    )
                })?;
            known.insert(name.to_owned(), digest.to_owned());
        }
        report.push(json!({"program":program,"code":0}));
    }
    if staged {
        return Ok(json!({"code":0,"steps":report}));
    }
    Ok(report.swap_remove(0))
}

fn providers(app: &Package, omit: &Labels, command: &str) -> Result<BTreeMap<String, Value>> {
    let root = &app.root;
    let mut selected = BTreeMap::new();
    let mut budget = MAX_BYTES;
    let asked = || {
        app.dependencies.iter().filter(|(name, dep)| {
            dep.labels.is_disjoint(omit) && (!command.contains('/') || command == *name)
        })
    };
    let names: Vec<&str> = asked().map(|(name, _)| name.as_str()).collect();
    let mut held = app.line_manifests(&names)?;
    for (name, dep) in asked() {
        let checked = held.remove(name.as_str());
        // One of the store is installed, as one with a pin in a folder is.
        let installed = dep.pin.is_some() || checked.is_some();
        let manifest = match checked {
            Some(manifest) => manifest,
            None => {
                // One from GitHub adds no command. It has no pin either, so it
                // would pass for the project's own folder below.
                let Some(path) = dep.path.as_ref().filter(|_| dep.published.is_none()) else {
                    continue;
                };
                read(
                    &resolve_path(app, root, path, true)?.join(MANIFEST),
                    &mut budget,
                )?
            }
        };
        let changed = |pin: &Value| digest(&manifest) != pin["manifestSha256"];
        if dep.pin.as_ref().is_some_and(changed) {
            return Err(error(
                "KS_LOCK_DRIFT",
                "Review the installed command manifest",
            ));
        }
        let data: Value = serde_json::from_str(&manifest).map_err(|_| manifest_error())?;
        // A library in the project's own folder has no pin. Its programs run
        // like the project itself, and its other commands need installing.
        let program = |spec: &Value| spec["program"].is_string();
        if !installed
            && !data["commands"].as_object().is_some_and(|all| {
                all.iter()
                    .any(|(name, spec)| name == command && program(spec))
            })
        {
            continue;
        }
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
    let bare = args.first().is_some_and(|s| s.ends_with(".kscript"));
    let result = prepare(args, named, lifecycle)?;
    // `kscript FILE` prints what the script prints, `kscript run FILE` a result.
    if bare && result.is_none() && args[0] == "run" {
        args.remove(0);
    }
    Ok(result)
}

/// The project whose launch setups `kscript run` knows, and who reads them.
#[cfg(feature = "host")]
#[allow(clippy::type_complexity)]
fn launches(root: PathBuf) -> Result<Option<(Rc<Package>, Labels, BTreeMap<String, Value>)>> {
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
    Ok(Some((app, omit, specs)))
}

/// The launch setups of a project as `kscript run --list` has them, for the
/// commands that start nothing from them, and the one that runs without a name.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn launch_setups(root: &Path) -> Result<(Value, Option<String>)> {
    let Some((app, omit, specs)) = launches(root.to_owned())? else {
        return Ok((Value::Null, None));
    };
    let registry = registry::Registry::discover(&app, &omit, &specs)?;
    let first = match registry.dotenv_target() {
        Ok(None) => registry.select(None, "--env").ok().map(|(n, _)| n.into()),
        here => here.ok().flatten(),
    };
    // Nobody lands in production by leaving out a name.
    let first = first.filter(|name: &String| !environment::guarded(name));
    Ok((registry.list("run"), first))
}

/// The `config({..})` of the launch setup that a command runs in, for one that
/// `launch` does not start: `worker`, `queue` and `schedule`. The environment is
/// chosen as a run chooses it.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn launch_config(root: &Path, args: &[String]) -> Result<Option<Value>> {
    if let Some(known) = environment::decided_config(root) {
        return Ok(known);
    }
    let Some((app, omit, specs)) = launches(root.to_owned())? else {
        return Ok(None);
    };
    let mut options = args.iter().take_while(|word| *word != "--");
    let flag = options.find(|word| *word == "--env").and(options.next());
    let mut selected = flag.cloned().or_else(|| env::var("KSCRIPT_ENV").ok());
    if selected.as_deref() == Some("none") {
        return Ok(None);
    }
    let registry = registry::Registry::discover(&app, &omit, &specs)?;
    if selected.is_none() {
        let (mut base, broken) = environment::lines(&app.root, ".env", &BTreeMap::new())?;
        selected = environment::noted(&mut base, &broken)?;
    }
    if selected.is_none() {
        selected = registry.dotenv_target()?;
    }
    if let Some(name) = &selected
        && !registry.targets.contains_key(name)
    {
        return Ok(None);
    }
    let Ok((name, target)) = registry.select(selected.as_deref(), "--env") else {
        return Ok(None);
    };
    if selected.is_none() && environment::guarded(name) || target.provider != "kscript/run" {
        return Ok(None);
    }
    registry.verify("deploy", false, true)?;
    let setup = registry.evaluate(name, target, false)?;
    Ok(setup.get("overrides").cloned())
}

/// The words of `run(args:)`, none when the setup has none.
#[cfg(feature = "host")]
fn entry_words(given: &Value) -> Option<Vec<String>> {
    match given {
        Value::Null => Some(Vec::new()),
        given => given
            .as_array()?
            .iter()
            .map(|word| word.as_str().map(str::to_owned))
            .collect(),
    }
}

#[cfg(feature = "host")]
fn prepare(
    args: &mut Vec<String>,
    named: &mut bool,
    lifecycle: &mut Option<Lifecycle>,
) -> Result<Option<Value>> {
    let first = args.first().map_or("", String::as_str);
    let shorthand = first.ends_with(".kscript") && !first.starts_with('-');
    if (!shorthand && !matches!(first, "" | "run" | "serve" | "build" | "env" | "--env"))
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
            // `kscript build worker` is the main program too.
            .filter(|s| (first, *s) != ("build", "worker"))
    };
    let root = env::current_dir().map_err(|_| denied())?;
    if let Some(file) = explicit {
        let path = Path::new(file);
        let nested = path
            .parent()
            .is_some_and(|p| !p.as_os_str().is_empty() && p != Path::new("."));
        // A script in a folder has the environments of its project.
        let ours = || {
            let root = root.canonicalize().ok()?;
            in_project(&root, path).ok()
        };
        if !file.ends_with(".kscript") || nested && ours() != Some(true) {
            return Ok(None);
        }
    }
    let Some((app, omit, specs)) = launches(root)? else {
        return Ok(None);
    };
    if shorthand || matches!(first, "" | "--env") {
        args.insert(0, "run".into());
    }
    if args.iter().filter(|s| *s == "--env").count() > 1 {
        return Err(crate::usage());
    }
    let before = args.clone();
    let mut reason = "flag";
    let requested = if let Some(pos) = args.iter().position(|s| s == "--env") {
        let name = args.get(pos + 1).ok_or_else(crate::usage)?.clone();
        args.drain(pos..pos + 2);
        Some(name)
    } else {
        reason = "variable";
        env::var("KSCRIPT_ENV").ok()
    };
    let one_off = args.get(1).is_some_and(|s| !s.starts_with('-'));
    *named = true;
    if requested.as_deref() == Some("none") {
        // No later step may pick one from the files that are here.
        environment::decided(&app.root, environment::Chosen::none());
        return Ok(None);
    }
    let registry = registry::Registry::discover(&app, &omit, &specs)?;
    environment::setups(registry.list("run"));
    if args == &["run", "--list"] {
        return Ok(Some(registry.list("run")));
    }
    let mut selected = requested;
    let (mut base, broken) = environment::lines(&app.root, ".env", &BTreeMap::new())?;
    if selected.is_none() {
        reason = "dotenv";
        selected = environment::noted(&mut base, &broken)?;
    }
    if selected.is_none() {
        reason = "file";
        selected = registry.dotenv_target()?;
    }
    // A name of kscript.json that has no launch setup of its own.
    if let Some(name) = &selected
        && !registry.targets.contains_key(name)
        && environment::plain(app.manifest.as_deref(), name, reason)
    {
        return Ok(None);
    }
    // The profiles of the CLI choose the packages of any script.
    if one_off
        && let Some(name) = &selected
        && !registry.targets.contains_key(name)
        && environment::profile(name)
    {
        *args = before;
        *named = false;
        return Ok(None);
    }
    let (name, target) = registry.select(selected.as_deref(), "--env")?;
    let preview = args == &["run", "--plan"];
    if selected.is_none() {
        reason = registry.reason(target);
        // Nobody lands in production by leaving out a name.
        if environment::guarded(name) {
            if preview || registry.targets.len() > 1 {
                let names: Vec<_> = registry.targets.keys().cloned().collect();
                return Err(environment::undecided(&names));
            }
            return Ok(None);
        }
    }
    // A build is for another machine: only a named environment goes into it.
    let baked = args[0] != "build" || matches!(reason, "flag" | "variable");
    if target.provider != "kscript/run" {
        return Err(error("KS_COMMAND_TARGET", "Select a named run environment"));
    }
    let shown = preview || args[0] == "env";
    registry.verify("deploy", false, !shown)?;
    let setup = registry.evaluate(name, target, false)?;
    let invalid = || error("KS_ENVIRONMENT", "Invalid launch setup");
    let entry = setup["entry"].as_str().ok_or_else(invalid)?;
    // `run(args:)` is what the entry gets where nobody names a file and types its words.
    let unnamed = args.get(1).is_none_or(|s| s.starts_with('-'));
    if unnamed && matches!(args[0].as_str(), "" | "run" | "serve") {
        crate::words::give_from_setup(entry_words(&setup["args"]).ok_or_else(invalid)?);
    }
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
    let set = setup["variables"].as_object().ok_or_else(invalid)?;
    let set = set
        .iter()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())));
    let file = setup["envFile"].as_str().ok_or_else(invalid)?;
    if !file.is_empty() && (!file.starts_with(".env") || !local_path(file) || file.contains('/')) {
        return Err(invalid());
    }
    let config = setup.get("overrides").filter(|v| v.is_object());
    environment::decided(
        &app.root,
        if baked {
            environment::Chosen {
                name: Some(name.to_owned()),
                reason,
                set: set.collect(),
                config: config.cloned(),
                services: setup["providers"].as_array().is_some_and(|p| !p.is_empty()),
                file: (!file.is_empty()).then(|| file.to_owned()),
            }
        } else {
            environment::Chosen::none()
        },
    );
    if preview {
        // What the plan sets is held to the settings the application declares.
        if !entry.is_empty()
            && let Ok(graph) = load(&resolve_path(&app, &app.root, entry, false)?, false)
            && let Err(e) = compiler::compile(&graph)
            && e["code"] == "KS_SETTING"
        {
            return Err(e);
        }
        let services = setup["services"].as_object().ok_or_else(invalid)?;
        let mut keys = BTreeSet::new();
        for spec in services.values() {
            if let Some(names) = spec.get("secretFiles") {
                for v in names.as_object().ok_or_else(invalid)?.values() {
                    keys.insert(v.as_str().filter(|s| variable(s)).ok_or_else(invalid)?);
                }
            }
        }
        // Each one runs only when Docker does not have the image yet.
        let images = services.values().filter_map(|spec| spec["image"].as_str());
        let pull: Vec<_> = images.map(|image| format!("docker pull {image}")).collect();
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
        // What a service is given of the project, and what it starts instead
        // of the program of its image. `--docker` is granted on this.
        let field = |key: &str| -> serde_json::Map<String, Value> {
            let named = services.iter().filter_map(|(name, spec)| {
                let value = spec.get(key)?;
                Some((name.clone(), value.clone()))
            });
            named.collect()
        };
        for (name, spec) in services {
            super::service_files(name, spec)?;
        }
        let (copies, entrypoints) = (field("files"), field("entrypoint"));
        // Beside what goes into a service stands the image that gets it.
        let images: serde_json::Map<String, Value> = services
            .iter()
            .filter(|(name, _)| copies.contains_key(*name) || entrypoints.contains_key(*name))
            .map(|(name, spec)| (name.clone(), spec["image"].clone()))
            .collect();
        let mut plan = json!({
            "name":name,"reason":reason,"entry":entry,"kind":setup["kind"],"runtime":setup["runtime"],
            "port":setup["port"],"providers":setup["providers"],"required":keys,
            "reload":setup["reload"],"before":before,"after":after,"passEnv":pass,
            "args":setup["args"],
            "services":services.keys().collect::<Vec<_>>(),"pull":pull
        });
        let found = [
            ("copies", copies),
            ("entrypoints", entrypoints),
            ("images", images),
        ];
        for (key, found) in found {
            if !found.is_empty() {
                plan[key] = Value::Object(found);
            }
        }
        return Ok(Some(plan));
    }
    if matches!(args[0].as_str(), "build" | "env") {
        return Ok(None);
    }
    if setup["runtime"] != "host" {
        return Err(error(
            "KS_GRANT",
            "Use deploy with an explicit executable grant for container plans",
        ));
    }
    let default_file = format!(".env.{name}");
    let file = if file.is_empty() { &default_file } else { file };
    let values = environment::lines(&app.root, file, &base)?.0;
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

#[cfg(all(test, feature = "host"))]
mod tests {
    use super::*;

    // Commands are read from the manifest of a folder without loading it.
    #[test]
    fn a_package_from_github_adds_no_command() {
        let root = env::temp_dir().join(format!("kscript-provider-{}", std::process::id()));
        fs::create_dir_all(root.join("libraries/acme.slugs")).unwrap();
        let line = json!({"version":"1.0.0","commit":"a".repeat(40),"sha256":"b".repeat(64)});
        let app = json!({"schemaVersion":1,"dependencies":{"acme/slugs":line}});
        fs::write(root.join(MANIFEST), app.to_string()).unwrap();
        let library = json!({"schemaVersion":1,"name":"acme/slugs","kind":"library",
            "version":"1.0.0","commands":{"x":{"program":"run"}}});
        let folder = root.join("libraries/acme.slugs");
        fs::write(folder.join(MANIFEST), library.to_string()).unwrap();
        let app = Rc::new(Package::load(root.clone(), None, PathBuf::new()).unwrap());
        let found = providers(&app, &Labels::new(), "x");
        fs::remove_dir_all(&root).unwrap();
        assert!(found.unwrap().is_empty());
    }
}
