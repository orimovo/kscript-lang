//! Developer starters use the installed catalogue only. Never search the
//! destination for templates, run hooks or invoke a shell during creation.
use crate::json::json;
use crate::{Result, catalogue::Catalogue, compiler, modules};
use serde_json::Value;
use std::{borrow::Cow, fs, io::Write, path::Path};

type Files<'a> = Vec<(String, Cow<'a, str>)>;

macro_rules! template {
    ($name:literal, $file:literal) => {
        (
            $name.into(),
            Cow::Borrowed(include_str!(concat!("starters/", $file))),
        )
    };
}

pub(crate) fn create(kind: &str, root: &Path, dry: bool) -> Result<Value> {
    if root.as_os_str().is_empty() || root.as_os_str().as_encoded_bytes().starts_with(b"-") {
        return Err(crate::usage());
    }
    crate::entry::directory(root.parent().ok_or_else(crate::usage)?)?;
    if kind == "issues" {
        return crate::issues_starter::create(root, dry);
    }
    if dry {
        return Err(crate::usage());
    }
    if kind == "web" {
        return crate::web_starter::create(root);
    }
    let mut manifest: Value =
        serde_json::from_str(include_str!("../examples/starter/kscript.json")).unwrap();
    let entry = "main.kscript";
    let mut files = Files::new();
    let catalogue;
    match kind {
        "app" => files.extend([
            template!("main.kscript", "app/main.kscript"),
            template!("models/user.kscript", "app/user.kscript"),
            template!("user.test.kscript", "app/checks.test.kscript"),
            template!("README.md", "app/README.md"),
        ]),
        "api" | "fullstack" => {
            catalogue = Catalogue::load()?;
            let mut packages = vec!["http", "router", "query"];
            // Earlier catalogues only include the table-based router.
            let blocks = catalogue.file("kscript-routes/kscript.json").is_ok();
            files.extend([
                template!("models/invoice.kscript", "api/invoice.kscript"),
                template!("controllers/invoices.kscript", "api/invoices.kscript"),
            ]);
            if kind == "fullstack" {
                packages.push("html");
                files.push(template!(
                    "_components/invoice.kscript",
                    "fullstack/invoice.kscript"
                ));
            }
            let mut readme = if kind == "api" {
                include_str!("starters/api/README.md").to_owned()
            } else {
                include_str!("starters/fullstack/README.md").to_owned()
            };
            if blocks {
                packages.extend(["web", "middleware", "routes"]);
                if catalogue.file("kscript-policy/kscript.json").is_ok() {
                    packages.push("policy");
                }
                // Routes imports json from its 0.4 line on; earlier catalogues have none.
                if catalogue.file("kscript-json/kscript.json").is_ok() {
                    packages.push("json");
                }
                let web = if kind == "fullstack" {
                    "    routes(\"routes/web.kscript\")\n"
                } else {
                    ""
                };
                files.extend([
                    (
                        "main.kscript".into(),
                        include_str!("starters/api/app.kscript")
                            .replace("{{web}}", web)
                            .into(),
                    ),
                    template!("routes/site.kscript", "api/blocks_site.kscript"),
                    template!("routes/api.kscript", "api/blocks_api.kscript"),
                ]);
                if kind == "fullstack" {
                    files.extend([
                        template!("routes/web.kscript", "fullstack/blocks_web.kscript"),
                        template!("web.test.kscript", "fullstack/blocks.test.kscript"),
                    ]);
                }
                files.push(template!("invoice.test.kscript", "api/blocks.test.kscript"));
                readme.push_str(include_str!("starters/api/blocks.md"));
            } else {
                files.extend([
                    template!("routes/api.kscript", "api/api.kscript"),
                    template!("invoice.test.kscript", "api/checks.test.kscript"),
                ]);
                if kind == "fullstack" {
                    files.extend([
                        template!("routes/web.kscript", "fullstack/web.kscript"),
                        template!("web.test.kscript", "fullstack/checks.test.kscript"),
                    ]);
                }
                if kind == "api" {
                    files.push(template!("main.kscript", "api/main.kscript"));
                } else {
                    files.push(template!("main.kscript", "fullstack/main.kscript"));
                }
            }
            files.push(("README.md".into(), readme.into()));
            for name in packages {
                let path = format!("libraries/kscript-{name}");
                library(&catalogue, name, &path, &mut files)?;
                manifest["dependencies"][format!("kscript/{name}")] = json!({"path":path});
            }
            if blocks {
                manifest["dependencies"]["kscript/routes"]["listen"] = json!(true);
            }
            if !files
                .iter()
                .any(|(path, _)| path == "libraries/kscript-http/src/status.kscript")
            {
                legacy_statuses(&mut files);
            }
        }
        "desktop" => {
            catalogue = Catalogue::load()?;
            let index = catalogue.file("kscript-desktop/src/index.kscript");
            if !index.is_ok_and(|source| source.contains("\nexport fn menu(")) {
                return Err(crate::diagnostic(
                    "KS_CATALOG",
                    "The installed libraries have no windows yet. Run kscript update",
                ));
            }
            library(
                &catalogue,
                "desktop",
                "libraries/kscript-desktop",
                &mut files,
            )?;
            manifest["dependencies"]["kscript/desktop"] =
                json!({"path":"libraries/kscript-desktop"});
            let (name, id) = named(root);
            manifest["app"] =
                json!({"name":name,"version":"1.0.0","id":format!("app.kscript.{id}")});
            for (file, text) in [
                (
                    "main.kscript",
                    include_str!("starters/desktop/main.kscript"),
                ),
                ("README.md", include_str!("starters/desktop/README.md")),
            ] {
                files.push((file.into(), text.replace("{{Name}}", &name).into()));
            }
        }
        _ => return Err(crate::usage()),
    }
    manifest["main"] = json!(entry);
    files.extend(assistant(&manifest));
    let manifest = serde_json::to_string_pretty(&manifest).unwrap() + "\n";
    files.push(("kscript.json".into(), manifest.into()));
    write(root, files, entry)
}

