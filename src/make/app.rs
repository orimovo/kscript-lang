//! `kscript make app`: what the project needs, and the files for it. They are
//! made in a private copy with the commands that a person would type, so a new
//! project holds what `kscript make` writes. Then they move to their place.
use super::deploy::TARGETS;
use super::plan::{Plan, Stage};
use super::words::{Words, answer, attended, bad_word, refused};
use super::*;
use std::borrow::Cow;

const KINDS: [(&str, &str); 5] = [
    ("app", "a program for the command line"),
    ("api", "an HTTP API"),
    ("fullstack", "pages and an API"),
    ("web", "one page and a data file"),
    ("desktop", "a program with a window"),
];
const DATABASES: [&str; 5] = ["sqlite", "postgres", "mysql", "mariadb", "none"];
/// The choices of a project that serves an API.
const CHOICES: [&str; 7] = [
    "--database",
    "--auth",
    "--no-auth",
    "--cache",
    "--port",
    "--docker",
    "--deploy",
];
/// The port that `kscript serve` takes.
const PORT: u16 = 8000;

macro_rules! project {
    ($name:literal) => {
        include_str!(concat!("../starters/project/", $name))
    };
}

#[derive(Debug)]
struct Choices {
    kind: String,
    database: String,
    /// Sign-in, and notes that belong to whoever wrote them.
    auth: bool,
    cache: bool,
    port: u16,
    docker: bool,
    deploy: Option<String>,
}

/// One of the words, or an error that lists them.
pub(super) fn one(flag: &str, value: &str, list: &[&str]) -> Result<String> {
    if list.contains(&value) {
        return Ok(value.to_owned());
    }
    let help = format!("Use one of {}", list.join(", "));
    let mut e = bad_word(value, &format!("{flag} does not take this value"), &help);
    e["values"] = json!(list);
    Err(e)
}

fn port(value: &str) -> Result<u16> {
    let port = value.parse().ok().filter(|port| *port > 0);
    port.filter(|_| value.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| {
            bad_word(
                value,
                "--port does not take this value",
                "Use a number from 1 to 65535",
            )
        })
}

/// `make auth` comes with the developer command.
const SIGN_IN: bool = cfg!(feature = "ide");

/// Asks until the answer is one of the list. Enter takes the first one.
pub(super) fn pick(question: &str, list: &[&str]) -> Result<String> {
    loop {
        let typed = answer(&format!("{question} ({}) [{}]: ", list.join(", "), list[0]))?;
        let Some(typed) = typed else {
            return Ok(list[0].to_owned());
        };
        let typed = typed.to_ascii_lowercase();
        if list.contains(&typed.as_str()) {
            return Ok(typed);
        }
        println!("Use one of {}", list.join(", "));
    }
}

impl Choices {
    fn from(words: &Words, human: bool) -> Result<Self> {
        let given: Vec<_> = KINDS[1..]
            .iter()
            .map(|(kind, _)| *kind)
            .chain(["issues"])
            .filter(|kind| words.has(&format!("--{kind}")))
            .collect();
        words.one_of(&["--api", "--fullstack", "--web", "--desktop", "--issues"])?;
        let mut choices = Self {
            kind: given.first().unwrap_or(&"app").to_string(),
            database: DATABASES[0].to_owned(),
            auth: SIGN_IN && !words.has("--no-auth"),
            cache: words.has("--cache"),
            port: words.value("--port").map(port).transpose()?.unwrap_or(PORT),
            docker: words.has("--docker"),
            deploy: None,
        };
        if let Some(value) = words.value("--database") {
            choices.database = one("--database", value, &DATABASES)?;
        }
        if let Some(value) = words.value("--deploy") {
            choices.deploy = Some(one("--deploy", value, &TARGETS)?);
        }
        if words.flags.is_empty() && !words.dry && human && attended() {
            return Self::ask();
        }
        let extra = CHOICES.iter().find(|flag| words.has(flag));
        if let Some(flag) = extra.filter(|_| !choices.serves()) {
            return Err(bad_word(
                flag,
                "Only a project with an API takes this flag",
                "Add --api or --fullstack",
            ));
        }
        words.one_of(&["--auth", "--no-auth"])?;
        if words.has("--auth") && !(choices.stores() && SIGN_IN) {
            return Err(refused(
                "Sign-in needs a database to keep its accounts",
                "Leave out --database none",
            ));
        }
        choices.auth &= choices.stores();
        Ok(choices)
    }

