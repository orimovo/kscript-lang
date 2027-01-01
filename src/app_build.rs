//! `kscript build --app`: a script with windows as something a person opens with
//! a double click. This puts the program into the runtime of each system. The
//! window program makes the app around it, and knows the settings in the `app`
//! of `kscript.json`.
use crate::{
    Result, backend,
    catalogue::Catalogue,
    diagnostic, global_root, image,
    json::json,
    modules,
    own::Own,
    programs::{self, found, target},
    releases, terminal, usage,
    values::Val,
    vm::{Op, Program},
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

const RUNTIME: usize = 32 * 1024 * 1024;
const SECONDS: u32 = 600;

#[derive(Default)]
struct Asked {
    out: Option<PathBuf>,
    targets: Vec<String>,
    window: Option<PathBuf>,
    services: Option<PathBuf>,
    /// A folder with the programs of releases, for a computer without a network.
    parts: Option<PathBuf>,
    locked: bool,
    runtime: Option<PathBuf>,
}

fn asked(options: &[String]) -> Option<Asked> {
    let mut asked = Asked::default();
    let mut app = false;
    let mut options = options.iter();
    while let Some(option) = options.next() {
        match option.as_str() {
            "--app" if !app => {
                app = true;
                continue;
            }
            "--locked" if !asked.locked => {
                asked.locked = true;
                continue;
            }
            _ => {}
        }
        let value = options
            .next()
            .filter(|v| !v.is_empty() && !v.starts_with('-'))?;
        let path = |given: &str| std::path::absolute(given).ok();
        let place = match option.as_str() {
            "--out" => &mut asked.out,
            "--parts" => &mut asked.parts,
            "--runtime" => &mut asked.runtime,
            "--service" => match value.strip_prefix("desktop=") {
                Some(window) => {
                    if asked.window.replace(path(window)?).is_some() {
                        return None;
                    }
                    continue;
                }
                None => &mut asked.services,
            },
            "--target" if asked.targets.is_empty() => {
                asked.targets = value.split(',').map(str::to_owned).collect();
                continue;
            }
            _ => return None,
        };
        if place.replace(path(value)?).is_some() {
            return None;
        }
    }
    Some(asked)
}

fn failed(message: &str) -> Value {
    diagnostic("KS_APP", message)
}

pub fn run(file: &str, options: &[String], dev: bool, human: bool) -> Result<()> {
    let asked = asked(options).ok_or_else(usage)?;
    if let Some(out) = &asked.runtime {
        // For a release: what a build on another system puts a program into.
        return fs::write(out, backend::PACKAGED)
            .map_err(|_| failed("The runtime could not be written"));
    }
    let here = target();
    if here.is_empty() {
        return Err(failed("Apps cannot be built on this system"));
    }
    let all = |first| modules::mistakes::program(first, Path::new(file), dev);
    let loaded = modules::load(Path::new(file), dev).map_err(all)?;
    modules::lock_auto(&loaded, asked.locked)?;
    let root = loaded[0].project.root.clone();
    let settings = fs::read_to_string(root.join("kscript.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&crate::jsonc::plain(text)).ok())
        .map_or(Value::Null, |mut manifest| manifest["app"].take());
    let rights = settings["rights"].clone();
    let carried = crate::built_files::carried(&root)?;
    // It goes into the app, where everybody who gets it can read it.
    if let Some(given) = rights["service"].as_str() {
        crate::built_files::one(&root, "\"service\" in \"rights\"", given)?;
    }
    let program = crate::image(&loaded, &all, carried.pack.len())?;
    if !matches!(program.kind, image::Kind::Own) {
        return Err(failed(
            "This script opens no window. Build it without --app",
        ));
    }
    let missing = missing(&crate::compiler::compile(&loaded)?.program, &rights);
    // macOS names it through a link, which no program may be started through.
    let work = fs::canonicalize(std::env::temp_dir())
        .ok()
        .and_then(|folder| backend::Workspace::new(&folder).ok())
        .ok_or_else(|| failed("The folder for temporary files cannot be used"))?;
    let parts = Parts {
        asked: &asked,
        work: &work.0,
        home: global_root()?,
    };
    let own = parts.part("desktop", here)?;
    let packer = parts.starts(&own)?;
    let mut targets = asked.targets.clone();
    if targets.is_empty() {
        targets.push(here.to_owned());
    }
    let mut made = vec![];
    for target in &targets {
        // It becomes the name of a file below.
        if !target
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(usage());
        }
        let file = parts.work.join(format!("program-{target}"));
        fs::write(&file, parts.program(&program.bytes, &carried.pack, target)?)
            .map_err(|_| failed("The program could not be written"))?;
        let service = rights["service"].is_string();
        let service = service
            .then(|| parts.part("services", target))
            .transpose()?;
        let out = asked.out.clone().unwrap_or_else(|| root.join("dist"));
        let request = json!({
            "app":settings,"root":root,"main":loaded[0].path,"target":target,
            "out":folder(out, &targets, target),
            "program":file,"window":parts.part("desktop", target)?,"service":service
        });
        let mut notes = pack(&packer, &request)?;
        let path = usual(&notes.remove(0)).to_owned();
        notes.extend(carried.lines());
        for line in &missing {
            notes.push(line.clone());
        }
        if human {
            println!("{}", terminal::clean(&shown(&path)));
            for note in &notes {
                println!("  {}", terminal::clean(note));
            }
        }
        made.push(json!({"path":path,"target":target,"notes":notes}));
    }
    if !human {
        println!("{}", json!({"schemaVersion":1,"result":{"apps":made}}));
    }
    Ok(())
}

/// Where one system's app goes. Two systems give an app the same name, so
/// several of them get a folder each.
fn folder(out: PathBuf, targets: &[String], target: &str) -> PathBuf {
    if targets.len() > 1 {
        out.join(target)
    } else {
        out
    }
}

/// The usual form of a path on a drive. Windows gives the long form for a real
/// path, and other programs refuse that: PowerShell reads no icon through it.
fn usual(path: &str) -> &str {
    path.strip_prefix(r"\\?\")
        .filter(|rest| rest.as_bytes().get(1) == Some(&b':'))
        .unwrap_or(path)
}

/// From here, when it is below here.
fn shown(path: &str) -> String {
    let here = std::env::current_dir().and_then(fs::canonicalize).ok();
    let below = here.as_deref().and_then(Path::to_str).and_then(|here| {
        let below = Path::new(path).strip_prefix(usual(here)).ok()?;
        Some(below.display().to_string())
    });
    below.unwrap_or_else(|| path.to_owned())
}

/// The window program makes the app. What is wrong with it is said there.
fn pack(packer: &Path, request: &Value) -> Result<Vec<String>> {
    let gone = || {
        failed(
            "The window program did not answer. Give one of the same release with --service desktop=PATH",
        )
    };
    let mut own = Own::default();
    let path = packer.to_str().ok_or_else(gone)?;
    own.grant(&format!("desktop={path}")).map_err(|_| gone())?;
    let text = |text: &str| Val::Str(text.into());
    let fields = [text("app.pack"), text(&request.to_string())];
    let fields = Val::List(crate::gc::Shared::new(fields.into()));
    let answer = own
        .call("desktop", &fields, true, None)
        .map_err(|_| gone())?;
    let Val::Map(answer) = answer else {
        return Err(gone());
    };
    let Some(Val::List(values)) = answer.get("values") else {
        return Err(gone());
    };
    let mut values = values.iter().filter_map(|value| match value {
        Val::Str(text) => Some(text.to_string()),
        _ => None,
    });
    match values.next().as_deref() {
        Some("done") => Ok(values.collect()),
        Some("refused") => Err(failed(&values.next().unwrap_or_default())),
        _ => Err(gone()),
    }
}

/// What the script can ask for and the app has no right to.
fn missing(program: &Program, rights: &Value) -> Vec<String> {
    let mut calls = BTreeSet::new();
    for (body, reached) in program.bodies.iter().zip(program.reachable()) {
        if reached {
            for op in &body.ops {
                if let Op::Host(k) = *op {
                    calls.extend(programs::options(&program.strings[k]));
                }
            }
        }
    }
    lacking(calls, rights)
        .map(|name| match name {
            // "rights" cannot give it.
            "app-data" => "Careful: a part of the script needs --app-data, which no app gets. The folder of the app is \"edit\": \"data\" in \"rights\"".into(),
            _ => format!("Careful: a part of the script needs the right \"{name}\", which \"rights\" in \"app\" does not give"),
        })
        .collect()
}

/// The names of the rights behind these options that the app does not have.
fn lacking<'a>(
    options: impl IntoIterator<Item = &'a str>,
    rights: &Value,
) -> impl Iterator<Item = &'a str> {
    options.into_iter().filter_map(|option| {
        let flag = option.trim_start_matches("--").split(' ').next()?;
        let name = if flag == "read-env" { "env" } else { flag };
        let edits = name == "write" && !rights["edit"].is_null();
        (rights[name].is_null() && !edits).then_some(name)
    })
}

struct Parts<'a> {
    asked: &'a Asked,
    work: &'a Path,
    home: PathBuf,
}