/// What the app is called, and the last part of its id: from its folder.
fn named(root: &Path) -> (String, String) {
    let folder = root.file_name().and_then(|name| name.to_str());
    let words: Vec<_> = folder
        .unwrap_or("")
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let mut name = words.join(" ");
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) || name.len() > 40 {
        return ("Counter".into(), "counter".into());
    }
    let id = words.join("-").to_ascii_lowercase();
    name[..1].make_ascii_uppercase();
    (name, id)
}

// Only adapt our own application templates. Leave installed package bytes
// intact so their reviewed hashes and the resulting lock still match.
fn legacy_statuses(files: &mut Files<'_>) {
    for (path, template) in files.iter_mut() {
        if !path.starts_with("routes/") && !path.ends_with(".test.kscript") {
            continue;
        }
        let base = if path.starts_with("routes/") {
            ".."
        } else {
            "."
        };
        let mut text =
            format!("import \"{base}/constants/status.kscript\" as statusCodes\n{template}");
        for name in ["ok", "notFound", "methodNotAllowed", "unprocessableContent"] {
            text = text.replace(&format!("http.{name}"), &format!("statusCodes.{name}"));
        }
        *template = text.into();
    }
    files.push(template!("constants/status.kscript", "api/status.kscript"));
}

// Package names and destinations are fixed by the starter. Only the
// resolver's validated src/*.kscript contract names may come from data.
pub(crate) fn library<'a>(
    catalogue: &'a Catalogue,
    name: &str,
    destination: &str,
    files: &mut Files<'a>,
) -> Result<()> {
    let invalid = || crate::diagnostic("KS_CATALOG", "Invalid starter manifest");
    let package = format!("kscript-{name}");
    let raw = catalogue.file(&format!("{package}/kscript.json"))?;
    let manifest: Value = serde_json::from_str(raw).map_err(|_| invalid())?;
    if manifest["name"] != format!("kscript/{name}")
        || manifest["kind"] != "library"
        || manifest["exports"]["."] != "src/index.kscript"
    {
        return Err(invalid());
    }
    files.push((format!("{destination}/kscript.json"), raw.into()));
    for part in std::iter::once("src/index.kscript").chain(modules::part_names(&manifest)?) {
        let text = catalogue.file(&format!("{package}/{part}"))?;
        files.push((format!("{destination}/{part}"), text.into()));
    }
    Ok(())
}

/// `.mcp.json` and its line in `AGENTS.md`, when the project selects kscript/mcp.
pub(crate) fn assistant<'a>(manifest: &Value) -> Files<'a> {
    let files = crate::agents::starter(manifest).into_iter();
    files.map(|(name, text)| (name, text.into())).collect()
}

pub(crate) fn occupied() -> Value {
    crate::diagnostic("KS_CREATE", "Use a fresh application directory.")
}

pub(crate) fn write(root: &Path, files: Files<'_>, entry: &str) -> Result<Value> {
    let fail = |_| occupied();
    fs::create_dir(root).map_err(fail)?;
    let mut created = Vec::new();
    let mut dirs = Vec::new();
    let result = (|| {
        for (name, data) in files {
            let path = root.join(&name);
            let mut dir = root.to_path_buf();
            for part in Path::new(&name).parent().unwrap() {
                dir.push(part);
                match fs::create_dir(&dir) {
                    Ok(()) => dirs.push(dir.clone()),
                    Err(e)
                        if e.kind() == std::io::ErrorKind::AlreadyExists
                            && modules::regular(&dir)?.is_dir() => {}
                    Err(e) => return Err(fail(e)),
                }
            }
            let mut file = fs::File::create_new(&path).map_err(fail)?;
            created.push(path);
            file.write_all(data.as_bytes()).map_err(fail)?;
        }
        let graph = modules::load(&root.join(entry), false)?;
        compiler::compile(&graph)?;
        let web = entry == "web.kscript";
        if web {
            // Its lock comes with it.
            modules::lock_auto(&graph, true)?;
        } else {
            modules::lock_program(&graph)?;
        }
        Ok(json!({"directory":root,"entry":entry}))
    })();
    if result.is_err() {
        // Never remove unknown entries or a pre-existing directory.
        for path in created {
            let _ = fs::remove_file(path);
        }
        for dir in dirs.into_iter().rev() {
            let _ = fs::remove_dir(dir);
        }
        let _ = fs::remove_dir(root);
    }
    result
}
