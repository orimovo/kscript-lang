//! `kscript make docker` and `kscript make deploy`: one environments file. It
//! holds the names of settings and never a value. Nothing here connects.
use super::app::Server;
use super::plan::Plan;
use super::words::{Words, attended, bad_word, refused};
use super::*;

pub(super) const TARGETS: [&str; 4] = ["server", "fly", "kubernetes", "systemd"];
pub(super) const MIGRATE: &str = "database/migrate.kscript";
const IGNORED: &str = "# What an image never needs, and what nobody should send to a build.\n**/.env*\n**/.secrets\n**/.git\n**/.kscript\n";
pub(super) const LOCAL: &str = "environments/local.kscript";
/// The folder with a file for each secret of a container.
const SECRETS: &str = ".secrets";
#[cfg(all(test, unix))]
pub(super) const SECRET: &str = ".secrets/DATABASE_PASSWORD";
/// Shown where only you know the digest. A build and a pull stop at it.
const NONE: &str = "0000000000000000000000000000000000000000000000000000000000000000";
/// A library, the store that it needs, and how it is kept in the image.
const STORES: [(&str, &str); 4] = [
    ("kscript/auth", "identity"),
    ("kscript/database", "database"),
    ("kscript/queue", "jobs"),
    ("kscript/shared", "shared"),
];

macro_rules! template {
    ($name:literal) => {
        include_str!(concat!("../starters/deploy/", $name))
    };
}

/// What a deployment has to know of a project.
struct Facts {
    slug: String,
    entry: String,
    port: u64,
    stores: Vec<&'static str>,
    /// The database server that `.env.example` names.
    database: Option<Server>,
    migrations: bool,
    health: Option<String>,
    /// Files that let everybody change the data.
    open: Vec<String>,
    /// Route files that let everybody signed in change it.
    shared: Vec<String>,
    /// `redis` or `valkey` beside the application, for jobs and shared values.
    cache: Option<&'static str>,
    /// RustFS beside the application, for files.
    storage: bool,
    /// The project has sign-in.
    accounts: bool,
}

fn text(root: &Path, file: &str) -> String {
    let path = root.join(file);
    let regular = modules::regular(&path).is_ok_and(|m| m.is_file() && m.len() < 1 << 20);
    let text = regular.then(|| fs::read_to_string(path).ok()).flatten();
    match file {
        "kscript.json" => crate::jsonc::plain(text.unwrap_or_default()),
        _ => text.unwrap_or_default(),
    }
}

/// Whether Git leaves the secrets of the project alone.
fn ignored(root: &Path) -> bool {
    let text = text(root, ".gitignore");
    // Git goes by the last line that fits, and `!` takes a folder back in.
    let last = text
        .lines()
        .map(|line| line.trim().trim_matches('/'))
        .rfind(|line| line.trim_start_matches(['!', '/']) == SECRETS);
    last == Some(SECRETS)
}

/// Makes the password of the database in Docker, once: one that is there fits
/// the data that was made with it. The folder keeps other people out, and the
/// database reads the file as a user of its own. The result has the file in
/// its list, or says what to do.
#[cfg(all(test, unix))]
pub(super) fn secret(root: &Path, result: &mut Value) {
    make_secret(root, SECRET, result);
}

/// One file for each password that the database starts with.
pub(super) fn secrets(root: &Path, server: Server, result: &mut Value) {
    for name in server.passwords() {
        make_secret(root, &format!(".secrets/{name}"), result);
    }
}

fn make_secret(root: &Path, name: &str, result: &mut Value) {
    let path = root.join(name);
    if path.symlink_metadata().is_ok() {
        return;
    }
    let dry = result["dryRun"] == true;
    let (list, entry) = if ignored(root) && (dry || written(root, &path).is_some()) {
        ("files", name.to_owned())
    } else {
        (
            "notes",
            format!(
                "Add .secrets/ to .gitignore and make the password: mkdir -p .secrets; chmod 700 .secrets; openssl rand -hex 32 > {name}; chmod 444 {name}"
            ),
        )
    };
    if let Some(list) = result[list].as_array_mut() {
        list.push(json!(entry));
    }
}