impl Parts<'_> {
    /// A program of the library release, for one system.
    fn part(&self, name: &str, system: &str) -> Result<PathBuf> {
        let given = match name {
            "desktop" => &self.asked.window,
            _ => &self.asked.services,
        };
        if let Some(path) = given.as_ref().filter(|_| system == target()) {
            return Ok(path.clone());
        }
        if let Some(folder) = &self.asked.parts {
            let path = folder.join(format!("kscript-{name}-{system}"));
            if path.is_file() {
                return Ok(path);
            }
        }
        found(&Catalogue::load()?, name, system, &self.home)
    }

    /// A copy that this system starts, whatever its name and its mode were.
    fn starts(&self, path: &Path) -> Result<PathBuf> {
        let copy = self
            .work
            .join(format!("packer{}", std::env::consts::EXE_SUFFIX));
        let copied = fs::copy(path, &copy);
        copied.map_err(|_| failed("The window program could not be read"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&copy, fs::Permissions::from_mode(0o700))
                .map_err(|_| failed("The window program could not be read"))?;
        }
        Ok(copy)
    }

    fn program(&self, image: &[u8], files: &[u8], system: &str) -> Result<Vec<u8>> {
        let there;
        let runtime = if system == target() {
            backend::PACKAGED
        } else {
            there = self.runtime(system)?;
            &there
        };
        match backend::filled(runtime, image, files) {
            Some(Ok(program)) => Ok(program),
            Some(Err(most)) => Err(failed(&format!(
                "The script, its packages and its build.files are larger than an app can hold ({} KB)",
                most / 1024
            ))),
            None => Err(failed(&format!(
                "The KScript runtime for {system} is broken"
            ))),
        }
    }

    /// The runtime of the same version for another system. Its digest is in the
    /// list of the release, as for the installer.
    fn runtime(&self, system: &str) -> Result<Vec<u8>> {
        let name = format!("kscript-runtime-{system}");
        if let Some(folder) = &self.asked.parts {
            let path = folder.join(&name);
            if path.is_file() {
                return fs::read(path).map_err(|_| failed("A file of --parts could not be read"));
            }
        }
        let lost = || {
            let mut error = failed(&format!("There is no KScript runtime for {system} here"));
            error["help"] = format!("Each release of KScript has {name}. Check the network, or give its folder with --parts DIR. An app for this system needs none").into();
            error
        };
        if programs::is_offline() {
            return Err(lost());
        }
        let unreached = |why: String| {
            let mut error = lost();
            let help = error["help"].as_str().unwrap_or_default().to_owned();
            error["help"] = format!("{why}. {help}").into();
            error
        };
        let sums = releases::own("SHA256SUMS", 65536, SECONDS).map_err(unreached)?;
        let sums = String::from_utf8(sums).map_err(|_| lost())?;
        let hash = listed(&sums, &name).ok_or_else(lost)?;
        eprintln!("Getting the KScript runtime for {system}");
        let bytes = releases::own(&name, RUNTIME, SECONDS).map_err(unreached)?;
        if format!("{:x}", Sha256::digest(&bytes)) != hash {
            return Err(failed(&format!(
                "The KScript runtime for {system} is not the one its release names"
            )));
        }
        Ok(bytes)
    }
}

