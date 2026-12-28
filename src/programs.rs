//! What `kscript FILE` adds for a program that opens windows: it finds the
//! window program and checks it, and words what fails inside a handler. The
//! library chooses neither: the program is the one the signed catalogue names.
use crate::{
    Result,
    catalogue::Catalogue,
    codes,
    compiler::Compiled,
    diagnostic,
    releases::File,
    vm::{Fault, Op},
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

const LIMIT: usize = 64 * 1024 * 1024;
const SECONDS: u32 = 600;
const FILE: &str = if cfg!(windows) {
    "KScript.exe"
} else {
    "KScript"
};

/// Set by `--env` or the shell when they name a production environment, which
/// never downloads.
static OFFLINE: AtomicBool = AtomicBool::new(false);

pub(crate) fn offline() {
    OFFLINE.store(true, Relaxed);
}

/// The project's `.env` file can name one too, and is read later.
pub(crate) fn is_offline() -> bool {
    OFFLINE.load(Relaxed) || crate::modules::environment::fetches_nothing()
}

/// The name of this system in the catalogue and in `--target`.
pub(crate) fn target() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "macos-arm64",
        ("macos", "x86_64") => "macos-x64",
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        ("windows", "x86_64") => "windows-x64",
        ("windows", "aarch64") => "windows-arm64",
        _ => "",
    }
}

fn refused(code: &str, message: &str, help: String) -> serde_json::Value {
    let mut refusal = diagnostic(code, message);
    refusal["help"] = help.into();
    refusal
}

fn by_hand(name: &str) -> String {
    match name {
        "services" => "give the program with --service PATH".into(),
        _ => format!("give the program with --service {name}=PATH"),
    }
}

/// What a person calls it.
fn called(name: &str) -> &'static str {
    match name {
        "services" => "services program",
        _ => "window program",
    }
}

/// The flags of the run, with the window program among them.
pub(crate) fn with_program(compiled: &Compiled, extra: &[String]) -> Result<Vec<String>> {
    let mut flags = extra.to_vec();
    for (_, name) in crate::own::OWNERS {
        let given = format!("{name}=");
        let own = |f: &[String]| f[0] == "--service" && f[1].starts_with(&given);
        if !compiled.program.calls_own(name) || extra.windows(2).any(own) {
            continue;
        }
        let path = found(&Catalogue::load()?, name, target(), &crate::global_root()?)?;
        let path = path.to_str().ok_or_else(|| kept(name))?;
        flags.extend(["--service".to_owned(), format!("{given}{path}")]);
    }
    Ok(flags)
}

fn kept(name: &str) -> serde_json::Value {
    refused(
        "KS_WINDOW",
        &format!("The {} could not be kept in the KScript home", called(name)),
        format!("Check that folder, or {}", by_hand(name)),
    )
}

/// The program for a system below `home`, after its digest was checked. It is
/// fetched when it is not there.
pub(crate) fn found(
    catalogue: &Catalogue,
    name: &str,
    target: &str,
    home: &Path,
) -> Result<PathBuf> {
    let called = called(name);
    let entry = catalogue.program(name, target);
    let Some(file) = entry.and_then(|entry| File::named(entry, LIMIT)) else {
        return Err(refused(
            "KS_WINDOW",
            &format!("This library release has no {called} for {target}"),
            format!(
                "Build {name}/ of kscript-libraries with cargo and {}",
                by_hand(name)
            ),
        ));
    };
    let folder = home.join("programs").join(file.hash);
    let path = folder.join(FILE);
    if fs::symlink_metadata(&path).is_ok() {
        if checked(&path, &file) {
            return Ok(path);
        }
        // The next start fetches it again.
        let _ = fs::remove_file(&path);
        return Err(altered(called));
    }
    if is_offline() {
        return Err(refused(
            "KS_WINDOW",
            &format!("A production run downloads no {called}"),
            format!("Get it from {} and {}", file.page(), by_hand(name)),
        ));
    }
    let size = file.size.div_ceil(1_000_000);
    eprintln!("Getting the KScript {called} for {target} ({size} MB)");
    let Some(bytes) = file.download(SECONDS) else {
        return Err(refused(
            "KS_WINDOW",
            &format!("The {called} could not be downloaded"),
            format!(
                "Check the network, or get it from {} and {}",
                file.page(),
                by_hand(name)
            ),
        ));
    };
    stored(&folder, &path, &file, &bytes, name)?;
    Ok(path)
}

