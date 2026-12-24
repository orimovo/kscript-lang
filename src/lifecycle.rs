// Revalidate the provider's data at the effect boundary, including hand-built setups.
use crate::json::json;
use crate::{Result, diagnostic, process, stdio};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

static STOP: AtomicBool = AtomicBool::new(false);
fn invalid() -> Value {
    diagnostic("KS_ENVIRONMENT", "Invalid launch step or service")
}
fn grant() -> Value {
    diagnostic(
        "KS_GRANT",
        "Review the setup and grant each --step-exec, --docker and --pass-env explicitly",
    )
}
fn failed() -> Value {
    diagnostic("KS_LAUNCH", "An environment step or service failed")
}
fn list(v: &Value, max: usize) -> Result<&[Value]> {
    v.as_array()
        .filter(|a| a.len() <= max)
        .map(Vec::as_slice)
        .ok_or_else(invalid)
}
fn text(v: &Value) -> Result<&str> {
    v.as_str()
        .filter(|s| s.len() <= 4096 && !s.contains('\0'))
        .ok_or_else(invalid)
}
fn words(v: &Value) -> Result<Vec<String>> {
    let args: Vec<_> = list(v, 128)?
        .iter()
        .map(|s| text(s).map(str::to_owned))
        .collect::<Result<_>>()?;
    if args
        .first()
        .is_none_or(|s| s.trim().is_empty() || s.starts_with('-'))
    {
        return Err(invalid());
    }
    Ok(args)
}
fn variable(k: &str) -> bool {
    !k.is_empty()
        && k.len() <= 128
        && k != "KSCRIPT_ENV"
        && !k.as_bytes()[0].is_ascii_digit()
        && k.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}