    /// The questions for a person who typed only a name. Enter to the first
    /// one makes what a script gets.
    fn ask() -> Result<Self> {
        for (kind, what) in KINDS {
            println!("  {kind:<10} {what}");
        }
        let kinds: Vec<_> = KINDS.iter().map(|(kind, _)| *kind).collect();
        let mut choices = Self {
            kind: pick("What do you want to make?", &kinds)?,
            database: DATABASES[0].to_owned(),
            auth: false,
            cache: false,
            port: PORT,
            docker: false,
            deploy: None,
        };
        if !choices.serves() {
            return Ok(choices);
        }
        let yes = |question: &str| pick(question, &["no", "yes"]).map(|typed| typed == "yes");
        choices.database = pick("Database", &DATABASES)?;
        if choices.stores() && SIGN_IN {
            choices.auth = pick("Sign-in, so each person has their own?", &["yes", "no"])? == "yes";
        }
        choices.cache = yes("A cache that every process shares?")?;
        while let Some(typed) = answer(&format!("Port [{PORT}]: "))? {
            match port(&typed) {
                Ok(port) => {
                    choices.port = port;
                    break;
                }
                Err(e) => println!("{}", terminal::clean(e["help"].as_str().unwrap_or(""))),
            }
        }
        choices.docker = yes("Run it in Docker?")?;
        let mut targets = vec!["no"];
        targets.extend(TARGETS);
        let target = pick("Deploy it to", &targets)?;
        choices.deploy = (target != "no").then_some(target);
        Ok(choices)
    }

    fn serves(&self) -> bool {
        matches!(self.kind.as_str(), "api" | "fullstack")
    }

    fn stores(&self) -> bool {
        self.database != "none"
    }

    /// The database that runs beside the project, when it is no file of it.
    fn beside(&self) -> Option<Server> {
        Server::named(&self.database)
    }

    /// The command that starts the project.
    fn serve(&self) -> String {
        format!("kscript serve{}", self.service())
    }

    /// Only a project with a store needs the program that keeps it.
    fn service(&self) -> &'static str {
        if self.stores() || self.cache {
            " --service local"
        } else {
            ""
        }
    }
}

/// A database that is a server of its own.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Server {
    Postgres,
    MySql,
    MariaDb,
}

impl Server {
    fn named(name: &str) -> Option<Self> {
        match name {
            "postgres" => Some(Self::Postgres),
            "mysql" => Some(Self::MySql),
            "mariadb" => Some(Self::MariaDb),
            _ => None,
        }
    }

    /// The one that `DATABASE_URL` in `.env.example` names.
    pub(super) fn of(settings: &str) -> Option<Self> {
        let url = settings
            .lines()
            .find_map(|line| line.strip_prefix("DATABASE_URL="))?;
        match url.split_once("://")?.0 {
            "postgres" | "postgresql" => Some(Self::Postgres),
            "mysql" => Some(Self::MySql),
            "mariadb" => Some(Self::MariaDb),
            _ => None,
        }
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Postgres => "PostgreSQL",
            Self::MySql => "MySQL",
            Self::MariaDb => "MariaDB",
        }
    }

    /// What `provide` calls it in an environment.
    pub(super) fn provider(self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::MySql => "mySql",
            Self::MariaDb => "mariaDb",
        }
    }

    /// Its address at `host`, without a password.
    pub(super) fn address(self, host: &str, base: &str) -> String {
        match self {
            Self::Postgres => format!("postgresql://app@{host}:5432/{base}"),
            Self::MySql => format!("mysql://app@{host}:3306/{base}"),
            Self::MariaDb => format!("mariadb://app@{host}:3306/{base}"),
        }
    }

    /// Its name among the containers.
    pub(super) fn host(self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::MySql => "mysql",
            Self::MariaDb => "mariadb",
        }
    }

    /// The passwords that it starts with.
    pub(super) fn passwords(self) -> &'static [&'static str] {
        match self {
            Self::Postgres => &["DATABASE_PASSWORD"],
            _ => &["DATABASE_PASSWORD", "DATABASE_ROOT_PASSWORD"],
        }
    }

    /// Starts it and then the project. Docker is given by its real path,
    /// because a link could lead to another program tomorrow.
    fn serve(self) -> String {
        let pass: String = self
            .passwords()
            .iter()
            .map(|name| format!(" --pass-env {name}"))
            .collect();
        format!(
            "kscript serve --service local --docker \"$(realpath \"$(command -v docker)\")\"{pass}"
        )
    }
}

