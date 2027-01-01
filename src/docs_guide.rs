//! Data behind `kscript docs`: the guide chapters and the reference tables.
//!
//! Chapters are the repository's own Markdown, embedded so a guide always
//! matches the CLI that shows it. Reference data comes from the compiler and
//! the CLI. `tests/docs_drift.rs` fails when a table or a chapter falls
//! behind the code.
use crate::Result;
use crate::json::json;
use serde_json::Value;

pub(crate) struct Chapter {
    pub slug: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub source: &'static str,
    pub text: &'static str,
}

impl Chapter {
    /// The text shown on the site. The README's GitHub header holds remote
    /// badges and duplicate navigation, so only its introduction is used.
    pub(crate) fn body(&self) -> String {
        if self.slug == "overview" {
            let intro = self.text.split_once("\n---\n").map_or("", |(_, rest)| rest);
            format!("# Getting started\n\n{}", intro.trim_start_matches('\n'))
        } else {
            self.text.to_owned()
        }
    }
}

macro_rules! chapter {
    ($slug:expr, $group:expr, $label:expr, $source:expr) => {
        Chapter {
            slug: $slug,
            group: $group,
            label: $label,
            source: $source,
            text: include_str!(concat!("../", $source)),
        }
    };
}

/// Sidebar order. A chapter file missing here fails the drift test.
pub(crate) const CHAPTERS: &[Chapter] = &[
    chapter!("overview", "Get started", "Overview", "README.md"),
    chapter!(
        "quickstart",
        "Get started",
        "Quickstart",
        "docs/quickstart.md"
    ),
    chapter!(
        "install",
        "Get started",
        "Install KScript",
        "docs/install.md"
    ),
    chapter!(
        "guide",
        "Get started",
        "Your first application",
        "docs/guide.md"
    ),
    chapter!(
        "scaffolding",
        "Get started",
        "Projects and generators",
        "docs/scaffolding.md"
    ),
    chapter!(
        "language",
        "Language and tools",
        "Language and calls",
        "docs/language.md"
    ),
    chapter!(
        "blocks",
        "Language and tools",
        "Library blocks",
        "docs/blocks.md"
    ),
    chapter!(
        "native-types",
        "Language and tools",
        "Native types",
        "docs/native-types.md"
    ),
    chapter!(
        "packages",
        "Language and tools",
        "Packages and web",
        "docs/packages.md"
    ),
    chapter!("web", "Build", "Web pages", "docs/web.md"),
    chapter!("http", "Build", "Routes and APIs", "docs/http.md"),
    chapter!("components", "Build", "Components", "docs/components.md"),
    chapter!(
        "settings",
        "Build",
        "Settings and environments",
        "docs/settings.md"
    ),
    chapter!("auth", "Build", "Sign-in", "docs/auth.md"),
    chapter!("desktop", "Build", "Desktop dialogs", "docs/desktop.md"),
    chapter!("documents", "Build", "Documents", "docs/documents.md"),
    chapter!("stylesheets", "Build", "Stylesheets", "docs/stylesheets.md"),
    chapter!(
        "database",
        "Data and services",
        "Databases",
        "docs/database.md"
    ),
    chapter!("cache", "Data and services", "Caching", "docs/cache.md"),
    chapter!("redis", "Data and services", "Redis", "docs/redis.md"),
    chapter!(
        "full-text-search",
        "Data and services",
        "Search",
        "docs/full-text-search.md"
    ),
    chapter!("storage", "Data and services", "Storage", "docs/storage.md"),
    chapter!(
        "queues",
        "Data and services",
        "Queues and jobs",
        "docs/queues.md"
    ),
    chapter!(
        "scheduling",
        "Data and services",
        "Scheduling",
        "docs/scheduling.md"
    ),
    chapter!("mail", "Data and services", "Mail", "docs/mail.md"),
    chapter!("ai", "Data and services", "AI chat", "docs/ai.md"),
    chapter!("mcp", "Data and services", "MCP server", "docs/mcp.md"),
    chapter!(
        "types",
        "Working with values",
        "Types and validation",
        "docs/types.md"
    ),
    chapter!("errors", "Working with values", "Errors", "docs/errors.md"),
    chapter!(
        "collections",
        "Working with values",
        "Lists, maps and grids",
        "docs/collections.md"
    ),
    chapter!("graphs", "Working with values", "Graphs", "docs/graphs.md"),
    chapter!(
        "shapes",
        "Working with values",
        "Shapes and masks",
        "docs/shapes.md"
    ),
    chapter!(
        "convert",
        "Working with values",
        "Converting formats",
        "docs/convert.md"
    ),
    chapter!("testing", "Test and debug", "Testing", "docs/testing.md"),
    chapter!("shell", "Test and debug", "The shell", "docs/shell.md"),
    chapter!(
        "debugging",
        "Test and debug",
        "Debugging",
        "docs/debugging.md"
    ),
    chapter!("editor", "Test and debug", "Editor", "docs/editor.md"),
    chapter!(
        "formatting",
        "Test and debug",
        "Format and lint",
        "docs/formatting.md"
    ),
    chapter!(
        "security",
        "Language and tools",
        "Security",
        "docs/security.md"
    ),
    chapter!(
        "processes",
        "Language and tools",
        "Processes and services",
        "docs/processes.md"
    ),
    chapter!(
        "llm",
        "Language and tools",
        "Editors and agents",
        "docs/llm.md"
    ),
    chapter!("status", "Project", "Development status", "docs/status.md"),
    chapter!(
        "compiler",
        "Project",
        "Compiler and platforms",
        "docs/compiler.md"
    ),
    chapter!("roadmap", "Project", "Roadmap", "docs/roadmap.md"),
    chapter!("ci-cd", "Project", "CI/CD", "docs/ci-cd.md"),
    chapter!(
        "performance",
        "Performance",
        "Measurement guide",
        "docs/performance.md"
    ),
    chapter!(
        "moving-from-csharp",
        "More guides",
        "Moving from C#",
        "docs/moving-from-csharp.md"
    ),
    chapter!(
        "docs-parity",
        "More guides",
        "`kscript docs` parity with the C# docs",
        "docs/docs-parity.md"
    ),
];