fn written(root: &Path, path: &Path) -> Option<()> {
    let password = app::password()?;
    let folder = root.join(SECRETS);
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut dir = fs::DirBuilder::new();
    let mut file = fs::OpenOptions::new();
    file.write(true).create_new(true);
    #[cfg(unix)]
    {
        std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
        std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o444);
    }
    if folder.symlink_metadata().is_err() {
        dir.create(&folder).ok()?;
    }
    let meta = modules::regular(&folder).ok()?;
    // Everybody may read the file, so a folder of the project has to be closed.
    #[cfg(unix)]
    let closed = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o077 == 0;
    #[cfg(not(unix))]
    let closed = true;
    if !meta.is_dir() || !closed {
        return None;
    }
    let mut file = file.open(path).ok()?;
    // The mode above passes through the umask of the shell.
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o444))
        .ok()?;
    file.write_all(password.as_bytes()).ok()
}

/// Whether the `.dockerignore` of the project may let settings into a build.
fn sends_settings(root: &Path) -> bool {
    let text = text(root, ".dockerignore");
    let lines: Vec<_> = text.lines().map(str::trim).collect();
    let all =
        ["**/.env*", "**/.secrets", "**/.git", "**/.kscript"].map(|word| lines.contains(&word));
    all.contains(&false)
}

/// A source without comments and spaces, to look for words in. A text that
/// holds two slashes only makes a line shorter.
fn dense(text: &str) -> String {
    let mut rest = text;
    let mut whole = String::new();
    while let Some((before, after)) = rest.split_once("/*") {
        whole.push_str(before);
        rest = after.split_once("*/").map_or("", |(_, after)| after);
    }
    whole.push_str(rest);
    let lines = whole
        .lines()
        .map(|l| l.split_once("//").map_or(l, |(l, _)| l));
    let mut text = String::new();
    for line in lines {
        // A line end parts two words as a space does.
        text.extend(line.split_whitespace().map(|word| format!("{word} ")));
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let chars: Vec<char> = text.chars().collect();
    let space = |i: usize| {
        let (Some(&a), Some(&b)) = (chars.get(i.wrapping_sub(1)), chars.get(i + 1)) else {
            return false;
        };
        word(a) && word(b)
    };
    let kept = chars.iter().enumerate();
    kept.filter(|(i, c)| **c != ' ' || space(*i))
        .map(|(_, c)| *c)
        .collect()
}

/// Whether a policy lets everybody make, change or delete a row.
fn everybody(text: &str) -> bool {
    ["fn create(", "fn update(", "fn delete("]
        .iter()
        .filter_map(|name| text.split_once(name))
        .filter_map(|(_, rest)| rest.split_once("):bool"))
        .any(|(_, body)| {
            let body = body.strip_prefix("=>").or(body.strip_prefix("{return "));
            let rest = body.and_then(|body| body.strip_prefix("true"));
            rest.is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric()))
        })
}

/// The functions of a route file that take `auth.User`, so only somebody signed
/// in reaches them, and whether each one looks at who that is.
fn signed(root: &Path, file: &str) -> Vec<(String, bool)> {
    let mut found = vec![];
    for line in text(root, file).lines() {
        let import = line.trim().strip_prefix("import \"../");
        let Some((path, alias)) = import.and_then(|rest| rest.split_once("\" as ")) else {
            continue;
        };
        if path.contains("..") {
            continue;
        }
        let source = dense(&text(root, path));
        for part in source.split("fn ").skip(1) {
            let Some((name, rest)) = part.split_once('(') else {
                continue;
            };
            let (params, body) = rest.split_once(')').unwrap_or((rest, ""));
            let Some(user) = params.split(',').find_map(|p| p.strip_suffix(":auth.User")) else {
                continue;
            };
            let user = user.trim();
            let looks = body
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .any(|word| word == user);
            found.push((format!("{}.{name}", alias.trim()), looks));
        }
    }
    found
}