/// The name of the project in a container, a database and a server: its
/// folder, in the letters that all of them take.
pub(super) fn slug(root: &Path) -> String {
    let name = root.file_name().and_then(|n| n.to_str()).unwrap_or("app");
    let mut slug = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.truncate(32);
    let slug = slug.trim_end_matches('-');
    if slug.starts_with(|c: char| c.is_ascii_lowercase()) {
        slug.to_owned()
    } else {
        format!("app-{slug}").trim_end_matches('-').to_owned()
    }
}

pub(super) fn run(args: &[String], human: bool) -> Result<Value> {
    let words = Words::parse("app", args)?;
    let Some(dir) = words.name.clone().filter(|dir| !dir.is_empty()) else {
        return Err(crate::usage());
    };
    if let Some(word) = words.fields.first() {
        return Err(bad_word(
            word,
            "Name one new directory",
            "Example: kscript make app shop --api",
        ));
    }
    let root = &*crate::starters::located(Path::new(&dir));
    if let Some(from) = words.value("--template") {
        if words.flags.len() > 1 {
            return Err(bad_word(
                "--template",
                "A template takes no other flag",
                "Example: kscript make app shop --template ../skeleton",
            ));
        }
        return copy_of(Path::new(from), root, words.dry);
    }
    let choices = Choices::from(&words, human)?;
    if !choices.serves() {
        if !words.dry {
            super::plan::placing();
        }
        return crate::starters::create(&choices.kind, root, words.dry);
    }
    modules::directory(root.parent().ok_or_else(crate::usage)?)?;
    if !crate::starters::free(root) {
        return Err(crate::starters::occupied());
    }
    make(root, &choices, words.dry)
}

/// A project made from a folder of the person's own: its files, with the
/// name of the new folder for `{{Name}}`, `{{name}}` and `{{file}}`. The
/// files are read and written, and nothing of them runs.
fn copy_of(from: &Path, root: &Path, dry: bool) -> Result<Value> {
    let help = "Name a folder of yours that holds a kscript.json";
    if !from.join("kscript.json").is_file() {
        return Err(refused("This is no project to copy", help));
    }
    let from = from.canonicalize().map_err(|_| conflict())?;
    modules::directory(root.parent().ok_or_else(crate::usage)?)?;
    let inside = root
        .parent()
        .and_then(|parent| {
            let parent = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            };
            parent.canonicalize().ok()
        })
        .is_some_and(|parent| parent.starts_with(&from));
    if inside || !crate::starters::free(root) {
        return Err(crate::starters::occupied());
    }
    let file = slug(root);
    let title: String = file
        .split('-')
        .map(|word| {
            let mut word = word.to_owned();
            word.get_mut(..1).map(str::make_ascii_uppercase);
            word
        })
        .collect();
    let mut camel = title.clone();
    camel.get_mut(..1).map(str::make_ascii_lowercase);
    let fill = |text: &str| {
        text.replace("{{Name}}", &title)
            .replace("{{name}}", &camel)
            .replace("{{file}}", &file)
    };
    let mut files = BTreeMap::new();
    let mut room = 16 << 20;
    read_all(&from, &from, &fill, &mut files, &mut room)?;
    let attributes = files.entry(".gitattributes".to_owned()).or_default();
    if !attributes
        .lines()
        .any(|line| line.trim() == crate::starters::LINE_ENDS)
    {
        // First: in Git the last line that matches wins, so those of the
        // template stay in force.
        let first = format!("{}\n", crate::starters::LINE_ENDS);
        attributes.insert_str(0, &first);
    }
    let shown: Vec<_> = files.keys().cloned().collect();
    if !dry {
        let files = files.into_iter().map(|(f, text)| (f, Cow::Owned(text)));
        super::plan::placing();
        crate::starters::place(root, files.collect(), |_| Ok(()))?;
    }
    Ok(json!({
        "directory":root,"files":shown,"changed":[],"dryRun":dry,
        "notes":["Run kscript lock in the new project when its files hold names"],
        "next":[format!("cd {}", typed(root)), "kscript lock"]
    }))
}