/// Environment variables the CLI reads, each with the build or run context.
pub(crate) const ENVIRONMENT: &[(&str, &str)] = &[
    (
        "KSCRIPT_APP_DATA",
        "An absolute folder that takes the place of the system's for `--app-data`.",
    ),
    (
        "KSCRIPT_CATALOG",
        "Path to a catalogue index that replaces the bundled one in a development CLI.",
    ),
    (
        "KSCRIPT_CATALOGUE_PUBLIC_KEY",
        "Build time: the publisher key that release CLIs verify the catalogue against.",
    ),
    (
        "KSCRIPT_CODE",
        "Absolute path of the VS Code launcher that `kscript ide` uses.",
    ),
    (
        "KSCRIPT_DOCS_BESIDE",
        "Internal: set for the docs that `serve --with-docs` starts, which end when its pipe closes.",
    ),
    (
        "KSCRIPT_DEVELOPING",
        "Set for a provider when a person watches a developer command: its note beside a reply is printed.",
    ),
    (
        "KSCRIPT_ENV",
        "Selects the environment: prod, dev, local or ci.",
    ),
    (
        "KSCRIPT_FAST_TARGET",
        "Build time: the target the bundled standalone runtime is compiled for.",
    ),
    (
        "KSCRIPT_HOME",
        "Directory that holds the installed tools and selected libraries.",
    ),
    (
        "KSCRIPT_SCHEDULE_ROUND",
        "Set by `kscript schedule` for each round it starts. Leave it alone.",
    ),
    (
        "KSCRIPT_NO_DOWNLOADS",
        "Internal: set for the programs that a test starts, unless the run has `--downloads`.",
    ),
    (
        "KSCRIPT_STORE",
        "An absolute folder for the library store that projects share, read only from the environment of the process. A library line without a path is read from it.",
    ),
    (
        "KSCRIPT_TEST_GUARD",
        "Internal: set for the process that ends a program of a test when the run is gone.",
    ),
    (
        "KSCRIPT_TEST_SYSTEM_ROOT",
        "Internal: on Windows, the `SystemRoot` of the run for that process. A program of a test does not get it.",
    ),
    (
        "KSCRIPT_TEST_CLOCK",
        "Internal: the time that a test holds, for the commands and scripts that it starts.",
    ),
    (
        "KSCRIPT_TEST_CLOCK_FILE",
        "Internal: the file where a test run writes the time it holds, for a `kscript-services` built with `test-clock`.",
    ),
    (
        "KSCRIPT_TEST_CHILD",
        "Internal: set for a program of this command that a test starts. It runs in no production environment and takes no listener by itself.",
    ),
    (
        "KSCRIPT_NO_OPERATOR_MARK",
        "Set it and `kscript db migrate` gets no operator mark. `kscript serve` sets it for a database that it did not start.",
    ),
    (
        "KSCRIPT_OPERATOR_MIGRATION",
        "Set for a provider by `kscript db migrate`, `rollback` and `fresh`: the operator runs the migrations.",
    ),
    (
        "KSCRIPT_SECRET",
        "At least 32 bytes that sign what a live page carries. Set it for several processes, or to keep pages open over a restart.",
    ),
    (
        "KSCRIPT_SLOT",
        "Build time: the size class of the standalone image template.",
    ),
    (
        "KSCRIPT_STDIN",
        "Internal: `frames` tells a program started by `--service` that its input carries messages.",
    ),
    (
        "KSCRIPT_TEST_WORKER",
        "Internal: set for the processes that `kscript test --parallel` starts.",
    ),
    (
        "KSCRIPT_UPDATE_AGAIN",
        "Internal: the updater asks its helper to install the release in use again.",
    ),
    (
        "KSCRIPT_UPDATE_CLI",
        "Internal: the updater passes the CLI path to its helper.",
    ),
    (
        "KSCRIPT_UPDATE_CPU",
        "Internal: the updater passes the CPU variant to its helper.",
    ),
    (
        "KSCRIPT_UPDATE_PID",
        "Internal: the updater passes its process id to its helper.",
    ),
    (
        "KSCRIPT_UPDATE_PROFILE",
        "Internal: the updater passes the install profile to its helper.",
    ),
    (
        "KSCRIPT_UPDATE_TARGET",
        "Internal: the updater passes the release to install to its helper.",
    ),
    (
        "KSCRIPT_UPDATE_VERSION",
        "Internal: the updater passes the running version to its helper.",
    ),
    (
        "KSCRIPT_ALLOW_PLAIN_HTTP",
        "Internal: allowPlainHttp of the application, one entry a line, set for its provider.",
    ),
    (
        "KSCRIPT_SERVE_MIGRATE",
        "1 makes `kscript serve` run the migrations that wait, as `--migrate` does. Unset, empty or 0 does not.",
    ),
    (
        "KSCRIPT_TLS_KEY_PASSWORD",
        "The password of the key that `kscript serve --tls-key` reads. The shell first, else a `.env` file.",
    ),
    (
        "KSCRIPT_SERVE_PRODUCTION_LOCK",
        "Internal: the migration of a `serve` in production checks kscript.lock, not the lock of development.",
    ),
    (
        "KSCRIPT_SERVE_WORKERS",
        "Internal: how many web workers serve, set for each provider of a site.",
    ),
    (
        "KSCRIPT_USE",
        "Runs one command with this KScript release or series, over the project and the computer. It downloads nothing.",
    ),
    (
        "KSCRIPT_WATCHER",
        "Internal: the file that `run --watch` keeps locked, so that its program ends when it does.",
    ),
    (
        "KSCRIPT_WITH_SERVE",
        "Internal: set for the worker and the scheduler that `kscript serve` starts, which end with it.",
    ),
    (
        "KSCRIPT_WORKER_HELPER",
        "Internal: set for the processes that `kscript worker --workers` starts.",
    ),
    #[cfg(debug_assertions)]
    (
        "KSCRIPT_TEST_DENY_WARNINGS",
        "Debug builds only: fails a native build at a warning, for tests.",
    ),
    #[cfg(any(debug_assertions, kscript_socket_test_clock))]
    (
        "KSCRIPT_TEST_SOCKET_CLOCK",
        "Only hosts compiled with kscript_socket_test_clock accept stdin to advance the socket reactor in isolated tests. Ordinary builds ignore this setting.",
    ),
    #[cfg(debug_assertions)]
    (
        "KSCRIPT_TEST_NO_OPT",
        "Debug builds only: 1 builds native programs without rustc optimisation, for tests.",
    ),
];