/// The handlers of the routes that change something and ask no policy.
fn changing(text: &str) -> Vec<&str> {
    let changes = ["post(\"", "put(\"", "patch(\"", "delete(\""];
    let mut starts: Vec<(usize, bool)> = vec![];
    for name in changes.iter().chain(&["get(\"", "group(\""]) {
        let found = text.match_indices(name).filter(|(at, _)| {
            let before = text[..*at].chars().next_back();
            !before.is_some_and(|c| c.is_alphanumeric() || "_.>".contains(c))
        });
        starts.extend(found.map(|(at, _)| (at, changes.contains(name))));
    }
    starts.sort_unstable();
    let ends = starts.iter().skip(1).map(|(at, _)| *at).chain([text.len()]);
    let routes = starts.iter().zip(ends);
    routes
        .filter(|((at, change), end)| *change && !text[*at..*end].contains("->can("))
        .map(|((at, _), end)| {
            text[*at..end]
                .split_once(',')
                .and_then(|(_, rest)| rest.split_once(')'))
                .map_or("", |(name, _)| name)
        })
        .collect()
}

/// Whether a route that changes something asks no policy and no user.
fn unasked(text: &str, signed: &[(String, bool)]) -> bool {
    changing(text)
        .iter()
        .any(|handler| !signed.iter().any(|(name, _)| name == handler))
}

/// Whether a route lets everybody signed in change something.
fn shared(text: &str, signed: &[(String, bool)]) -> bool {
    changing(text)
        .iter()
        .any(|handler| signed.iter().any(|(name, looks)| name == handler && !looks))
}

fn sources(root: &Path, dir: &str) -> Vec<String> {
    let entries = fs::read_dir(root.join(dir)).into_iter().flatten().flatten();
    let names = entries.filter_map(|e| e.file_name().into_string().ok());
    let mut files: Vec<_> = names
        .filter(|name| name.ends_with(".kscript"))
        .map(|name| format!("{dir}/{name}"))
        .collect();
    files.sort();
    files
}

impl Facts {
    fn of(root: &Path, slug: String) -> Result<Self> {
        let main = modules::app_main(root)?.ok_or_else(|| {
            refused(
                "The project has no program to deploy",
                "Name it in kscript.json, for example \"main\": \"main.kscript\"",
            )
        })?;
        let canonical = root.canonicalize().map_err(|_| conflict())?;
        let within = main.canonicalize().map_err(|_| conflict())?;
        let within = within.strip_prefix(&canonical).map_err(|_| conflict())?;
        let parts: Vec<_> = within.iter().filter_map(|p| p.to_str()).collect();
        let manifest: Value =
            serde_json::from_str(&text(root, "kscript.json")).map_err(|_| conflict())?;
        let has = |name: &str| !manifest["dependencies"][name].is_null();
        let mut health = None;
        for (file, prefix) in [("routes/api.kscript", "/api"), ("routes/web.kscript", "")] {
            if health.is_none() && text(root, file).contains("get(\"/health\"") {
                health = Some(format!("{prefix}/health"));
            }
        }
        Ok(Self {
            slug,
            entry: parts.join("/"),
            port: manifest["http"]["port"].as_u64().unwrap_or(8000),
            stores: STORES
                .iter()
                .filter(|(name, _)| has(name))
                .filter(|(_, store)| *store != "identity" || keeps_accounts())
                .map(|(_, store)| *store)
                .collect(),
            cache: None,
            storage: false,
            accounts: has("kscript/auth"),
            database: Server::of(&text(root, ".env.example")),
            migrations: has("kscript/database"),
            health,
            open: {
                let mut open = sources(root, "policies");
                open.retain(|file| everybody(&dense(&text(root, file))));
                let mut routes = sources(root, "routes");
                routes.retain(|file| unasked(&dense(&text(root, file)), &signed(root, file)));
                [open, routes].concat()
            },
            shared: {
                let mut routes = sources(root, "routes");
                routes.retain(|file| {
                    let signed = signed(root, file);
                    let text = dense(&text(root, file));
                    !unasked(&text, &signed) && shared(&text, &signed)
                });
                routes
            },
        })
    }