/// The text files of a template. Hidden files other than `.gitignore`,
/// `.gitattributes` and `.env.example`, links and build output are left out, so no secret moves.
fn read_all(
    from: &Path,
    dir: &Path,
    fill: &dyn Fn(&str) -> String,
    files: &mut BTreeMap<String, String>,
    room: &mut u64,
) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|_| conflict())? {
        let path = entry.map_err(|_| conflict())?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let kept = matches!(
            name,
            ".gitattributes" | ".gitignore" | ".dockerignore" | ".env.example" | ".vscode"
        );
        if name.starts_with('.') && !kept || matches!(name, "target" | "node_modules") {
            continue;
        }
        let Ok(meta) = modules::regular(&path) else {
            continue;
        };
        if meta.is_dir() {
            read_all(from, &path, fill, files, room)?;
            continue;
        }
        let too_much = || {
            refused(
                "The template is too large",
                "At most 2,000 files and 16 MiB",
            )
        };
        *room = room.checked_sub(meta.len()).ok_or_else(too_much)?;
        if files.len() >= 2000 {
            return Err(too_much());
        }
        let text = fs::read_to_string(&path)
            .map_err(|_| refused("A template holds text files only", name))?;
        let relative = path.strip_prefix(from).map_err(|_| conflict())?;
        let parts: Vec<_> = relative.iter().filter_map(|p| p.to_str()).collect();
        files.insert(fill(&parts.join("/")), fill(&text));
    }
    Ok(())
}

/// Adds files as one step of `kscript make`, with the libraries they import.
fn add(stage: &Path, files: &[(&str, &str)], main: Option<&str>) -> Result<()> {
    add_with(stage, files, main, &[], false)
}

fn add_with(
    stage: &Path,
    files: &[(&str, &str)],
    main: Option<&str>,
    others: &[(&str, &str)],
    tables: bool,
) -> Result<()> {
    let mut plan = Plan {
        together: main.is_some(),
        migration: tables,
        scratch: true,
        ..Plan::default()
    };
    for (name, text) in files {
        plan.new.insert((*name).to_owned(), (*text).to_owned());
    }
    if let Some(main) = main {
        let old = fs::read_to_string(stage.join("main.kscript")).map_err(|_| conflict())?;
        let texts = (old, main.to_owned());
        plan.changed.insert("main.kscript".to_owned(), texts);
    }
    // Files that are there and get a new text.
    for (name, text) in others {
        let old = fs::read_to_string(stage.join(name)).map_err(|_| conflict())?;
        plan.changed
            .insert((*name).to_owned(), (old, (*text).to_owned()));
    }
    let words = Words::parse("model", &["--add".to_owned()])?;
    plan.finish(stage, &words, false).map(|_| ())
}