/// The `kscript.json` fields a package may use.
pub(crate) const SETTINGS: &[(&str, &str)] = &[
    ("schemaVersion", "Always 1."),
    ("name", "The package name, such as kscript/html."),
    ("version", "The package version."),
    ("kind", "app or library."),
    ("main", "The entry file of a project, such as main.kscript."),
    (
        "paths",
        "Folders of the project, by the names libraries declare, such as jobs.",
    ),
    (
        "folders",
        "Folder names a library asks the project to load, such as jobs.",
    ),
    ("exports", "The files and names a library exports."),
    ("parts", "Contract parts of a library, with their digests."),
    ("dependencies", "Packages the code imports."),
    ("devDependencies", "Packages only tests and tools import."),
    ("capabilities", "Reserved. A package must list none."),
    (
        "bundle",
        "Makes a library a list of packages that lib add adds together.",
    ),
    (
        "menu",
        "How a library lists the commands that are there only with it.",
    ),
    (
        "check",
        "The levels of the warnings of `kscript check`, the standard they start from, and imports it warns about under ban.",
    ),
    (
        "log",
        "The level and format of the log of kscript run and serve. An environment can set its own.",
    ),
    (
        "repositories",
        "The git repositories whose packages `lib add` finds by name. `kscript lib repo` writes it.",
    ),
    (
        "agents",
        "Markdown files whose text kscript agents puts in the assistants' guide.",
    ),
    (
        "fmt",
        "How kscript fmt lays out the files: indent, width, lineEndings and exclude.",
    ),
    (
        "test",
        "What kscript test does when not told: paths, workers and the timeout of one test.",
    ),
    (
        "http",
        "HTTP header, cookie domain and redirect origin values the application allows, its public origin, and the port it listens on.",
    ),
    (
        "allowPlainHttp",
        "Bucket names or exact origins that the application's provider may ask without TLS. Up to 32, no wildcard. An application only.",
    ),
    (
        "settings",
        "Values for the settings block of the application. Never a secret.",
    ),
    (
        "environments",
        "Named environments, each with its own settings, origin, port and default mark.",
    ),
    (
        "commands",
        "Commands the package provides to `kscript run`.",
    ),
    (
        "kscript",
        "In a library, the compiler range it needs. In a project, the release or series that runs it, from kscript version pin.",
    ),
    (
        "app",
        "The name, version, id, icon, files and rights of a packaged desktop app.",
    ),
    (
        "build",
        "The files that a built program carries, as build.files.",
    ),
];