    /// The stores that are files in the volume of the application.
    fn kept(&self) -> impl Iterator<Item = &&'static str> {
        let beside = self.database.map(|_| "database");
        self.stores
            .iter()
            .filter(move |store| Some(**store) != beside)
            .filter(move |store| self.cache.is_none() || **store == "database")
    }

    fn base(&self) -> String {
        self.slug.replace('-', "_")
    }

    fn fill(&self, template: &str) -> String {
        let check = |line: &dyn Fn(&str) -> String| match &self.health {
            Some(path) => line(path),
            None => String::new(),
        };
        template
            .replace("{{entry}}", &self.entry)
            .replace("{{slug}}", &self.slug)
            .replace("{{port}}", &self.port.to_string())
            .replace(
                "{{check}}",
                &check(&|path| format!("\n    check(\"{path}\")")),
            )
            .replace(
                "{{health}}",
                &check(&|path| format!(", health: \"{path}\"")),
            )
            .replace("{{none}}", NONE)
            .replace("{{beside}}", &self.beside())
    }

    /// What runs beside the application.
    fn beside(&self) -> String {
        let mut text = String::new();
        if let Some(server) = self.database {
            text.push_str(&format!(
                "\n    provide({}, database: \"{}\")",
                server.provider(),
                self.base()
            ));
        }
        if let Some(cache) = self.cache {
            text.push_str(&format!("\n    provide({cache})"));
        }
        if self.storage {
            text.push_str("\n    provide(rustFs)");
        }
        text
    }

    /// The part that every image has in common.
    fn build(&self, docker: bool, plan: &mut Plan) -> Result<String> {
        let mut services = String::new();
        if !self.stores.is_empty() {
            let (release, sum) = provider()?;
            let known = sum.is_some();
            let mut words = format!(
                "release: \"{release}\", sha256: \"{}\"",
                sum.as_deref().unwrap_or(NONE)
            );
            let kept: Vec<_> = self.kept().map(|store| format!("\"{store}\"")).collect();
            if !kept.is_empty() {
                words.push_str(&format!(", stores: [{}]", kept.join(", ")));
            }
            if let Some(cache) = self.cache
                && docker
            {
                words.push_str(&format!(",\n            redis: \"redis://{cache}:6379\""));
            }
            if let Some(server) = self.database
                && docker
            {
                let address = server.address(server.host(), &self.base());
                words.push_str(&format!(",\n            database: \"{address}\""));
            }
            services = format!(",\n        services: server.Services({words})");
            plan.notes.push(format!(
                "kscript-services is that of {release}, the newest release on this computer. The lock does not record it, so check it after kscript update"
            ));
            if !known {
                plan.notes.push(format!(
                    "Fill in the sum of kscript-services-linux-x64 in SHA256SUMS of {release}"
                ));
            }
        }
        plan.notes.push(format!(
            "Fill in the sum of kscript-linux-x64-dev.zip in https://github.com/orimovo/kscript-lang/releases/download/v{}/SHA256SUMS",
            env!("CARGO_PKG_VERSION")
        ));
        let programs = if self.migrations {
            format!("programs: {{migrate: \"{MIGRATE}\"}}, migrate: \"migrate\",")
        } else {
            String::new()
        };
        let text = self
            .fill(template!("build.txt"))
            .replace("{{version}}", env!("CARGO_PKG_VERSION"))
            .replace("{{programs}}", &programs)
            .replace("{{services}}", &services);
        Ok(text.trim_end().to_owned())
    }
}

/// Whether the server library of the catalogue keeps the accounts of sign-in.
/// An older one refuses the name of that store.
fn keeps_accounts() -> bool {
    crate::catalogue::Catalogue::load().is_ok_and(|catalogue| {
        catalogue
            .file("kscript-server/src/index.kscript")
            .is_ok_and(|source| source.contains("\"identity\", \"jobs\""))
    })
}

/// The release of `kscript-services` that belongs to the installed libraries.
fn provider() -> Result<(String, Option<String>)> {
    #[cfg(feature = "ide")]
    {
        const LINUX: &str = "kscript-services-linux-x64";
        // The release that a run takes its own from, for the system of the image.
        let choice = crate::newest::program_release(&crate::local_service::asset())?;
        if let Some(release) = choice.release {
            let Some(sum) = release.named(LINUX) else {
                return Err(crate::diagnostic(
                    "KS_LOCAL_SERVICE",
                    &format!("{} has no {LINUX}: run kscript update", release.tag()),
                ));
            };
            return Ok((release.tag().to_owned(), Some(sum.to_owned())));
        }
        let (tag, sum) = crate::catalogue::listed("kscript-services-linux-x64")?;
        if let Some(tag) = tag {
            return Ok((tag, sum));
        }
    }
    Ok(("catalog/0.0".to_owned(), None))
}