/// `kscript build FILE --out PATH --target SYSTEM`: a program for another
/// system, put into that system's runtime of this release. Nothing of the
/// runtime runs here.
pub fn cross(
    image: &[u8],
    files: &[u8],
    out: &Path,
    system: &str,
    folder: Option<PathBuf>,
) -> Result<()> {
    let asked = Asked {
        parts: folder,
        ..Default::default()
    };
    let work = std::env::temp_dir();
    let parts = Parts {
        asked: &asked,
        work: &work,
        home: global_root()?,
    };
    let program = parts.program(image, files, system)?;
    let lost = |_| failed("The program could not be written");
    // A file of this name is not written over.
    let mut file = fs::File::create_new(out).map_err(lost)?;
    std::io::Write::write_all(&mut file, &program).map_err(lost)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(out, fs::Permissions::from_mode(0o755)).map_err(lost)?;
    }
    Ok(())
}

/// The digest of one file, which a list names once.
fn listed<'a>(sums: &'a str, name: &str) -> Option<&'a str> {
    let mut found = sums.lines().filter_map(|line| {
        let (hash, file) = line.split_once("  ")?;
        (file == name).then_some(hash)
    });
    let hash = found.next()?;
    let sound = hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
    (sound && found.next().is_none()).then_some(hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn a_path_is_told_in_its_usual_form() {
        for (long, short) in [
            (r"\\?\D:\a b\Notes", r"D:\a b\Notes"),
            (r"\\?\UNC\server\share", r"\\?\UNC\server\share"),
            (r"D:\a", r"D:\a"),
            ("/tmp/Notes.app", "/tmp/Notes.app"),
        ] {
            assert_eq!(usual(long), short);
        }
        let here = fs::canonicalize(std::env::current_dir().unwrap()).unwrap();
        let below = here.join("dist").join("Notes");
        let below = shown(usual(below.to_str().unwrap()));
        assert_eq!(Path::new(&below), Path::new("dist").join("Notes"));
    }

    #[test]
    fn several_systems_get_a_folder_each() {
        let out = PathBuf::from("dist");
        let targets = ["linux-x64".to_owned(), "windows-x64".to_owned()];
        assert_eq!(folder(out.clone(), &targets[..1], &targets[0]), out);
        for target in &targets {
            assert_eq!(folder(out.clone(), &targets, target), out.join(target));
        }
    }

    #[test]
    fn options_come_in_any_order_and_once() {
        let given = asked(&words(
            "--target linux-x64,macos-x64 --app --service desktop=/w --service /s --locked",
        ))
        .unwrap();
        assert_eq!(given.targets, ["linux-x64", "macos-x64"]);
        assert!(given.locked && given.window.is_some() && given.services.is_some());
        for wrong in [
            "--app --app",
            "--app --out",
            "--app --out --locked",
            "--app --out a --out b",
            "--app --fast",
            "--app --service desktop=a --service desktop=b",
        ] {
            assert!(asked(&words(wrong)).is_none(), "{wrong}");
        }
    }

    #[test]
    fn a_digest_is_listed_once_and_whole() {
        let hash = "a".repeat(64);
        let line = format!("{hash}  kscript-runtime-linux-x64\n");
        assert_eq!(listed(&line, "kscript-runtime-linux-x64"), Some(&*hash));
        assert_eq!(listed(&line, "kscript-runtime-linux"), None);
        assert_eq!(listed(&line.repeat(2), "kscript-runtime-linux-x64"), None);
        assert_eq!(
            listed("ff  kscript-runtime-linux-x64", "kscript-runtime-linux-x64"),
            None
        );
    }

    /// A right without a value is missed like the others.
    #[test]
    fn each_right_that_the_app_lacks_is_told() {
        let lacks = |call, rights: Value| -> Vec<_> {
            lacking(programs::options(call).iter().copied(), &rights).collect()
        };
        let none = Value::Null;
        assert_eq!(lacks("hostApp", none.clone()), ["app-data"]);
        assert_eq!(lacks("hostReadOrNull", none.clone()), ["read"]);
        assert_eq!(lacks("hostEnv", none.clone()), ["env"]);
        assert_eq!(lacks("hostCopy", none), ["read", "write"]);
        let edit = serde_json::json!({"edit": "data"});
        assert_eq!(lacks("hostCopy", edit), ["read"]);
    }
}