fn label(k: &str) -> bool {
    !k.is_empty()
        && k.len() <= 63
        && !k.starts_with('-')
        && !k.ends_with('-')
        && k.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
fn pinned(image: &str) -> bool {
    let Some((path, digest)) = image.split_once("@sha256:") else {
        return false;
    };
    let Some((domain, repo)) = path.split_once('/') else {
        return false;
    };
    path.len() <= 255
        && domain.contains('.')
        && domain.split('.').all(label)
        && repo.split('/').all(label)
        && digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn bound(argv: &[String]) -> Result<()> {
    if argv.len() > 64 || argv.iter().map(String::len).sum::<usize>() > 16384 {
        return Err(invalid());
    }
    Ok(())
}
type Vars = BTreeMap<String, String>;
struct Step {
    path: PathBuf,
    args: Vec<String>,
}
struct Service {
    args: Vec<String>,
    input: String,
    ready: Vec<String>,
}
pub(crate) struct Lifecycle {
    root: PathBuf,
    before: Vec<Step>,
    after: Vec<Step>,
    variables: Vars,
    docker: Option<PathBuf>,
    services: Vec<Service>,
    pub(crate) reload: bool,
}
fn call(
    path: &Path,
    dir: &Path,
    args: &[String],
    input: Option<String>,
    vars: &Vars,
    deadline: Instant,
) -> Result<String> {
    let argv = stdio::from_json(json!(args)).map_err(|_| invalid())?;
    let env = vars.iter().map(|(k, v)| (k.as_str(), v.into())).collect();
    let val = process::invoke_in(dir, path, &argv, deadline, input, env)
        .map_err(|code| diagnostic(code, "Environment process failed"))?;
    let result = stdio::to_json(&val).map_err(|_| failed())?;
    if result["code"] != 0 {
        return Err(failed());
    }
    Ok(result["output"]
        .as_str()
        .ok_or_else(failed)?
        .trim()
        .to_owned())
}
fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(30)
}
impl Lifecycle {
    pub(crate) fn prepare(
        args: &mut Vec<String>,
        root: &Path,
        setup: &Value,
        resolve: impl Fn(&str) -> Option<String>,
    ) -> Result<Option<Self>> {
        let mut programs = BTreeMap::new();
        let mut pass = BTreeSet::new();
        let mut docker = None;
        let mut index = 1;
        while index < args.len() {
            match args[index].as_str() {
                "--step-exec" | "--docker" => {
                    let path = process::grant(args.get(index + 1).ok_or_else(grant)?)
                        .map_err(|_| grant())?;
                    let name = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .and_then(|s| s.strip_suffix(std::env::consts::EXE_SUFFIX))
                        .ok_or_else(grant)?
                        .to_owned();
                    if args[index] == "--docker" {
                        if name != "docker" || docker.replace(path).is_some() {
                            return Err(grant());
                        }
                    } else if programs.insert(name, path).is_some() {
                        return Err(grant());
                    }
                }
                "--pass-env" => {
                    if !pass.insert(args.get(index + 1).ok_or_else(grant)?.clone()) {
                        return Err(grant());
                    }
                }
                _ => {
                    index += 1;
                    continue;
                }
            }
            args.drain(index..index + 2);
        }
        let mut used = BTreeSet::new();
        let mut steps = |key: &str| -> Result<Vec<Step>> {
            list(&setup[key], 64)?
                .iter()
                .map(|v| {
                    let mut argv: Vec<String> = if v.is_string() {
                        text(v)?.split_whitespace().map(str::to_owned).collect()
                    } else {
                        words(v)?
                    };
                    let name = argv.first().ok_or_else(invalid)?;
                    let path = programs.get(name).ok_or_else(grant)?.clone();
                    used.insert(argv.remove(0));
                    bound(&argv)?;
                    Ok(Step { path, args: argv })
                })
                .collect()
        };
        let before = steps("before")?;
        let after = steps("after")?;
        let specs = setup["services"]
            .as_object()
            .filter(|m| m.len() <= 32)
            .ok_or_else(invalid)?;
        if used.len() != programs.len() || docker.is_some() == specs.is_empty() {
            return Err(grant());
        }
        let mut consumed = BTreeSet::new();
        let mut required = |v: &Value| -> Result<Vars> {
            let mut vars = Vars::new();
            for item in list(v, 64)? {
                let k = text(item)?;
                if !variable(k) || !pass.contains(k) {
                    return Err(grant());
                }
                consumed.insert(k.to_owned());
                let value = resolve(k)
                    .filter(|s| !s.is_empty() && !s.contains('\0'))
                    .ok_or_else(|| {
                        diagnostic("KS_ENV_MISSING", "Missing service or step variable")
                    })?;
                if vars.insert(k.into(), value).is_some() {
                    return Err(invalid());
                }
            }
            Ok(vars)
        };
        let mut ports = BTreeSet::from([setup["port"].as_u64().ok_or_else(invalid)? as u16]);
        let mut services = vec![];
        for (name, spec) in specs {
            let mut vars = if let Some(keys) = spec.get("required") {
                required(keys)?
            } else {
                Vars::new()
            };
            if let Some(values) = spec.get("variables") {
                for (key, val) in values
                    .as_object()
                    .filter(|m| m.len() <= 64)
                    .ok_or_else(invalid)?
                {
                    if !variable(key) || vars.insert(key.clone(), text(val)?.into()).is_some() {
                        return Err(invalid());
                    }
                }
            }
            services.push(Service::prepare(
                root,
                text(&setup["name"])?,
                name,
                spec,
                vars,
                &mut ports,
            )?);
        }
        let mut variables = Vars::new();
        if !programs.is_empty() {
            variables = required(&setup["required"])?;
            for (key, value) in setup["variables"].as_object().ok_or_else(invalid)? {
                if !pass.contains(key) {
                    return Err(grant());
                }
                consumed.insert(key.clone());
                variables.insert(key.clone(), text(value)?.into());
            }
        }
        if consumed != pass {
            return Err(grant());
        }
        let reload = setup["reload"].as_bool().ok_or_else(invalid)?;
        if reload && setup["kind"] != "site" {
            return Err(invalid());
        }
        if !reload && programs.is_empty() && services.is_empty() {
            return Ok(None);
        }
        if args.iter().any(|s| s == "--serve") || (args[0] == "serve" && setup["kind"] != "site") {
            return Err(invalid());
        }
        Ok(Some(Self {
            root: root.into(),
            before,
            after,
            variables,
            docker,
            services,
            reload,
        }))
    }
    fn steps(&self, steps: &[Step]) -> Result<()> {
        for step in steps {
            call(
                &step.path,
                &self.root,
                &step.args,
                None,
                &self.variables,
                deadline(),
            )?;
        }
        Ok(())
    }
    pub(crate) fn stopped() -> bool {
        STOP.load(Ordering::Relaxed)
    }
    pub(crate) fn execute<T>(&self, run: impl FnOnce() -> Result<T>) -> Result<T> {
        ctrlc::set_handler(|| STOP.store(true, Ordering::Relaxed)).map_err(|_| failed())?;
        crate::asking::until(Self::stopped);
        let mut ids = vec![];
        let docker = |args: &[String], input: Option<String>, until| {
            let path = self.docker.as_ref().ok_or_else(grant)?;
            call(
                path,
                path.parent().ok_or_else(grant)?,
                args,
                input,
                &Vars::new(),
                until,
            )
        };
        let result = (|| {
            for service in &self.services {
                if Self::stopped() {
                    return Err(failed());
                }
                let id = docker(&service.args, Some(service.input.clone()), deadline())?;
                if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(failed());
                }
                ids.push(id.clone());
                let until = deadline();
                let mut probe = vec!["exec".into(), id];
                probe.extend_from_slice(&service.ready);
                while !service.ready.is_empty() && docker(&probe, None, until).is_err() {
                    if Self::stopped() || Instant::now() >= until {
                        return Err(failed());
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
            self.steps(&self.before)?;
            let result = if Self::stopped() {
                Err(failed())
            } else {
                run()
            };
            let cleanup = self.steps(&self.after);
            result.and_then(|v| cleanup.map(|_| v))
        })();
        let mut stopped = Ok(());
        for id in ids.into_iter().rev() {
            if let Err(e) = docker(&["stop".into(), id], None, deadline()) {
                stopped = Err(e)
            }
        }
        result.and_then(|v| stopped.map(|_| v))
    }
}
impl Service {
    fn prepare(
        root: &Path,
        env: &str,
        name: &str,
        spec: &Value,
        vars: Vars,
        ports: &mut BTreeSet<u16>,
    ) -> Result<Self> {
        use sha2::{Digest, Sha256};
        let image = text(&spec["image"])?;
        if !label(name)
            || name == "worker"
            || !pinned(image)
            || spec.as_object().ok_or_else(invalid)?.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "image"
                        | "ports"
                        | "variables"
                        | "required"
                        | "command"
                        | "ready"
                        | "data"
                        | "memory"
                        | "readOnly"
                )
            })
        {
            return Err(invalid());
        }
        let mut args = vec!["run".into(), "--rm".into(), "--detach".into()];
        if let Some(items) = spec.get("ports") {
            for item in list(items, 32)? {
                let pair = text(item)?;
                let (host, container) = pair.split_once(':').ok_or_else(invalid)?;
                let port = |s: &str| {
                    s.parse::<u16>()
                        .ok()
                        .filter(|n| *n != 0 && n.to_string() == s)
                        .ok_or_else(invalid)
                };
                port(container)?;
                if !ports.insert(port(host)?) {
                    return Err(invalid());
                }
                args.extend(["--publish".into(), format!("127.0.0.1:{pair}")]);
            }
        }
        if let Some(data) = spec.get("data") {
            let data = text(data)?;
            if data.len() > 240
                || !data.starts_with('/')
                || data[1..].split('/').any(|s| {
                    matches!(s, "" | "." | "..")
                        || !s
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                })
            {
                return Err(invalid());
            }
            let hash = Sha256::digest(format!("{}\0{env}\0{name}", root.display()));
            args.extend(["--volume".into(), format!("kscript-{hash:x}:{data}")]);
        }
        if let Some(memory) = spec.get("memory") {
            let m = text(memory)?;
            if !(2..=10).contains(&m.len())
                || !m.ends_with(['k', 'm', 'g'])
                || m.starts_with('0')
                || !m[..m.len() - 1].bytes().all(|b| b.is_ascii_digit())
            {
                return Err(invalid());
            }
            args.extend(["--memory".into(), m.into()]);
        }
        if let Some(flag) = spec.get("readOnly")
            && flag.as_bool().ok_or_else(invalid)?
        {
            args.push("--read-only".into())
        }
        // Feed container variables through stdin, keeping them out of argv and
        // the Docker client's environment (including DOCKER_HOST and loader flags).
        let mut input = String::new();
        for (k, val) in vars {
            if val.contains(['\n', '\r', '\0']) {
                return Err(invalid());
            }
            input.push_str(&format!("{k}={val}\n"));
        }
        if !input.is_empty() {
            args.extend(["--env-file".into(), "/dev/stdin".into()])
        }
        args.push(image.into());
        if let Some(command) = spec.get("command") {
            args.extend(words(command)?)
        }
        bound(&args)?;
        let ready = spec
            .get("ready")
            .map(words)
            .transpose()?
            .unwrap_or_default();
        if ready.len() > 62 || ready.iter().map(String::len).sum::<usize>() > 16316 {
            return Err(invalid());
        }
        Ok(Self { args, input, ready })
    }
}