/// The environment of `kscript serve`, so that nobody has to name one as soon
/// as there are others.
pub(super) fn local(entry: &str, port: u64, database: Option<(Server, &str)>) -> String {
    let (about, beside) = match database {
        Some((server, base)) => (
            format!(
                "// {} and then the application. The password is in .env, and the data\n// stays in a volume of Docker. With a server of your own: external: true.\n",
                server.title()
            ),
            format!("\n    provide({}, database: \"{base}\")", server.provider()),
        ),
        None => Default::default(),
    };
    template!("local.kscript")
        .replace("{{about}}", &about)
        .replace("{{beside}}", &beside)
        .replace("{{entry}}", entry)
        .replace("{{port}}", &port.to_string())
}

/// A name for the block. Compose names its project after it, so it is the
/// name of the application and not one that every project has.
fn word(slug: &str) -> String {
    let word = slug.replace('-', "");
    let taken = ["ci", "dev", "local", "none", "prod", "production"].contains(&word.as_str());
    let parsed = crate::syntax::parse(&format!("let {word} = 1\n")).is_ok();
    if taken || !parsed {
        format!("{word}app")
    } else {
        word
    }
}

/// The files of one target. The caller checks and writes them.
pub(super) fn plan(
    root: &Path,
    slug: String,
    target: &str,
    cache: Option<&'static str>,
    storage: bool,
) -> Result<Plan> {
    let mut facts = Facts::of(root, slug)?;
    facts.cache = cache;
    facts.storage = storage;
    let mut plan = Plan::default();
    let docker = target == "docker";
    let built = docker || target == "server";
    if !built && (cache.is_some() || storage) {
        return Err(refused(
            "Only docker and server run services beside the application",
            "Leave out --redis, --valkey and --storage, or use --to server",
        ));
    }
    let file = format!(
        "environments/{}.kscript",
        if docker { "docker" } else { "production" }
    );
    let template = match target {
        "docker" => template!("docker.kscript"),
        "server" => template!("server.kscript"),
        "fly" => template!("fly.kscript"),
        "kubernetes" => template!("kubernetes.kscript"),
        _ => template!("systemd.kscript"),
    };
    let mut text = facts.fill(template);
    let name = if docker {
        word(&facts.slug)
    } else {
        "production".to_owned()
    };
    if built {
        let stored = facts.kept().next().is_some();
        let volume = format!("{}_data", facts.base());
        let kept = if stored {
            "volumes: {data: \"/data\"},"
        } else {
            ""
        };
        text = text
            .replace("{{word}}", &name)
            .replace("{{build}}", &facts.build(docker, &mut plan)?)
            .replace("{{kept}}", kept)
            .replace(
                "{{volumes}}",
                &if stored {
                    format!("volumes: {{{volume}: \"/data\"}}, ")
                } else {
                    String::new()
                },
            )
            .replace(
                "{{folders}}",
                if stored { ", folders: [\"/data\"]" } else { "" },
            );
        if facts.migrations && !exists(&root.join(MIGRATE))? {
            let text = template!("migrate.kscript").to_owned();
            plan.new.insert(MIGRATE.to_owned(), text);
        }
        if !exists(&root.join(".dockerignore"))? {
            plan.new
                .insert(".dockerignore".to_owned(), IGNORED.to_owned());
            plan.written.push(".dockerignore".to_owned());
        } else if sends_settings(root) {
            plan.notes.push(
                "Check that .dockerignore names **/.env*, **/.secrets, **/.git and **/.kscript"
                    .to_owned(),
            );
        }
    }
    let others = sources(root, "environments");
    if others.is_empty() && !exists(&root.join("environments.kscript"))? {
        let base = facts.base();
        let database = facts.database.map(|server| (server, base.as_str()));
        let text = local(&facts.entry, facts.port, database);
        plan.new.insert(LOCAL.to_owned(), text);
    }
    plan.new.insert(file, text);
    match target {
        "docker" => {
            plan.password = facts.database;
            plan.notes.push(
                "Set DEPLOY_ROOT to the full path of this project before you deploy".to_owned(),
            );
        }
        "server" => {
            plan.notes.push(
                "Set your registry in the file, and before you deploy: DEPLOY_HOST, DEPLOY_SSH_KEY, DEPLOY_KNOWN_HOSTS, DEPLOY_ROOT, DEPLOY_RELEASE, GHCR_USER, GHCR_TOKEN"
                    .to_owned(),
            );
            if let Some(server) = facts.database {
                plan.notes.push(format!(
                    "{} runs beside the application. The server makes its password once, in /srv/{}/.secrets",
                    server.title(),
                    facts.slug
                ));
            }
            if !facts.stores.is_empty() {
                plan.notes
                    .push("No backup is made of the volume with the data".to_owned());
            }
        }
        _ => {
            let names = match target {
                "fly" => "FLY_API_TOKEN, FLY_CONFIG_DIR",
                "kubernetes" => "KUBECONFIG",
                _ => "the key in /etc/kscript/ssh/production",
            };
            plan.notes.push(format!(
                "Set the image and the names in the file, and before you deploy: {names}"
            ));
            if !facts.stores.is_empty() {
                plan.notes.push(
                    "The database is not a part of this. The image has to bring kscript-services and its configuration"
                        .to_owned(),
                );
            }
        }
    }
    if storage {
        plan.notes.push(
            "Set RUSTFS_ACCESS_KEY and RUSTFS_SECRET_KEY before you deploy, and add privateNetwork or TLS as docs/packages.md says"
                .to_owned(),
        );
    }
    if built && facts.accounts {
        plan.notes.push(if facts.stores.contains(&"identity") {
            "Sign-in needs the address of your site. Before you deploy, add it as \"origin\" under \"http\" in kscript.json, then run kscript lib get and kscript lock".to_owned()
        } else {
            "The server library keeps no accounts yet, so sign-in does not work in the image. Update kscript and the server library"
                .to_owned()
        });
    }
    if target == "docker" && facts.accounts {
        plan.notes.push(
            "Sign-in cannot be tried in the local container, because a built program takes only an https address. Try it with kscript serve --service local, and the image with a real address"
                .to_owned(),
        );
    }
    if facts.health.is_none() {
        plan.notes
            .push("Add a route /health and check(\"/health\") to see that it runs".to_owned());
    }
    for file in &facts.open {
        plan.notes.push(format!(
            "Anyone can change the data. Write who may in {file}"
        ));
    }
    for file in &facts.shared {
        plan.notes.push(format!(
            "Everybody signed in can change the data. Check the owner for {file}"
        ));
    }
    if built && facts.migrations {
        plan.next.push(format!("kscript lock {MIGRATE}"));
    }
    plan.next.extend([
        "kscript deploy --lock".to_owned(),
        format!("kscript deploy --env {name} --plan"),
    ]);
    Ok(plan)
}