fn make(root: &Path, choices: &Choices, dry: bool) -> Result<Value> {
    let stage = Stage::empty()?;
    let dir = stage.path().to_owned();
    let called = |args: &[&str]| stage.call(root, args);
    stage.put(
        "kscript.json",
        include_str!("../../examples/starter/kscript.json"),
    )?;
    let pages = choices.kind == "fullstack";
    let old = |file: &str| {
        let catalogue = crate::catalogue::Catalogue::load()?;
        Ok::<_, Value>(catalogue.file(file).is_err())
    };
    // An older catalogue has no package that asks an application for a page.
    let no_requests = !choices.stores() && old("kscript-test-app/kscript.json")?;
    let bootstrap = |web: bool, auth: bool| {
        let web = if web {
            "    routes(\"routes/web.kscript\")\n"
        } else {
            ""
        };
        let auth = if auth {
            "    routes(\"auth.kscript\")\n"
        } else {
            ""
        };
        format!(
            "bootstrap {{\n{web}{auth}    routes(\"routes/api.kscript\", prefix: \"/api\")\n}}\n"
        )
    };
    let first = bootstrap(false, false);
    // Files go in first, because a manifest names no entry that is not there.
    let begin = |files: &[(&str, &str)]| {
        add(&dir, files, None)?;
        let mut manifest: Value =
            serde_json::from_str(&stage.read("kscript.json")?).map_err(|_| conflict())?;
        manifest["main"] = json!("main.kscript");
        if choices.port != PORT {
            manifest["http"] = json!({"port": choices.port});
        }
        let text = serde_json::to_string_pretty(&manifest).map_err(|_| conflict())? + "\n";
        stage.put("kscript.json", &text)?;
        called(&["lib", "get"])
    };
    if choices.auth {
        let health = [
            ("main.kscript", first.as_str()),
            ("routes/api.kscript", project!("api_routes.kscript")),
        ];
        begin(&health)?;
        // The pages of `make auth` first: the others name its sign-in page.
        called(&["make", "auth", "--api", "--add"])?;
        let listed = bootstrap(false, true);
        stage.put("main.kscript", &listed)?;
        // The data library calls functions of an application whose others
        // sign people in, with the application's rights and no more.
        if called(&["lib", "add", "kscript/orm"]).is_err() {
            called(&["lib", "add", "kscript/orm@rc"])?;
        }
        let mut manifest: Value =
            serde_json::from_str(&stage.read("kscript.json")?).map_err(|_| conflict())?;
        for right in ["handlers", "service"] {
            manifest["dependencies"]["kscript/orm"][right] = json!(true);
        }
        let text = serde_json::to_string_pretty(&manifest).map_err(|_| conflict())? + "\n";
        stage.put("kscript.json", &text)?;
        called(&["lib", "get"])?;
        let notes = [
            ("models/note.kscript", project!("owned/note.kscript")),
            ("controllers/notes.kscript", project!("owned/notes.kscript")),
            (
                "tests/notes.test.kscript",
                project!("owned/notes.test.kscript"),
            ),
        ];
        // Where there are pages, the health answer is that of the pages too.
        let api = if pages {
            project!("owned/site_api_routes.kscript")
        } else {
            project!("owned/api_routes.kscript")
        };
        let routes = [("routes/api.kscript", api)];
        add_with(&dir, &notes, None, &routes, true)?;
    } else if choices.stores() {
        let files = [
            ("main.kscript", first.as_str()),
            ("routes/api.kscript", project!("api_routes.kscript")),
        ];
        begin(&files)?;
        called(&[
            "make",
            "model",
            "Note",
            "text:string",
            "--migration",
            "--policy",
            "--controller",
            "--add",
        ])?;
    } else {
        let test = if no_requests {
            project!("hello-function.test.kscript")
        } else {
            project!("hello.test.kscript")
        };
        let files = [
            ("main.kscript", first.as_str()),
            ("routes/api.kscript", project!("plain_routes.kscript")),
            ("controllers/hello.kscript", project!("hello.kscript")),
            ("tests/hello.test.kscript", test),
        ];
        begin(&files)?;
    }
    let mut files = vec![];
    if pages && choices.auth {
        files.extend([
            ("routes/web.kscript", project!("owned/web.kscript")),
            ("controllers/pages.kscript", project!("owned/pages.kscript")),
            (
                "views/notes-page.kscript",
                project!("owned/notes-page.kscript"),
            ),
            (
                "tests/pages.test.kscript",
                project!("owned/pages.test.kscript"),
            ),
        ]);
    } else if pages && choices.stores() {
        files.extend([
            ("routes/web.kscript", project!("web.kscript")),
            ("controllers/pages.kscript", project!("pages.kscript")),
            ("views/notes-page.kscript", project!("notes-page.kscript")),
            ("tests/pages.test.kscript", project!("pages.test.kscript")),
        ]);
    } else if pages {
        files.extend([
            ("routes/web.kscript", project!("plain_web.kscript")),
            ("controllers/pages.kscript", project!("plain_pages.kscript")),
            ("views/hello-page.kscript", project!("hello-page.kscript")),
        ]);
        if !no_requests {
            files.push((
                "tests/pages.test.kscript",
                project!("plain_pages.test.kscript"),
            ));
        }
    }
    if choices.cache {
        files.extend([
            ("lib/cache.kscript", project!("cache.kscript")),
            ("tests/cache.test.kscript", project!("cache.test.kscript")),
        ]);
    }
    if !files.is_empty() {
        let main = pages.then(|| bootstrap(true, choices.auth));
        add(&dir, &files, main.as_deref())?;
    }
    let docker = choices.docker.then_some("docker").into_iter();
    let targets: Vec<_> = docker.chain(choices.deploy.as_deref()).collect();
    let (mut notes, mut later) = (vec![], vec![]);
    if choices.stores() && !choices.auth {
        notes.push(
            "Nobody can add, change and delete notes yet. Decide who may in policies/note.kscript"
                .to_owned(),
        );
    }
    if let Some(server) = choices.beside() {
        stage.put(".env.example", &values(root, server, None))?;
        let base = slug(root).replace('-', "_");
        let text = super::deploy::local("main.kscript", choices.port.into(), Some((server, &base)));
        add(&dir, &[(super::deploy::LOCAL, &text)], None)?;
    }
    for target in &targets {
        let mut plan = super::deploy::plan(&dir, slug(root), target, None, false)?;
        plan.notes.retain(|note| !notes.contains(note));
        notes.append(&mut plan.notes);
        later.extend(plan.next.pop());
        let words = Words::parse("deploy", &["--add".to_owned()])?;
        plan.scratch = true;
        plan.finish(&dir, &words, false)?;
    }
    let manifest: Value =
        serde_json::from_str(&stage.read("kscript.json")?).map_err(|_| conflict())?;
    for (name, text) in crate::agents::starter(&manifest) {
        stage.put(&name, &text)?;
    }
    let serve = choices
        .beside()
        .map_or_else(|| choices.serve(), Server::serve);
    let test = format!("kscript test{}", choices.service());
    for (name, text) in crate::starters::around(&[
        ("check", "kscript check"),
        ("test", &test),
        ("serve", &serve),
    ]) {
        stage.put(&name, &text)?;
    }
    stage.put("README.md", &readme(root, choices))?;
    // A person reviews the project as a whole, so it starts with its locks.
    for args in [
        &["lock"][..],
        &["lock", "--env", "dev"],
        &["lock", "--tests"],
    ] {
        called(args)?;
    }
    if !targets.is_empty() && dir.join(super::deploy::MIGRATE).is_file() {
        called(&["lock", super::deploy::MIGRATE])?;
    }
    if !targets.is_empty() || choices.beside().is_some() {
        called(&["deploy", "--lock", crate::modules::site::NEW_PROJECT])?;
    }
    let mut files = BTreeMap::new();
    plan::gather(&dir, &dir, &mut files)?;
    drop(stage);
    let mut shown: Vec<_> = files
        .keys()
        .filter(|f| !f.starts_with("libraries/"))
        .cloned()
        .collect();
    let server = choices.beside();
    if let Some(server) = server {
        if let Some(text) = written_values(root, server) {
            shown.push(".env".to_owned());
            files.insert(".env".to_owned(), text);
            notes.push("Wrote a new database password to .env, which Git ignores".to_owned());
        } else {
            notes.push("Copy .env.example to .env and write a password in it".to_owned());
        }
        shown.sort();
    }
    let mut next = vec![format!("cd {}", typed(root)), test, serve];
    next.extend(later);
    let mut result = json!({
        "directory":root,"entry":"main.kscript","files":shown,"changed":[],
        "notes":notes,"next":next,"dryRun":dry
    });
    if dry {
        let texts: BTreeMap<_, _> = files
            .iter()
            .filter(|(f, _)| shown.contains(f) && !f.ends_with(".lock") && *f != ".env")
            .collect();
        result["preview"] = json!(texts);
        if let Some(server) = server.filter(|_| choices.docker)
            && let Some(files) = result["files"].as_array_mut()
        {
            files.extend(
                server
                    .passwords()
                    .iter()
                    .map(|name| json!(format!(".secrets/{name}"))),
            );
        }
        return Ok(result);
    }
    let files = files.into_iter().map(|(f, text)| (f, Cow::Owned(text)));
    super::plan::placing();
    crate::starters::place(root, files.collect(), |_| Ok(()))?;
    if let Some(server) = server.filter(|_| choices.docker) {
        super::deploy::secrets(root, server, &mut result);
    }
    Ok(result)
}