fn altered(called: &str) -> serde_json::Value {
    diagnostic(
        "KS_CATALOG",
        &format!(
            "The {called} is not the one that the library catalogue names. It was not started. Run the command again to get it again."
        ),
    )
}

/// Keeps a download. A cut or changed one says so, as its folder is fine.
fn stored(folder: &Path, path: &Path, file: &File, bytes: &[u8], name: &str) -> Result<()> {
    if !is(file, bytes) {
        return Err(altered(called(name)));
    }
    keep(folder, path, bytes).map_err(|()| kept(name))?;
    match checked(path, file) {
        true => Ok(()),
        false => Err(kept(name)),
    }
}

fn is(file: &File, bytes: &[u8]) -> bool {
    bytes.len() == file.size && format!("{:x}", Sha256::digest(bytes)) == file.hash
}

fn checked(path: &Path, file: &File) -> bool {
    let regular = |m: fs::Metadata| m.is_file() && m.len() == file.size as u64;
    fs::symlink_metadata(path).is_ok_and(regular)
        && fs::read(path).is_ok_and(|bytes| is(file, &bytes))
}

/// The name appears once all of it is there, so two starts at a time are safe.
fn keep(folder: &Path, path: &Path, bytes: &[u8]) -> std::result::Result<(), ()> {
    let mut builder = fs::DirBuilder::new();
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        builder.mode(0o700);
        options.mode(0o700);
    }
    builder.recursive(true).create(folder).map_err(drop)?;
    let part = folder.join(format!("{}.part", std::process::id()));
    // From a start with the same number that was cut short.
    let _ = fs::remove_file(&part);
    let done = options
        .write(true)
        .create_new(true)
        .open(&part)
        .and_then(|mut out| out.write_all(bytes))
        .and_then(|()| fs::rename(&part, path));
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done.map_err(drop)
}

/// The options that give the rights of a host call, for a window, `build --app`
/// and `kscript shell`. `src/docs.rs` tests that each call has one.
pub(crate) fn options(call: &str) -> &'static [&'static str] {
    match call {
        "hostRead" | "hostReadBytes" | "hostReadLines" | "hostReadOrNull" | "hostStat"
        | "hostCreated" | "hostList" => &["--read FOLDER"],
        "hostWrite" | "hostCreateFolder" => &["--write FOLDER"],
        "hostCopy" => &["--read FOLDER", "--write FOLDER"],
        "hostReplace" | "hostAppend" | "hostMove" | "hostDelete" => &["--edit FOLDER"],
        "hostExchange" | "hostRedisRead" => &["--connect ADDRESS"],
        "hostService" | "hostServiceRead" | "hostServiceBytes" => &["--service PROGRAM"],
        "hostServiceSave" => &["--service PROGRAM", "--write FOLDER"],
        "hostServiceReplace" => &["--service PROGRAM", "--edit FOLDER"],
        "hostProcess" => &["--exec PROGRAM"],
        "hostEnv" => &["--read-env NAME"],
        "hostApp" => &["--app-data"],
        "hostTemp" | "hostUser" | "hostMachine" => &["--read-computer"],
        _ => &[],
    }
}