pub(super) fn run(root: &Path, kind: &str, args: &[String], human: bool) -> Result<Value> {
    let words = Words::parse(kind, args)?;
    if let Some(word) = words.name.as_ref().or(words.fields.first()) {
        return Err(bad_word(
            word,
            "This command takes no name",
            "Example: kscript make deploy --to server",
        ));
    }
    let target = match words.value("--to") {
        _ if kind == "docker" => "docker".to_owned(),
        Some(target) => app::one("--to", target, &TARGETS)?,
        None if human && attended() && !words.dry => app::pick("Deploy it to", &TARGETS)?,
        None => TARGETS[0].to_owned(),
    };
    words.one_of(&["--redis", "--valkey"])?;
    let cache = ["redis", "valkey"]
        .into_iter()
        .find(|name| words.has(&format!("--{name}")));
    let full = root.canonicalize().map_err(|_| conflict())?;
    let plan = plan(
        root,
        app::slug(&full),
        &target,
        cache,
        words.has("--storage"),
    )?;
    let password = plan.password;
    let mut result = plan.finish(root, &words, human)?;
    if let Some(server) = password {
        secrets(root, server, &mut result);
    }
    if cache.is_some() && target == "docker" {
        make_secret(root, ".secrets/REDIS_PASSWORD", &mut result);
    }
    Ok(result)
}