/// A path as a person types it in a shell, where each other character than
/// these can have a meaning of its own.
fn typed(path: &Path) -> String {
    let text = path.display().to_string();
    let plain = |c: char| c.is_alphanumeric() || "-_./\\:~+@".contains(c);
    if text.chars().all(plain) && !text.starts_with('~') {
        return text;
    }
    match cfg!(windows) {
        true => format!("\"{text}\""),
        false => format!("'{}'", text.replace('\'', r"'\''")),
    }
}

/// The settings of the database, with these passwords or with none to share.
fn values(root: &Path, server: Server, passwords: Option<&[String]>) -> String {
    let base = slug(root).replace('-', "_");
    let mut address = server.address("127.0.0.1", &base);
    if server == Server::Postgres {
        address.push_str("?sslmode=disable");
    }
    let mut lines = String::new();
    for (at, name) in server.passwords().iter().enumerate() {
        let password = passwords.and_then(|all| all.get(at));
        lines.push_str(&format!("{name}={}\n", password.map_or("", String::as_str)));
    }
    project!("env")
        .replace("{{address}}", &address)
        .replace("{{passwords}}", &lines)
}

/// The settings with a new password for each name, where the system gives one.
fn written_values(root: &Path, server: Server) -> Option<String> {
    let new: Option<Vec<_>> = server.passwords().iter().map(|_| password()).collect();
    Some(values(root, server, Some(&new?)))
}