/// Failures inside a handler read as those that end a program.
pub(crate) fn explain(compiled: &Rc<Compiled>) {
    let compiled = Rc::clone(compiled);
    crate::own::explain(move |code, message, places, problems| {
        let (&(body, pc), callers) = places.split_first().unwrap_or((&(0, 0), &[]));
        let call = match compiled.program.bodies[body].ops.get(pc) {
            Some(&Op::Host(k)) => Some(&*compiled.program.strings[k]),
            _ => None,
        };
        let mut error = compiled.report(Fault {
            code: code.to_owned(),
            body,
            pc,
            callers: callers.iter().rev().copied().collect(),
            message: message.clone(),
            problems: problems.clone(),
        });
        let options = call.filter(|_| code == "KS_GRANT").map_or(&[][..], options);
        if !options.is_empty() {
            error["help"] = format!("Run it again with {}", options.join(" and ")).into();
        }
        codes::enrich(&mut error);
        let text = |key: &str| error[key].as_str().unwrap_or(code).to_owned();
        let short = match (message, call) {
            (Some(message), _) => message,
            // What to do about it is not the script's to say.
            (None, Some(_)) => format!("{}. {}", text("title"), text("help")),
            (None, None) => text("title"),
        };
        (short, codes::render(&error).trim_end().to_owned())
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::json;

    fn catalogue(bytes: &[u8]) -> Catalogue {
        let hash = format!("{:x}", Sha256::digest(bytes));
        let file =
            json!({"name":"kscript-desktop","tag":"catalog/1.1","size":bytes.len(),"sha256":hash});
        let mut systems = json!({});
        systems[target()] = file;
        Catalogue::with(json!({"desktop": systems}))
    }

    #[test]
    fn a_program_is_checked_at_every_start() {
        let home = std::env::temp_dir().join(format!("kscript-programs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let bytes = b"the program";
        let catalogue = catalogue(bytes);
        let file = File::named(catalogue.program("desktop", target()).unwrap(), LIMIT).unwrap();
        let folder = home.join("programs").join(file.hash);
        let path = folder.join(FILE);
        // Other bytes, or only some of them, are never kept.
        for other in [&b"another one"[..], b"the prog", b""] {
            let error = stored(&folder, &path, &file, other, "desktop").unwrap_err();
            assert_eq!(error["code"], "KS_CATALOG");
            assert!(!path.exists());
        }
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("{}.part", std::process::id())), "cut").unwrap();
        stored(&folder, &path, &file, bytes, "desktop").unwrap();
        assert_eq!(found(&catalogue, "desktop", target(), &home).unwrap(), path);
        // Nor started, when they get there some other way.
        fs::write(&path, b"changed one").unwrap();
        let error = found(&catalogue, "desktop", target(), &home).unwrap_err();
        assert_eq!(error["code"], "KS_CATALOG");
        assert!(!path.exists());
        #[cfg(unix)]
        {
            let real = home.join("real");
            fs::write(&real, bytes).unwrap();
            std::os::unix::fs::symlink(&real, &path).unwrap();
            let error = found(&catalogue, "desktop", target(), &home).unwrap_err();
            assert_eq!(error["code"], "KS_CATALOG");
        }
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_missing_program_says_how_to_give_one() {
        let home = Path::new("/nowhere");
        for programs in [json!({}), json!({"desktop":{"other-system":{}}})] {
            let error = found(&Catalogue::with(programs), "desktop", target(), home).unwrap_err();
            assert_eq!(error["code"], "KS_WINDOW");
            let help = error["help"].as_str().unwrap();
            assert!(help.contains("--service desktop="), "{help}");
        }
        offline();
        let error = found(&catalogue(b"x"), "desktop", target(), home).unwrap_err();
        assert_eq!(error["code"], "KS_WINDOW");
        assert!(error["help"].as_str().unwrap().contains("catalog/1.1"));
    }

    #[test]
    fn an_entry_names_one_file_of_a_release() {
        let mut entry =
            json!({"name":"kscript-desktop","tag":"catalog/30.1","size":9,"sha256":"a".repeat(64)});
        assert!(File::named(&entry, LIMIT).is_some());
        for (field, bad) in [
            ("name", json!("../other")),
            ("name", json!(".other")),
            ("name", json!("a/b")),
            ("name", json!("")),
            ("size", json!(LIMIT + 1)),
            ("size", json!(0)),
            ("sha256", json!("ff")),
            ("sha256", json!("A".repeat(64))),
            ("tag", json!("catalog/30.1/other")),
            ("tag", json!("https://example.invalid")),
        ] {
            let previous = entry[field].take();
            entry[field] = bad;
            assert!(File::named(&entry, LIMIT).is_none(), "{field}");
            entry[field] = previous;
        }
    }
}