#[cfg(test)]
#[test]
fn each_way_to_let_everybody_change_the_data_is_seen() {
    let policy = |body: &str| {
        let text = format!(
            "policy Note(strict: true) {{\n    fn view(note: Note): bool => true\n    fn update(note: Note): bool {body}\n}}\n"
        );
        everybody(&dense(&text))
    };
    for body in [
        "=> true",
        "=>  true // later",
        "{\n        return true\n    }",
        "=>\n        true",
    ] {
        assert!(policy(body), "{body}");
    }
    for body in [
        "=> false",
        "=> note.user == user.id // => true",
        "{ return trueOwner(note) }",
    ] {
        assert!(!policy(body), "{body}");
    }
    let route = |line: &str| {
        let text = format!(
            "routes {{\n    get(\"/a\", a.index)\n    {line}\n    put(\"/b\", a.b)->can(p.A.b)\n}}\n"
        );
        unasked(&dense(&text), &[])
    };
    for line in [
        "post(\"/a\", a.store)",
        "delete(\"/a\", a.gone) // ->can(p.A.gone)",
        "patch(\n  \"/a\",\n  a.change)",
        "post(\"/a\", a.store) /* ->can(p.A.a) */",
    ] {
        assert!(route(line), "{line}");
    }
    for line in [
        "post(\"/a\", a.store)->can(p.A.create)",
        "post(\"/a\", a.store)\n        ->can(p.A.create)",
        "// post(\"/a\", a.store)",
        "get(\"/c\", a.c)",
    ] {
        assert!(!route(line), "{line}");
    }
}

#[cfg(all(test, unix))]
#[test]
fn a_password_of_the_database_is_closed_in_or_not_made() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let root = std::env::temp_dir().join(format!("ks-password-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let folder = root.join(SECRETS);
    let made = |ignore: &str, folder_mode: Option<u32>| {
        fs::write(root.join(".gitignore"), ignore).unwrap();
        if let Some(mode) = folder_mode {
            fs::create_dir(&folder).unwrap();
            fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
        }
        let mut result = json!({"dryRun":false,"files":[],"notes":[]});
        secret(&root, &mut result);
        let there = root.join(SECRET).exists();
        assert_eq!(
            result["files"],
            if there { json!([SECRET]) } else { json!([]) }
        );
        assert_eq!(result["notes"].as_array().unwrap().is_empty(), there);
        if there {
            assert_eq!((mode(&folder), mode(&root.join(SECRET))), (0o700, 0o444));
        }
        let _ = fs::remove_dir_all(&folder);
        there
    };
    assert!(made(".secrets/\n", None));
    assert!(made("!.secrets\n/.secrets\n", Some(0o700)));
    // Everybody on this machine, or everybody who reads the repository.
    for open in [0o755, 0o750, 0o711] {
        assert!(!made(".secrets/\n", Some(open)), "{open:o}");
    }
    for ignore in [
        "",
        "secrets/\n",
        ".secrets/\n!.secrets/\n",
        ".secrets\n!/.secrets\n",
    ] {
        assert!(!made(ignore, None), "{ignore}");
    }
    fs::remove_dir_all(root).unwrap();
}

#[cfg(test)]
mod open_routes {
    #[test]
    fn only_a_user_that_must_be_there_protects_a_route() {
        let root = std::env::temp_dir().join(format!("ks-open-{}", std::process::id()));
        std::fs::create_dir_all(root.join("controllers")).unwrap();
        std::fs::write(
            root.join("controllers/notes.kscript"),
            "export fn store(\n  request: http.Request,\n  user: auth.User,\n): int => user.id\n\
             export fn form(request: http.Request): any {\n  return auth.browser(request)\n}\n\
             export fn all(user: auth.User): int => wipe()\n\
             export fn guest(user: auth.User?): int => 1\n",
        )
        .unwrap();
        std::fs::write(
            root.join("web.kscript"),
            "import \"../controllers/notes.kscript\" as notes\n",
        )
        .unwrap();
        let signed = super::signed(&root, "web.kscript");
        std::fs::remove_dir_all(&root).unwrap();
        let route = |handler: &str| {
            super::dense(&format!("get(\"/\", notes.list)\npost(\"/\", {handler})\n"))
        };
        let open = |handler: &str| super::unasked(&route(handler), &signed);
        let shared = |handler: &str| super::shared(&route(handler), &signed);
        assert!(!open("notes.store") && !open("notes.all"));
        assert!(open("notes.form") && open("notes.guest") && open("notes.missing"));
        // `all` never looks at who the user is.
        assert!(shared("notes.all") && !shared("notes.store"));
    }
}