fn commands() -> Vec<Value> {
    let summaries = crate::help::summaries();
    crate::COMMANDS
        .iter()
        .map(|&name| {
            let summary = summaries
                .iter()
                .find(|(n, _)| *n == name)
                .map_or("", |(_, s)| *s);
            let usage = crate::help::topic(name).unwrap_or("");
            json!({"name": name, "summary": summary, "usage": usage})
        })
        .collect()
}

fn errors() -> Vec<Value> {
    include_str!(concat!(env!("OUT_DIR"), "/errors.tsv"))
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(code, message)| json!({"code": code, "message": message}))
        .collect()
}

fn flags() -> Vec<String> {
    let mut found = std::collections::BTreeSet::new();
    // `fmt` is a program of its own in the complete build.
    for command in crate::COMMANDS.iter().chain(&["fmt"]) {
        #[cfg(all(feature = "host", feature = "ide"))]
        let more = crate::help::developer(command);
        #[cfg(not(all(feature = "host", feature = "ide")))]
        let more = "";
        for word in [crate::help::topic(command).unwrap_or(""), more]
            .join(" ")
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        {
            if word.len() > 2 && word.starts_with("--") {
                found.insert(word.to_owned());
            }
        }
    }
    for word in [
        "--ansi",
        "--no-ansi",
        "--env",
        "--json",
        "--help",
        "--version",
    ] {
        found.insert(word.to_owned());
    }
    found.into_iter().collect()
}

/// Everything generated from code, for the renderer and for CI.
pub(crate) fn reference() -> Result<Value> {
    Ok(json!({
        "schemaVersion": 1,
        "version": env!("CARGO_PKG_VERSION"),
        "language": crate::frontend::catalog(),
        "errors": errors(),
        "environment": ENVIRONMENT.iter().map(|(n, s)| json!({"name": n, "summary": s})).collect::<Vec<_>>(),
        "settings": SETTINGS.iter().map(|(n, s)| json!({"name": n, "summary": s})).collect::<Vec<_>>(),
        "commands": commands(),
        "flags": flags(),
    }))
}

/// Heading text of a chapter outside fenced code, for search and the title.
pub(crate) fn headings(text: &str) -> Vec<(usize, String)> {
    let mut fenced = false;
    let mut found = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if !fenced && let Some(rest) = line.strip_prefix('#') {
            let level = 1 + rest.chars().take_while(|&c| c == '#').count();
            let title = rest.trim_start_matches('#');
            if level <= 6 && title.starts_with(' ') {
                found.push((level, title.trim().to_owned()));
            }
        }
    }
    found
}