/// A new secret from the system, where it can be read as a file.
pub(super) fn password() -> Option<String> {
    use std::io::Read;
    let mut bytes = [0; 24];
    let mut source = fs::File::open("/dev/urandom").ok()?;
    source.read_exact(&mut bytes).ok()?;
    Some(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn readme(root: &Path, choices: &Choices) -> String {
    let name = root.file_name().and_then(|n| n.to_str()).unwrap_or("app");
    // One line of text, whatever the folder is called.
    let name = name.replace(|c: char| c.is_control() || "`<>[]#*".contains(c), " ");
    let name = match name.trim() {
        "" => "app",
        name => name,
    };
    let site = format!("http://127.0.0.1:{}", choices.port);
    let mut text = format!("# {name}\n\n");
    if let Some(server) = choices.beside() {
        let pass = server
            .passwords()
            .iter()
            .map(|name| format!(" --pass-env {name}"));
        text.push_str(
            &project!("server.md")
                .replace("{{pass}}", &pass.collect::<String>())
                .replace("{{title}}", server.title()),
        );
    } else {
        text.push_str(&format!(
            "```sh\nkscript test{}\n{}\n```\n\n",
            choices.service(),
            choices.serve()
        ));
    }
    if choices.kind == "fullstack" {
        text.push_str(&format!("Open <{site}/>.\n\n"));
    }
    let (body, path) = if choices.auth {
        (project!("owned/notes.md"), "notes")
    } else if choices.stores() {
        (project!("notes.md"), "notes")
    } else {
        (project!("hello.md"), "hello/Joan")
    };
    let place = if choices.beside().is_some() {
        "in the database that `.env` names"
    } else {
        "in `.kscript/services`"
    };
    let body = body.replace("{{site}}", &site).replace("{{path}}", path);
    text.push_str(&body.replace("{{where}}", place));
    if choices.cache {
        text.push_str(project!("cache.md"));
    }
    text.push_str(project!("end.md"));
    text
}
