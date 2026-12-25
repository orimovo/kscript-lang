//! `kscript make docker` and `kscript make deploy`: one environments file. It
//! holds the names of settings and never a value. Nothing here connects.
use super::plan::Plan;
use super::words::{Words, attended, bad_word, refused};
use super::*;

pub(super) const TARGETS: [&str; 4] = ["server", "fly", "kubernetes", "systemd"];
pub(super) const MIGRATE: &str = "database/migrate.kscript";
const IGNORED: &str =
    "# What an image never needs, and what nobody should send to a build.\n.env*\n.git\n.kscript\n";
/// Shown where only you know the digest. A build and a pull stop at it.
const NONE: &str = "0000000000000000000000000000000000000000000000000000000000000000";
/// A library, the store that it needs, and how it is kept in the image.
const STORES: [(&str, &str); 3] = [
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
    /// `.env.example` names a PostgreSQL database.
    postgres: bool,
    migrations: bool,
    health: Option<String>,
    /// Policies that still let everybody change the rows.
    open: Vec<String>,
}

fn text(root: &Path, file: &str) -> String {
    let path = root.join(file);
    let regular = modules::regular(&path).is_ok_and(|m| m.is_file() && m.len() < 1 << 20);
    let text = regular.then(|| fs::read_to_string(path).ok()).flatten();
    text.unwrap_or_default()
}

/// Whether the `.dockerignore` of the project lets `.env` into a build.
fn sends_settings(root: &Path) -> bool {
    let text = text(root, ".dockerignore");
    !text.lines().any(|line| line.trim().starts_with(".env"))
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
        let everybody = |file: &String| {
            text(root, file).lines().any(|line| {
                let line = line.trim();
                let changes = ["fn create(", "fn update(", "fn delete("];
                changes.iter().any(|name| line.starts_with(name)) && line.ends_with("=> true")
            })
        };
        Ok(Self {
            slug,
            entry: parts.join("/"),
            port: manifest["http"]["port"].as_u64().unwrap_or(8000),
            stores: STORES
                .iter()
                .filter(|(name, _)| has(name))
                .map(|(_, store)| *store)
                .collect(),
            postgres: text(root, ".env.example")
                .lines()
                .any(|line| line.starts_with("DATABASE_URL=postgres")),
            migrations: has("kscript/database"),
            health,
            open: sources(root, "policies")
                .into_iter()
                .filter(everybody)
                .collect(),
        })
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
    }

    /// The part that every image has in common.
    fn build(&self, own: bool, plan: &mut Plan) -> Result<String> {
        let mut services = String::new();
        if !self.stores.is_empty() {
            let (release, sum) = provider()?;
            let known = sum.is_some();
            let mut words = format!(
                "release: \"{release}\", sha256: \"{}\"",
                sum.as_deref().unwrap_or(NONE)
            );
            if own {
                let names: Vec<_> = self.stores.iter().map(|s| format!("\"{s}\"")).collect();
                words.push_str(&format!(", stores: [{}]", names.join(", ")));
            }
            services = format!(",\n        services: server.Services({words})");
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

/// The release of `kscript-services` that belongs to the installed libraries.
fn provider() -> Result<(String, Option<String>)> {
    #[cfg(feature = "ide")]
    {
        let (tag, sum) = crate::catalogue::listed("kscript-services-linux-x64")?;
        if let Some(tag) = tag {
            return Ok((tag, sum));
        }
    }
    Ok(("catalog/0.0".to_owned(), None))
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

pub(super) fn no_postgres() -> Value {
    refused(
        "No PostgreSQL runs beside the application in Docker yet",
        "Use kscript make deploy with a database of your own, or a project with SQLite",
    )
}

/// The files of one target. The caller checks and writes them.
pub(super) fn plan(root: &Path, slug: String, target: &str) -> Result<Plan> {
    let facts = Facts::of(root, slug)?;
    let mut plan = Plan::default();
    let docker = target == "docker";
    let built = docker || target == "server";
    if docker && facts.postgres {
        return Err(no_postgres());
    }
    let own = !facts.postgres;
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
        let stored = !facts.stores.is_empty() && own;
        let volume = format!("{}_data", facts.slug.replace('-', "_"));
        let kept = if stored {
            "volumes: {data: \"/data\"},"
        } else if !facts.stores.is_empty() {
            "mounts: {\"/app/service/kscript-services.json\": \"kscript-services.json\"},"
        } else {
            ""
        };
        text = text
            .replace("{{word}}", &name)
            .replace("{{build}}", &facts.build(own, &mut plan)?)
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
            plan.notes
                .push("Check that .dockerignore names .env* and .git and .kscript".to_owned());
        }
    }
    plan.new.insert(file, text);
    match target {
        "docker" => plan
            .notes
            .push("Set DEPLOY_ROOT to the full path of this project before you deploy".to_owned()),
        "server" => {
            plan.notes.push(
                "Set your registry in the file, and before you deploy: DEPLOY_HOST, DEPLOY_SSH_KEY, DEPLOY_KNOWN_HOSTS, DEPLOY_ROOT, DEPLOY_RELEASE, GHCR_USER, GHCR_TOKEN"
                    .to_owned(),
            );
            if !own {
                plan.notes.push(format!(
                    "The database is not a part of this. Write its address in /srv/{}/kscript-services.json on the server, for user 65532 with mode 0600",
                    facts.slug
                ));
            } else if !facts.stores.is_empty() {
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
    if facts.health.is_none() {
        plan.notes
            .push("Add a route /health and check(\"/health\") to see that it runs".to_owned());
    }
    for file in &facts.open {
        plan.notes.push(format!(
            "Anyone can change the data. Write who may in {file}"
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
    let full = root.canonicalize().map_err(|_| conflict())?;
    plan(root, app::slug(&full), &target)?.finish(root, &words, human)
}
