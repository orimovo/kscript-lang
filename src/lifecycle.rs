// Revalidate the provider's data at the effect boundary, including hand-built setups.
use super::project::command_env::Files;
use crate::json::json;
use crate::{Result, diagnostic, process, stdio, system};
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
/// The options that the setup asks for, ready to copy after reading the plan.
fn wanted(services: &[&String], secrets: &BTreeSet<&str>) -> Value {
    let mut error = grant();
    let names: Vec<_> = services.iter().map(|name| name.as_str()).collect();
    let mut help = format!(
        "It starts {} in Docker. Read kscript run --plan, then add --docker \"$(realpath \"$(command -v docker)\")\"",
        names.join(", ")
    );
    for name in secrets {
        help.push_str(&format!(" --pass-env {name}"));
    }
    error["help"] = json!(help);
    error
}
fn failed() -> Value {
    diagnostic("KS_LAUNCH", "An environment step or service failed")
}
/// `name` is the service, and never a value.
fn broke(name: &str, message: &str, help: &str) -> Value {
    let mut error = diagnostic("KS_LAUNCH", message);
    error["service"] = json!(name);
    error["help"] = json!(help.replace("{name}", name));
    error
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
/// The largest project file that a service takes a copy of, and all together.
const LARGEST_FILE: u64 = 64 * 1024;
const LARGEST_FILES: u64 = 256 * 1024;
/// The name of a file of the project: from its folder, and not hidden. Hidden
/// names hold `.env`, `.secrets` and what kscript itself keeps.
fn project_name(name: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
    name.split('/').all(|part| {
        !part.is_empty()
            && !part.starts_with('.')
            && !part.ends_with('.')
            && part.bytes().all(plain)
    })
}
/// The files that a service asks for, as where each goes and which file it is.
/// The plan and the run take the same names.
pub(crate) fn service_files(name: &str, spec: &Value) -> Result<Vec<(String, String)>> {
    let Some(given) = spec.get("files") else {
        return Ok(Vec::new());
    };
    let given = given
        .as_object()
        .filter(|m| m.len() <= 16 && label(name))
        .ok_or_else(invalid)?;
    let file = |(target, source): (&String, &Value)| {
        let target = folder(&json!(target))?.to_owned();
        // `/var/run` of an image usually is `/run`.
        let secrets = ["/run/secrets", "/var/run/secrets"];
        if secrets
            .iter()
            .any(|kept| Path::new(&target).starts_with(kept))
        {
            return Err(invalid());
        }
        let source = text(source)?;
        if !project_name(source) {
            return Err(unreadable(name));
        }
        Ok((target, source.to_owned()))
    };
    given.iter().map(file).collect()
}
fn unreadable(name: &str) -> Value {
    broke(
        name,
        "Cannot give a file of the project to a service",
        "Name a text file of at most 64 KiB inside the project, with no link or hidden name on the way to it, and no second name",
    )
}
/// Reads a file of the project, opened without following a link and checked as
/// it is open. A file with a second name, small or not, is refused too.
fn project_file(root: &Path, name: &str) -> Option<String> {
    use std::io::Read;
    let root = Some(root.to_owned());
    let file = system::open_text(&root, name, deadline()).ok()?;
    if !crate::system::single_name(&file.metadata().ok()?) {
        return None;
    }
    let mut text = String::new();
    file.take(LARGEST_FILE + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= LARGEST_FILE).then_some(text)
}
/// Where a container finds its secrets.
const SECRETS: &str = "/run/secrets/";
fn folder(v: &Value) -> Result<&str> {
    let plain = |s: &str| {
        !matches!(s, "" | "." | "..")
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    text(v).and_then(|path| {
        let parts = path.strip_prefix('/').ok_or_else(invalid)?;
        let known = path.len() <= 240 && parts.split('/').all(plain);
        known.then_some(path).ok_or_else(invalid)
    })
}
type Vars = BTreeMap<String, String>;
struct Step {
    path: PathBuf,
    args: Vec<String>,
}
struct Service {
    name: String,
    image: String,
    /// The first of its ports on this machine.
    port: Option<u16>,
    volume: Option<String>,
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
    /// The secrets, until the containers have stopped.
    files: std::sync::Arc<Files>,
    /// Runs when the services are there, before the first step.
    pub(crate) migrate: Option<crate::local_service::Migration>,
    pub(crate) reload: bool,
    /// The program is started again after it ends: with an error, or with
    /// `true` also without one. A site is left to reload.
    again: Option<bool>,
}
/// The longest wait before a program is started again, and how long one has
/// to run for the waits to begin anew.
const LONGEST_PAUSE: Duration = Duration::from_secs(30);
const SETTLED: Duration = Duration::from_secs(60);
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
                    let given = args.get(index + 1).ok_or_else(grant)?;
                    let path = process::grant(given).map_err(|_| {
                        let mut error = grant();
                        let real = Path::new(given).canonicalize().ok();
                        error["help"] = json!(match real.filter(|p| p.is_absolute()) {
                            Some(real) => format!(
                                "Give the program itself and not a link: {} {}",
                                args[index],
                                real.display()
                            ),
                            None => format!("{} takes the full path of a program", args[index]),
                        });
                        error
                    })?;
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
        let secrets: BTreeSet<&str> = specs
            .values()
            .filter_map(|spec| spec["secretFiles"].as_object())
            .flat_map(|files| files.values().filter_map(Value::as_str))
            .filter(|name| variable(name))
            .collect();
        if !specs.is_empty() && (docker.is_none() || secrets.iter().any(|s| !pass.contains(*s))) {
            return Err(wanted(&specs.keys().collect::<Vec<_>>(), &secrets));
        }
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
                        let mut error =
                            diagnostic("KS_ENV_MISSING", "Missing service or step variable");
                        error["help"] = json!(format!(
                            "Write {k}= and its value in .env. For a new password: openssl rand -hex 32"
                        ));
                        error
                    })?;
                if vars.insert(k.into(), value).is_some() {
                    return Err(invalid());
                }
            }
            Ok(vars)
        };
        let mut ports = BTreeSet::from([setup["port"].as_u64().ok_or_else(invalid)? as u16]);
        let mut services = vec![];
        let mut files = Files::none();
        let mut copied = 0;
        for (name, spec) in specs {
            let mut vars = Vars::new();
            let mut mounts = vec![];
            if let Some(given) = spec.get("secretFiles") {
                let given = given
                    .as_object()
                    .filter(|m| m.len() <= 64 && label(name))
                    .ok_or_else(invalid)?;
                let names: BTreeSet<_> = given.values().filter_map(Value::as_str).collect();
                for (secret, value) in required(&json!(names))? {
                    if value.contains(['\n', '\r']) {
                        return Err(invalid());
                    }
                    let path = files
                        .mounted(&format!("{name}.{secret}"), &value)
                        .ok()
                        .and_then(|path| path.into_os_string().into_string().ok())
                        .filter(|path| !path.contains([',', '"']))
                        .ok_or_else(|| {
                            broke(
                                name,
                                "Cannot write the secrets of a service",
                                "Check that you may write to the temporary folder, and that its path has no comma",
                            )
                        })?;
                    let source = &crate::system::without_long_prefix(&path);
                    mounts.extend([
                        "--mount".to_owned(),
                        format!("type=bind,source={source},target={SECRETS}{secret},readonly"),
                    ]);
                }
                for (key, secret) in given {
                    if !variable(key) {
                        return Err(invalid());
                    }
                    vars.insert(key.clone(), format!("{SECRETS}{}", text(secret)?));
                }
            }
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
            {
                for (index, (target, source)) in service_files(name, spec)?.into_iter().enumerate()
                {
                    let content = project_file(root, &source).ok_or_else(|| unreadable(name))?;
                    copied += content.len() as u64;
                    if copied > LARGEST_FILES {
                        return Err(broke(
                            name,
                            "The files for the services are too large",
                            "Together they take at most 256 KiB",
                        ));
                    }
                    let path = files
                        .mounted(&format!("{name}.file-{index}"), &content)
                        .ok()
                        .and_then(|path| path.into_os_string().into_string().ok())
                        .filter(|path| !path.contains([',', '"']))
                        .ok_or_else(|| {
                            broke(
                                name,
                                "Cannot copy the files of a service",
                                "Check that you may write to the temporary folder, and that its path has no comma",
                            )
                        })?;
                    let copy = &crate::system::without_long_prefix(&path);
                    mounts.extend([
                        "--mount".to_owned(),
                        format!("type=bind,source={copy},target={target},readonly"),
                    ]);
                }
            }
            services.push(Service::prepare(
                root,
                text(&setup["name"])?,
                name,
                spec,
                (vars, mounts),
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
        // A script restarts only where `restart:` says so. A service says
        // "on-failure" by itself, which starts it again on a server, so here
        // it must have been written.
        let written = setup["restartSaid"].as_bool() == Some(true);
        let again = match (setup["kind"].as_str(), setup["restart"].as_str()) {
            (Some("service" | "script"), Some("always" | "unless-stopped")) => Some(true),
            (Some("script"), Some("on-failure")) => Some(false),
            (Some("service"), Some("on-failure")) if written => Some(false),
            _ => None,
        };
        if !reload && again.is_none() && programs.is_empty() && services.is_empty() {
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
            files: files.into(),
            migrate: None,
            reload,
            again,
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
    /// Runs until the program ends for good. Ctrl+C, a limit, a right that is
    /// missing and words that do not fit end it, and so does the deadline of
    /// the whole run.
    fn kept<T>(&self, run: impl Fn() -> Result<T>) -> Result<T> {
        let Some(always) = self.again else {
            return run();
        };
        let mut pause = Duration::from_secs(1);
        loop {
            let began = Instant::now();
            let ended = run();
            let why = match &ended {
                Ok(_) if crate::runtime::exit_code() != 0 => "an error exit",
                Ok(_) if always => "no error",
                Ok(_) => return ended,
                Err(error) => match error["code"].as_str() {
                    // None of these is another the next time.
                    Some("KS_CANCELLED" | "KS_GRANT" | "KS_MEMORY" | "KS_USAGE") => return ended,
                    Some(code) if crate::runtime::stops(code) => return ended,
                    code => code.unwrap_or("an error"),
                },
            };
            let gone = || Self::stopped() || system::check_deadline().is_err();
            if gone() {
                return ended;
            }
            if began.elapsed() >= SETTLED {
                pause = Duration::from_secs(1);
            }
            crate::runtime::report(format_args!(
                "Restarting in {} s: the program ended with {why}",
                pause.as_secs()
            ));
            let next = Instant::now() + pause;
            while Instant::now() < next {
                std::thread::sleep(Duration::from_millis(50));
                if gone() {
                    return ended;
                }
            }
            pause = (pause * 2).min(LONGEST_PAUSE);
            // It starts with no `temp:` files, as a program that is run anew does.
            system::new_scratch();
        }
    }
    pub(crate) fn execute<T>(&self, run: impl Fn() -> Result<T>) -> Result<T> {
        ctrlc::set_handler(|| {
            STOP.store(true, Ordering::Relaxed);
            system::interrupt();
        })
        .map_err(|_| failed())?;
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
        let within = |seconds| Instant::now() + Duration::from_secs(seconds);
        // Another command clears folders like this one after twenty minutes.
        let files = std::sync::Arc::downgrade(&self.files);
        std::thread::spawn(move || {
            while let Some(files) = files.upgrade() {
                files.touch();
                drop(files);
                std::thread::sleep(Duration::from_secs(300));
            }
        });
        let result = (|| {
            for service in &self.services {
                if Self::stopped() {
                    return Err(failed());
                }
                let broke = |message, help: &str| broke(&service.name, message, help);
                let here = ["image", "inspect", "--format", "{{.Id}}", &service.image];
                if docker(&here.map(str::to_owned), None, deadline()).is_err() {
                    eprintln!(
                        "Downloading {}: docker pull {}",
                        service.name, service.image
                    );
                    let pull = ["pull", "--quiet", &service.image];
                    docker(&pull.map(str::to_owned), None, within(900)).map_err(|_| {
                        let help = format!(
                            "Check that Docker runs, then: docker pull {}",
                            service.image
                        );
                        broke("The image of a service is not here", &help)
                    })?;
                }
                let id = docker(&service.args, Some(service.input.clone()), deadline())
                    .ok()
                    .filter(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
                    .ok_or_else(|| {
                        let help = service.port.map_or(String::new(), |port| {
                            format!("Stop what uses 127.0.0.1:{port} now, or write external: true if that is your {{name}}")
                        });
                        broke("A service did not start", &help)
                    })?;
                ids.push(id.clone());
                let until = within(90);
                let mut probe = vec!["exec".into(), id];
                probe.extend_from_slice(&service.ready);
                while !service.ready.is_empty() && docker(&probe, None, until).is_err() {
                    if Self::stopped() {
                        return Err(failed());
                    }
                    if Instant::now() >= until {
                        let help = service.volume.as_ref().map_or(String::new(), |volume| {
                            format!("Data of another version stops {{name}} too. To start without data: docker volume rm {volume}")
                        });
                        return Err(broke("A service did not become ready", &help));
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
            if let Some(migrate) = &self.migrate {
                let ports: Vec<_> = self.services.iter().filter_map(|s| s.port).collect();
                migrate(&ports)?;
            }
            // `serve --with-worker` needs the services and tables that are here now.
            #[cfg(all(feature = "host", feature = "ide"))]
            crate::dev_run::start();
            self.steps(&self.before)?;
            let result = {
                // Its step count has no end, so it looks for the signal itself.
                let _endable = system::endable();
                match Self::stopped() {
                    true => Err(failed()),
                    false => self.kept(run),
                }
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
        (vars, mounts): (Vars, Vec<String>),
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
                        | "secretFiles"
                        | "user"
                        | "temp"
                        | "command"
                        | "ready"
                        | "data"
                        | "memory"
                        | "readOnly"
                        | "files"
                        | "entrypoint"
                )
            })
        {
            return Err(invalid());
        }
        let mut args: Vec<String> = ["run", "--rm", "--detach", "--pull", "never"]
            .map(str::to_owned)
            .into();
        let mut first = None;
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
                first = first.or(Some(port(host)?));
                args.extend(["--publish".into(), format!("127.0.0.1:{pair}")]);
            }
        }
        let mut volume = None;
        if let Some(data) = spec.get("data") {
            let data = folder(data)?;
            let hash = Sha256::digest(format!("{}\0{env}\0{name}", root.display()));
            let made = format!("kscript-{hash:x}");
            args.extend(["--volume".into(), format!("{made}:{data}")]);
            volume = Some(made);
        }
        if let Some(user) = spec.get("user") {
            let user = text(user)?;
            let id = |s: &str| (1..=6).contains(&s.len()) && s.parse::<u32>().is_ok_and(|n| n > 0);
            if !user.split_once(':').is_some_and(|(u, g)| id(u) && id(g)) {
                return Err(invalid());
            }
            // Who is not root has no use for the rights of root either.
            args.extend(["--user", user, "--cap-drop", "ALL", "--security-opt"].map(str::to_owned));
            args.push("no-new-privileges:true".into());
        }
        if let Some(items) = spec.get("temp") {
            for item in list(items, 16)? {
                args.extend(["--tmpfs".into(), folder(item)?.to_owned()]);
            }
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
        args.extend(mounts);
        // Docker takes one word for the program to start. The rest of the
        // entrypoint goes before the command.
        let mut after = Vec::new();
        if let Some(entry) = spec.get("entrypoint") {
            after = words(entry)?;
            args.extend(["--entrypoint".into(), after.remove(0)]);
        }
        args.push(image.into());
        args.extend(after);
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
        Ok(Self {
            name: name.to_owned(),
            image: image.to_owned(),
            port: first,
            volume,
            args,
            input,
            ready,
        })
    }
}
