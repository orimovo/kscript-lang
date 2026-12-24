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

/// Set by an explicit production environment, which never downloads.
static OFFLINE: AtomicBool = AtomicBool::new(false);

pub(crate) fn offline() {
    OFFLINE.store(true, Relaxed);
}

/// The name of this system in the catalogue.
fn target() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        _ => "",
    }
}

fn refused(code: &str, message: &str, help: String) -> serde_json::Value {
    let mut refusal = diagnostic(code, message);
    refusal["help"] = help.into();
    refusal
}

fn by_hand(name: &str) -> String {
    format!("give the program with --service {name}=PATH")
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
        let path = found(&Catalogue::load()?, name, &crate::global_root()?)?;
        let path = path.to_str().ok_or_else(|| kept(name))?;
        flags.extend(["--service".to_owned(), format!("{given}{path}")]);
    }
    Ok(flags)
}

fn kept(name: &str) -> serde_json::Value {
    refused(
        "KS_PROGRAM",
        "The window program could not be kept in the KScript home",
        format!("Check that folder, or {}", by_hand(name)),
    )
}

/// The program below `home`, after its digest was checked. It is fetched when
/// it is not there.
fn found(catalogue: &Catalogue, name: &str, home: &Path) -> Result<PathBuf> {
    let entry = catalogue.program(name, target());
    let Some(file) = entry.and_then(|entry| File::named(entry, LIMIT)) else {
        return Err(refused(
            "KS_PROGRAM",
            "This library release has no window program for this system",
            format!(
                "Build desktop/ of kscript-libraries with cargo and {}",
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
        return Err(diagnostic(
            "KS_CATALOG",
            "The window program is not the one that the library catalogue names. It was not started. Run the command again to get it again.",
        ));
    }
    if OFFLINE.load(Relaxed) {
        return Err(refused(
            "KS_PROGRAM",
            "A production run downloads no window program",
            format!("Get it from {} and {}", file.page(), by_hand(name)),
        ));
    }
    let size = file.size.div_ceil(1_000_000);
    eprintln!(
        "Getting the KScript window program for {} ({size} MB)",
        target()
    );
    let Some(bytes) = file.download(SECONDS) else {
        return Err(refused(
            "KS_PROGRAM",
            "The window program could not be downloaded",
            format!(
                "Check the network, or get it from {} and {}",
                file.page(),
                by_hand(name)
            ),
        ));
    };
    keep(&folder, &path, &file, &bytes).map_err(|()| kept(name))?;
    match checked(&path, &file) {
        true => Ok(path),
        false => Err(kept(name)),
    }
}

fn checked(path: &Path, file: &File) -> bool {
    let regular = |m: fs::Metadata| m.is_file() && m.len() == file.size as u64;
    fs::symlink_metadata(path).is_ok_and(regular)
        && fs::read(path).is_ok_and(|bytes| format!("{:x}", Sha256::digest(bytes)) == file.hash)
}

/// The name appears once all of it is there, so two starts at a time are safe.
fn keep(folder: &Path, path: &Path, file: &File, bytes: &[u8]) -> std::result::Result<(), ()> {
    if bytes.len() != file.size || format!("{:x}", Sha256::digest(bytes)) != file.hash {
        return Err(());
    }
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

/// The option that gives the right a host call lacked.
fn option(call: &str) -> Option<&'static str> {
    Some(match call {
        "hostRead" | "hostReadBytes" | "hostStat" | "hostList" => "--read FOLDER",
        "hostWrite" | "hostCreateFolder" | "hostCopy" => "--write FOLDER",
        "hostReplace" | "hostAppend" | "hostMove" | "hostDelete" | "hostServiceReplace" => {
            "--edit FOLDER"
        }
        "hostExchange" | "hostRedisRead" => "--connect ADDRESS",
        "hostService" | "hostServiceRead" | "hostServiceBytes" => "--service PROGRAM",
        "hostProcess" => "--exec PROGRAM",
        "hostEnv" => "--read-env NAME",
        _ => return None,
    })
}

/// Failures inside a handler read as those that end a program.
pub(crate) fn explain(compiled: &Rc<Compiled>) {
    let compiled = Rc::clone(compiled);
    crate::own::explain(move |code, message, places| {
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
        });
        if let Some(option) = call.filter(|_| code == "KS_GRANT").and_then(option) {
            error["help"] = format!("Run it again with {option}").into();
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
        // Other bytes are never kept.
        assert!(keep(&folder, &path, &file, b"another one").is_err());
        assert!(!path.exists());
        keep(&folder, &path, &file, bytes).unwrap();
        assert_eq!(found(&catalogue, "desktop", &home).unwrap(), path);
        // Nor started, when they get there some other way.
        fs::write(&path, b"changed one").unwrap();
        let error = found(&catalogue, "desktop", &home).unwrap_err();
        assert_eq!(error["code"], "KS_CATALOG");
        assert!(!path.exists());
        #[cfg(unix)]
        {
            let real = home.join("real");
            fs::write(&real, bytes).unwrap();
            std::os::unix::fs::symlink(&real, &path).unwrap();
            let error = found(&catalogue, "desktop", &home).unwrap_err();
            assert_eq!(error["code"], "KS_CATALOG");
        }
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_missing_program_says_how_to_give_one() {
        let home = Path::new("/nowhere");
        for programs in [json!({}), json!({"desktop":{"other-system":{}}})] {
            let error = found(&Catalogue::with(programs), "desktop", home).unwrap_err();
            assert_eq!(error["code"], "KS_PROGRAM");
            let help = error["help"].as_str().unwrap();
            assert!(help.contains("--service desktop="), "{help}");
        }
        offline();
        let error = found(&catalogue(b"x"), "desktop", home).unwrap_err();
        assert_eq!(error["code"], "KS_PROGRAM");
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
