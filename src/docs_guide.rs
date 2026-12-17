//! Data behind `kscript docs`: the guide chapters and the reference tables.
//!
//! Chapters are the repository's own Markdown, embedded so a guide always
//! matches the CLI that shows it. Reference data comes from the compiler and
//! the CLI. `tests/docs_drift.rs` fails when a table or a chapter falls
//! behind the code.
use crate::Result;
use serde_json::{Value, json};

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
    chapter!(
        "security",
        "Language and tools",
        "Security",
        "docs/security.md"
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
        "performance-2026-12-16",
        "Performance",
        "Report · 2026-12-16",
        "docs/performance-2026-12-16.md"
    ),
    chapter!(
        "performance-2026-12-15",
        "Performance",
        "Report · 2026-12-15",
        "docs/performance-2026-12-15.md"
    ),
    chapter!(
        "performance-0.1.5",
        "Performance",
        "Report · 0.1.5",
        "docs/performance-0.1.5.md"
    ),
    chapter!(
        "performance-0.1.4",
        "Performance",
        "Report · 0.1.4",
        "docs/performance-0.1.4.md"
    ),
    chapter!(
        "application-benchmarks",
        "More guides",
        "HTTP issue report comparison, 16 December 2026",
        "docs/application-benchmarks.md"
    ),
    chapter!(
        "conciseness",
        "More guides",
        "How much code does a migration take?",
        "docs/conciseness.md"
    ),
    chapter!(
        "contradictions",
        "More guides",
        "Language contradictions",
        "docs/contradictions.md"
    ),
    chapter!(
        "docs-parity",
        "More guides",
        "`kscript docs` parity with the C# docs",
        "docs/docs-parity.md"
    ),
    chapter!(
        "elegant-blocks",
        "More guides",
        "Elegant library blocks",
        "docs/elegant-blocks.md"
    ),
    chapter!(
        "migration-acceptance",
        "More guides",
        "Can Outcoded and the KScript site switch runtimes?",
        "docs/migration-acceptance.md"
    ),
];

/// Environment variables the CLI reads, each with the build or run context.
pub(crate) const ENVIRONMENT: &[(&str, &str)] = &[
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
        "KSCRIPT_SLOT",
        "Build time: the size class of the standalone image template.",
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
        "KSCRIPT_UPDATE_FORMAT",
        "Internal: the updater passes the output format to its helper.",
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
        "KSCRIPT_UPDATE_VERSION",
        "Internal: the updater passes the running version to its helper.",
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
        "commands",
        "Commands the package provides to `kscript run`.",
    ),
    ("kscript", "The compiler range the package needs."),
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
    for command in crate::COMMANDS {
        for word in crate::help::topic(command)
            .unwrap_or("")
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        {
            if word.len() > 2 && word.starts_with("--") {
                found.insert(word.to_owned());
            }
        }
    }
    for word in ["--env", "--json", "--help", "--version"] {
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
