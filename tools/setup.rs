//! Standalone installer built by rustc from the release's prebuilt executables.
//! The downloader verifies the entire setup executable before running it.
#![forbid(unsafe_code)]

#[path = "setup/path.rs"]
mod path;
#[allow(dead_code)]
#[path = "../src/version.rs"]
mod version;

use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::{Duration, Instant},
};

const VERSION: &str = env!("KSCRIPT_VERSION");
const CLI: &str = if cfg!(windows) {
    "kscript.exe"
} else {
    "kscript"
};
const FORMATTER: &str = if cfg!(windows) {
    "kscript-fmt.exe"
} else {
    "kscript-fmt"
};
const STYLES: &str = if cfg!(windows) {
    "kscript-css.exe"
} else {
    "kscript-css"
};
#[cfg(any(not(production), test))]
const SERVICES: &str = if cfg!(windows) {
    "kscript-services.exe"
} else {
    "kscript-services"
};
const CATALOG: &str = "kscript-libraries-v1.json";
const EXTENSION: &str = "kscript-ide.vsix";
// A signed catalogue release adds its index and signature beside it.
const INDEX: &str = "kscript-registry-v1.json";
const SIGNATURE: &str = "kscript-registry-v1.sig";
// The rights of the first-party libraries, which a signed index names. Only the
// developer profile reads it: production has no host support.
const RIGHTS: &str = "kscript-rights-v1.json";
// The lists of the library versions, which a later index names too.
const PACKAGES: &str = "kscript-packages-v1.json";
const WITHDRAWN: &str = "kscript-withdrawn-v1.json";
const RIGHTS_BY_VERSION: &str = "kscript-rights-v2.json";
// Each list with the most that it can be, as src/newest.rs reads them.
const LISTS: [(&str, u64); 4] = [
    (PACKAGES, 4 << 20),
    (WITHDRAWN, 256 << 10),
    (RIGHTS_BY_VERSION, 256 << 10),
    (RIGHTS, 256 << 10),
];
const MARKER: &str = ".kscript-install";
// Only a staged service replacement makes the installed service ours to remove.
const OURS: &[&str] = &[
    MARKER, CLI, FORMATTER, STYLES, EXTENSION, CATALOG, INDEX, SIGNATURE, RIGHTS, PACKAGES,
    WITHDRAWN, RIGHTS_BY_VERSION,
];
#[cfg(not(production))]
const WITH_SERVICES: &[&str] = &[
    MARKER, CLI, FORMATTER, STYLES, EXTENSION, CATALOG, INDEX, SIGNATURE, RIGHTS, PACKAGES,
    WITHDRAWN, RIGHTS_BY_VERSION, SERVICES,
];
const PRODUCTION: bool = cfg!(production);

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn linked(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Also reject junctions and other reparse points.
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    metadata.is_symlink()
}

/// Permit only an absent, empty or managed bin directory. A managed one may
/// hold ordinary files of others, which an upgrade keeps.
fn check_destination(bin: &Path) -> Result<bool> {
    let meta = match bin.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    if linked(&meta) || !meta.is_dir() {
        return Err(format!("Refusing linked or invalid bin directory {}", bin.display()).into());
    }
    let unmanaged = || format!("Refusing to replace unmanaged files in {}", bin.display());
    let mut empty = true;
    let mut marked = false;
    let mut refused = None;
    for entry in fs::read_dir(bin)? {
        let entry = entry?;
        let meta = entry.path().symlink_metadata()?;
        let name = entry.file_name();
        empty = false;
        marked |= name == MARKER;
        if linked(&meta) || !meta.is_file() {
            refused = Some(entry.path());
        }
    }
    if !empty && !marked {
        return Err(unmanaged().into());
    }
    if let Some(path) = refused {
        return Err(format!(
            "Refusing {}: it is a link, a folder or a special file. Move it out of {}, then run setup again.",
            path.display(),
            bin.display()
        )
        .into());
    }
    Ok(true)
}

/// Move a file to a free name, and never replace what has the name. A second
/// name for the file, then the first one goes, keeps its bytes and rights.
fn place(from: &Path, to: &Path) -> io::Result<()> {
    match fs::hard_link(from, to) {
        Ok(()) => waiting(from, || fs::remove_file(from)),
        // Some disks and owners allow no second name.
        Err(_) => take(from, to),
    }
}

/// The same by a rename, which would replace what has the name: hold it first.
fn take(from: &Path, to: &Path) -> io::Result<()> {
    fs::File::create_new(to)?;
    rename(from, to).inspect_err(|_| {
        let _ = fs::remove_file(to);
    })
}

/// Move the files of others from the old folder into the new one. This works
/// while one of them runs.
fn carry(from: &Path, to: &Path, ours: &[&str], moved: &mut Vec<OsString>) -> io::Result<()> {
    // List first: moving entries out of a folder can upset reading it.
    let names = fs::read_dir(from)?
        .map(|entry| Ok(entry?.file_name()))
        .collect::<io::Result<Vec<_>>>()?;
    for name in names {
        if ours.iter().any(|n| name == *n) {
            continue;
        }
        let target = to.join(&name);
        match place(&from.join(&name), &target) {
            Ok(()) => moved.push(name),
            // Our name in other letters, where the file system ignores case.
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists
                    && ours.iter().any(|n| name.eq_ignore_ascii_case(n)) => {}
            Err(e) => {
                let message = format!("Cannot move a file to {} ({e})", target.display());
                return Err(io::Error::other(message));
            }
        }
    }
    Ok(())
}

/// Delete an installation that was set aside: the files that setup installs, one
/// by one, and then the folder. Anything else stays on disk, also what arrives
/// meanwhile, because nothing here deletes a folder with what is in it.
fn remove_previous(previous: &Path, ours: &[&str]) -> io::Result<()> {
    for name in ours {
        let file = previous.join(name);
        match waiting(&file, || fs::remove_file(&file)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    // Waiting empties no folder that holds something of others.
    let theirs = fs::read_dir(previous)?.any(|entry| {
        entry.is_ok_and(|e| !ours.iter().any(|n| e.file_name().eq_ignore_ascii_case(n)))
    });
    if theirs {
        return fs::remove_dir(previous);
    }
    waiting(previous, || fs::remove_dir(previous))
}

// An exclusive directory under the install root keeps renames on one volume
// and prevents concurrent installers from racing during a profile change. A
// lock on a file beside it, which stays for good, says whether the setup that
// made the directory is still alive.
struct Work(PathBuf, #[allow(dead_code)] Option<fs::File>);

const LOCK: &str = ".kscript-setup.lock";
// In the directory of a setup that holds the lock. One without it may be in use
// by the setup of an earlier release, or by the uninstaller.
const OWNER: &str = "owner";

/// Whether something is there that is no link and no junction.
fn plain(at: &Path) -> bool {
    at.symlink_metadata().is_ok_and(|m| !linked(&m))
}

fn present(at: &Path) -> bool {
    at.symlink_metadata().is_ok()
}

/// The lock of this root, or None where the disk has no file locks.
fn hold(root: &Path) -> Result<Option<fs::File>> {
    let path = root.join(LOCK);
    if present(&path) && !(plain(&path) && path.is_file()) {
        return Err(format!("{} is not a file that setup made. Move it away.", path.display()).into());
    }
    let mut options = fs::OpenOptions::new();
    let file = options.write(true).create(true).truncate(false).open(&path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => {
            Err(format!("Another setup is working in {}", root.display()).into())
        }
        Err(fs::TryLockError::Error(_)) => Ok(None),
    }
}

impl Work {
    fn create(root: &Path) -> Result<Self> {
        let path = root.join(".kscript-setup");
        let refused = |why: &dyn std::fmt::Display| {
            format!("Cannot create {} ({why}). After an interrupted setup it can hold your own files beside the previous installation. Look inside and move them out before you delete it.", path.display())
        };
        let lock = hold(root)?;
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            let mut builder = builder;
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
            builder
        };
        let owner = path.join(OWNER);
        match builder.create(&path) {
            Ok(()) => {
                if lock.is_some() {
                    fs::File::create_new(&owner).map_err(|e| refused(&e))?;
                }
            }
            // Only the leftover of a setup that is gone is taken over.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if lock.is_none() || !plain(&path) || !plain(&owner) || !owner.is_file() {
                    return Err(refused(&e).into());
                }
                recover(root, &path).map_err(|e| refused(&e))?;
            }
            Err(e) => return Err(refused(&e).into()),
        }
        Ok(Self(path, lock))
    }
}

/// Whether both names are one file, as a stop in the middle of `place` leaves
/// them.
#[cfg(unix)]
fn one_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (a.symlink_metadata(), b.symlink_metadata()) {
        (Ok(a), Ok(b)) => a.is_file() && a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn one_file(_: &Path, _: &Path) -> bool {
    false
}

/// Ends or takes back what a setup that is no longer alive left in `work`. The
/// steps are those of `replace`, so a stop during them is recovered the same
/// way. Anything that no such stop leaves is refused.
fn recover(root: &Path, work: &Path) -> Result<()> {
    let known = [OWNER, "bin", "previous", "output", "running.exe"];
    for entry in fs::read_dir(work)? {
        let name = entry?.file_name();
        if !known.iter().any(|known| name == *known) {
            return Err(format!("it holds {}", name.to_string_lossy()).into());
        }
    }
    let (bin, previous) = (root.join("bin"), work.join("previous"));
    for at in [&bin, &previous] {
        if present(at) && !(plain(at) && at.is_dir()) {
            return Err(format!("{} is no folder", at.display()).into());
        }
    }
    // Windows: the program that ran the update was moved aside first.
    let running = work.join("running.exe");
    if present(&running) {
        let from = if present(&previous) { &previous } else { &bin };
        match present(&from.join(CLI)) {
            true => discard(&running, || fs::remove_file(&running))?,
            false => rename(&running, &from.join(CLI))?,
        }
    }
    if present(&previous) {
        // Stopped between the two renames, or before anything reached the new
        // folder: the old installation returns.
        if present(&bin) && fs::read_dir(&bin)?.next().is_none() {
            discard(&bin, || fs::remove_dir(&bin))?;
        }
        if !present(&bin) {
            rename(&previous, &bin)?;
        } else if bin.join(MARKER).is_file() {
            // Stopped after them: the files of others still have to follow.
            #[cfg(not(production))]
            let ours = match present(&bin.join(SERVICES)) {
                true => WITH_SERVICES,
                false => OURS,
            };
            #[cfg(production)]
            let ours = OURS;
            for entry in fs::read_dir(&previous)? {
                let name = entry?.file_name();
                if one_file(&previous.join(&name), &bin.join(&name)) {
                    let twice = previous.join(&name);
                    discard(&twice, || fs::remove_file(&twice))?;
                }
            }
            carry(&previous, &bin, ours, &mut Vec::new())?;
            remove_previous(&previous, ours)?;
        } else {
            return Err("bin is not what setup installs".into());
        }
    }
    let (stage, output) = (work.join("bin"), work.join("output"));
    if present(&stage) {
        discard(&stage, || fs::remove_dir_all(&stage))?;
    }
    if present(&output) {
        discard(&output, || fs::remove_file(&output))?;
    }
    Ok(())
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0.join("bin"));
        let _ = fs::remove_file(self.0.join("output"));
        // A failed rollback must leave the previous installation recoverable,
        // and then the mark stays too, so that the next setup can take over.
        // Windows keeps the old program here a little longer, and whoever
        // removes it then removes an empty folder.
        if !present(&self.0.join("previous")) && !present(&self.0.join("failed")) {
            let _ = fs::remove_file(self.0.join(OWNER));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

/// The root, which only its owner may write, whatever the umask: the store
/// below it refuses a folder that a group can write.
fn create_root(root: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o755);
    builder.create(root)
}

fn executable(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = fs::File::create_new(path)?;
    file.write_all(bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn probe(stage: &Path, tool: &str, args: &[&str], environment: &str) -> Result<String> {
    // A file lets the context catalogue exceed the OS pipe buffer while we
    // enforce a deadline. It stays outside the directory being installed.
    let output = stage.with_file_name("output");
    let mut child = Command::new(stage.join(tool))
        .args(args)
        .current_dir(stage)
        .env_remove("KSCRIPT_CATALOG")
        .env("KSCRIPT_HOME", stage)
        .env("KSCRIPT_ENV", environment)
        .stdin(Stdio::null())
        .stdout(fs::File::create(&output)?)
        .spawn()
        .map_err(|e| format!("Cannot run staged {tool} ({e})"))?;
    let start = Instant::now();
    let arg = args.join(" ");
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(format!("Staged {tool} {arg} failed ({status})").into());
            }
            return Ok(fs::read_to_string(output)?);
        }
        if start.elapsed() >= Duration::from_secs(15) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("Staged {tool} {arg} timed out").into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn expected_profile(context: &str) -> bool {
    // The bundled CLI emits compact, sorted JSON. Match each required tool
    // independently so new optional tools can coexist with these profiles.
    let Some((info, tools)) = context.trim_end().rsplit_once(r#""toolLibraries":{"#) else {
        return false;
    };
    let dev = !PRODUCTION;
    info.contains(&format!(r#""host":{dev},"#))
        && tools.ends_with(&format!(
            r#"}},"version":"{VERSION}"}},"schemaVersion":1}}"#
        ))
        && tools.contains(&format!(r#""kscript/fmt":{{"dispatch":{dev}}}"#))
        && tools.contains(&format!(r#""kscript/lsp":{{"linked":{dev}}}"#))
        && tools.contains(&format!(r#""kscript/ide":{{"linked":{dev}}}"#))
        && tools.contains(&format!(r#""kscript/debug":{{"linked":{dev}}}"#))
        && tools.contains(&format!(r#""kscript/mcp":{{"linked":{dev}}}"#))
}

/// The signed `catalog/RUN.ATTEMPT` tag from an index the CLI verified.
/// The signer writes compact JSON with one `"tag"` member.
fn catalogue_tag(index: &str) -> Option<(u64, u64)> {
    let tag = index.split_once(r#""tag":"catalog/"#)?.1.split_once('"')?.0;
    let (run, attempt) = tag.split_once('.')?;
    let pair: (u64, u64) = (run.parse().ok()?, attempt.parse().ok()?);
    (pair.0 > 0 && pair.1 > 0 && format!("{}.{}", pair.0, pair.1) == tag).then_some(pair)
}

/// Refuse a lower signed tag than the installed one, or an unsigned
/// catalogue in place of a signed one. The same tag may be reinstalled.
fn check_rollback(bin: &Path, verified: Option<&str>) -> Result<()> {
    let installed = match fs::read_to_string(bin.join(INDEX)) {
        Ok(text) => Some(catalogue_tag(&text).ok_or("Invalid installed catalogue index")?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let staged = match verified {
        Some(tag) => Some(
            catalogue_tag(&format!(r#""tag":"{tag}""#)).ok_or("Unexpected catalogue tag")?,
        ),
        None => None,
    };
    match (installed, staged) {
        (Some(old), Some(new)) if new < old => Err("Refusing an older library catalogue".into()),
        (Some(_), None) => Err("Refusing an unsigned library catalogue".into()),
        _ => Ok(()),
    }
}

fn verify(stage: &Path) -> Result<Option<String>> {
    if probe(stage, CLI, &["--version"], "prod")?.trim() != format!("kscript {VERSION}") {
        return Err("Unexpected KScript version".into());
    }
    if !expected_profile(&probe(stage, CLI, &["context"], "prod")?) {
        return Err("Unexpected KScript build profile".into());
    }
    let sample = "smoke.kscript";
    fs::write(stage.join(sample), "echo 21+21")?;
    // A project of its own, or it would belong to the user's one around it.
    let project = stage.join("kscript.json");
    fs::write(&project, r#"{"schemaVersion":1}"#)?;
    if probe(stage, CLI, &[sample], "prod")?.trim() != "42" {
        return Err("Unexpected KScript script result".into());
    }
    fs::remove_file(project)?;
    #[cfg(not(production))]
    if probe(stage, FORMATTER, &["--stdout", sample], "dev")
        .map_err(|e| format!("Verifying formatter failed: {e}"))?
        .trim()
        != r#"{"result":{"formatted":"echo 21 + 21"},"schemaVersion":1}"#
    {
        return Err("Unexpected KScript formatter result".into());
    }
    #[cfg(not(production))]
    if probe(stage, STYLES, &["--version"], "dev")
        .map_err(|e| format!("Verifying kscript-css failed: {e}"))?
        .trim()
        != format!("kscript-css {VERSION}")
    {
        return Err("Unexpected kscript-css version".into());
    }
    #[cfg(not(production))]
    let tag = probe(stage, CLI, &["--verify-libraries"], "dev")?;
    #[cfg(production)]
    let tag = String::new();
    fs::remove_file(stage.join(sample))?;
    let tag = tag.trim();
    Ok((!tag.is_empty()).then(|| tag.to_owned()))
}

/// Windows refuses to move or delete a file, or a directory holding one, while
/// another process has it open. Scanners do that briefly to a just-run
/// executable, so wait for them. A lock that stays still fails the install.
fn waiting(path: &Path, mut step: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let start = Instant::now();
    let mut delay = Duration::from_millis(10);
    loop {
        match step() {
            // Access denied, sharing violation and a deletion still pending.
            Err(e)
                if cfg!(windows)
                    && matches!(e.raw_os_error(), Some(5 | 32 | 145))
                    && start.elapsed() < Duration::from_secs(10) =>
            {
                // Say so before waiting: stopping mid-swap leaves a manual restore.
                if delay == Duration::from_millis(10) {
                    // eprintln would panic on a closed stderr and skip the rollback.
                    let _ = writeln!(
                        io::stderr(),
                        "Waiting for another process to release {}. Do not stop setup.",
                        path.display()
                    );
                }
                std::thread::sleep(delay);
                delay = (delay * 2).min(Duration::from_millis(500));
            }
            result => return result,
        }
    }
}

/// Remove what is there, waiting as above. A deletion that was pending can
/// end while we wait, and then there is nothing left to do.
fn discard(path: &Path, step: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    match waiting(path, step) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    waiting(from, || fs::rename(from, to))
}

fn replace(bin: &Path, stage: &Path, ours: &[&str]) -> Result<()> {
    let previous = stage.with_file_name("previous");
    let upgrading = check_destination(bin)?;
    if upgrading {
        rename(bin, &previous).map_err(|e| {
            format!(
                "Cannot move aside {} ({e}). Stop programs that run from this folder, then run setup again.",
                bin.display()
            )
        })?;
        // The move can wait on a lock, and `previous` is deleted below, so
        // check again what was actually moved.
        if let Err(error) = check_destination(&previous) {
            rename(&previous, bin).map_err(|e| {
                format!("{error}. Restore {} to {} ({e}).", previous.display(), bin.display())
            })?;
            // Name the file where the user finds it again.
            check_destination(bin)?;
            return Err(error);
        }
    }
    if let Err(error) = rename(stage, bin) {
        if upgrading && let Err(restore) = rename(&previous, bin) {
            return Err(format!(
                "Upgrade failed ({error}). Rollback failed ({restore}). Restore {} to {}.",
                previous.display(),
                bin.display()
            )
            .into());
        }
        return Err(format!("Cannot install into {} ({error})", bin.display()).into());
    }
    if upgrading {
        let mut moved = Vec::new();
        if let Err(error) = carry(&previous, bin, ours, &mut moved) {
            // The new folder held files that others could reach. It goes
            // aside, never back into the staging folder that gets deleted.
            let failed = stage.with_file_name("failed");
            for name in &moved {
                // One that cannot go back, as its name is taken now, stays in
                // the folder that is set aside.
                let _ = place(&bin.join(name), &previous.join(name));
            }
            rename(bin, &failed)
                .and_then(|()| rename(&previous, bin))
                .map_err(|restore| {
                    format!(
                        "Upgrade failed ({error}). Rollback failed ({restore}). {} holds your own files and KScript. Move them back to {} before you delete it.",
                        previous.parent().unwrap_or(&previous).display(),
                        bin.display()
                    )
                })?;
            let mut message = format!(
                "Cannot keep the other files in {} ({error}).",
                bin.display()
            );
            if remove_previous(&failed, ours).is_err() {
                message += &format!(
                    " Some of your files are in {}. Move them out before you delete it.",
                    failed.display()
                );
            }
            return Err(message.into());
        }
        remove_previous(&previous, ours).map_err(|e| {
            format!(
                "KScript was installed. Could not remove {} ({e}). Your own files can be in it. Move them to {} before you delete it.",
                previous.display(),
                bin.display()
            )
        })?;
    }
    Ok(())
}

#[cfg(windows)]
fn replace_running(bin: &Path, stage: &Path, ours: &[&str]) -> Result<()> {
    // Windows allows renaming a mapped image but won't unlink it until
    // the updater exits. Keep it outside both directories being swapped.
    let cli = bin.join(CLI);
    let running = stage.with_file_name("running.exe");
    rename(&cli, &running).map_err(|e| format!("Cannot move aside {} ({e})", cli.display()))?;
    if let Err(error) = replace(bin, stage, ours) {
        // If rollback failed too, keep the original image with the backup.
        let backup = stage.with_file_name("previous").join(CLI);
        let restore = if bin.is_dir() && !cli.try_exists()? {
            &cli
        } else {
            &backup
        };
        rename(&running, restore)
            .map_err(|e| format!("{error}. Restore {} manually ({e}).", running.display()))?;
        return Err(error);
    }
    // The Windows bootstrap finishes cleanup for a still-running CLI.
    let _ = fs::remove_file(running);
    Ok(())
}

fn install_ide(root: &Path) -> Result<()> {
    let cli = root.join("bin").join(CLI);
    for args in [&["lib", "add", "kscript/ide"][..], &["ide", "install"]] {
        let output = Command::new(&cli)
            .args(args)
            .current_dir(root)
            .env("KSCRIPT_HOME", root)
            .env("KSCRIPT_ENV", "dev")
            // Not another release that this computer or the shell chose.
            .env("KSCRIPT_USE", VERSION)
            .stderr(Stdio::inherit())
            .output();
        let error = match output {
            Ok(output) if output.status.success() => {
                // Only suppress the CLI's successful protocol records.
                for line in output.stdout.split_inclusive(|b| *b == b'\n') {
                    let text = line.trim_ascii();
                    if !text.starts_with(br#"{"result":"#)
                        || !text.ends_with(br#","schemaVersion":1}"#)
                    {
                        io::stdout().write_all(line)?;
                    }
                }
                continue;
            }
            Ok(output) => {
                io::stderr().write_all(&output.stdout)?;
                output.status.to_string()
            }
            Err(e) => e.to_string(),
        };
        return Err(format!(
            "kscript {} failed ({error}). The CLI remains installed in {}. Resolve the IDE error and rerun setup with --developer and the same --root.",
            args.join(" "), root.join("bin").display()
        ).into());
    }
    Ok(())
}

#[cfg(test)]
fn install(root: &Path, developer: bool) -> Result<()> {
    install_with(root, developer, None, false, None)
}

#[cfg(not(production))]
fn copy_asset(source: &Path, dest: &Path, limit: u64) -> Result<()> {
    let meta = source.symlink_metadata()?;
    if linked(&meta) || !meta.is_file() || meta.len() == 0 || meta.len() > limit {
        return Err("Expected a bounded, regular library asset".into());
    }
    fs::write(dest, fs::read(source)?)?;
    Ok(())
}

/// Stage the catalogue and editor extension that travel inside this setup.
#[cfg(not(production))]
fn write_catalogue(stage: &Path) -> Result<()> {
    #[cfg(signed_catalogue)]
    {
        fs::write(stage.join(INDEX), include_bytes!(env!("KSCRIPT_RELEASE_INDEX")))?;
        fs::write(stage.join(SIGNATURE), include_bytes!(env!("KSCRIPT_RELEASE_SIGNATURE")))?;
    }
    fs::write(
        stage.join(CATALOG),
        include_bytes!(env!("KSCRIPT_RELEASE_CATALOG")),
    )?;
    fs::write(
        stage.join(EXTENSION),
        include_bytes!(env!("KSCRIPT_IDE_VSIX")),
    )?;
    #[cfg(signed_rights)]
    fs::write(stage.join(RIGHTS), include_bytes!(env!("KSCRIPT_RELEASE_RIGHTS")))?;
    #[cfg(signed_lists)]
    for (name, bytes) in [
        (PACKAGES, &include_bytes!(env!("KSCRIPT_RELEASE_PACKAGES"))[..]),
        (WITHDRAWN, include_bytes!(env!("KSCRIPT_RELEASE_WITHDRAWN"))),
        (RIGHTS_BY_VERSION, include_bytes!(env!("KSCRIPT_RELEASE_RIGHTS_V2"))),
    ] {
        fs::write(stage.join(name), bytes)?;
    }
    Ok(())
}

/// Windows gives no write access to the file of a running program. A scanner
/// holds one only briefly, so this waits less than a swap does: nothing has
/// moved yet, and the answer is to run setup again.
#[cfg(not(production))]
fn in_use(path: &Path) -> bool {
    let start = Instant::now();
    let held = || {
        let open = fs::OpenOptions::new().write(true).open(path);
        cfg!(windows) && open.is_err_and(|e| e.raw_os_error() == Some(32))
    };
    while held() {
        if start.elapsed() > Duration::from_secs(2) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// `kscript-services` comes from the bootstrap, which downloaded and verified
/// it, or else stays as installed. The CLI checks its digest against the signed
/// catalogue before each start. It is not in this setup: `kscript update` of
/// the releases so far refuses a setup over 32 MiB.
#[cfg(not(production))]
fn place_services(
    stage: &Path,
    downloaded: Option<PathBuf>,
    installed: &Path,
) -> Result<&'static [&'static str]> {
    let kept = || {
        let there = installed.symlink_metadata();
        there.is_ok_and(|m| m.is_file() && !linked(&m))
    };
    let carrying = cfg!(windows) && downloaded.is_none();
    let Some(source) = downloaded.or_else(|| kept().then(|| installed.to_owned())) else {
        return Ok(OURS);
    };
    let meta = source.symlink_metadata()?;
    if linked(&meta) || !meta.is_file() || meta.len() == 0 || meta.len() > 128 * 1024 * 1024 {
        return Err("Expected a bounded, regular kscript-services".into());
    }
    let bytes = fs::read(source)?;
    let same = kept() && fs::read(installed)? == bytes;
    // Windows can move a running image, but cannot delete the last name
    // of that image. Carry the checked original with its ACL through the swap.
    if carrying || cfg!(windows) && same {
        return Ok(OURS);
    }
    // Before anything moves: afterwards the old one could not be deleted. A
    // read-only file also hides whether it runs.
    if cfg!(windows) && kept() && !same && installed.metadata()?.permissions().readonly() {
        return Err("kscript-services is read-only. Make it writable, then run setup again. Nothing was changed.".into());
    }
    if kept() && !same && in_use(installed) {
        return Err("Stop the running site first: kscript-services is in use. Nothing was changed.".into());
    }
    executable(&stage.join(SERVICES), &bytes)?;
    Ok(WITH_SERVICES)
}

/// Whether the staged CLI refuses the staged catalogue for its signature.
/// `verify` reports every other fault, which must stop the installation.
#[cfg(signed_catalogue)]
fn foreign_catalogue(stage: &Path) -> bool {
    probe(stage, CLI, &["--verify-libraries"], "dev").is_err()
        && fs::read_to_string(stage.with_file_name("output"))
            .is_ok_and(|reply| reply.contains(r#""code":"KS_CATALOG_SIGNATURE""#))
}

#[cfg(test)]
fn install_with(
    root: &Path,
    developer: bool,
    assets: Option<(PathBuf, PathBuf)>,
    modify_path: bool,
    upgrade_from: Option<&str>,
) -> Result<()> {
    install_over(root, developer, assets, modify_path, upgrade_from, false)
}

/// The last step of a developer setup: the store gets the libraries of the
/// installed catalogue, from the bundle that the bootstrap downloaded, or else
/// from the one this setup carries beside its own catalogue. The bundle goes to
/// the installed `kscript` on its standard input, so that a stop here leaves
/// nothing behind. An upgrade leaves this to `kscript update`.
#[cfg(not(production))]
fn fill_store(root: &Path, downloaded: Option<PathBuf>, carried: bool) -> Result<()> {
    let bundle: std::borrow::Cow<'_, [u8]> = match downloaded {
        Some(path) => {
            let plain = path.symlink_metadata().is_ok_and(|m| {
                m.is_file() && !linked(&m) && m.len() <= 32 * 1024 * 1024
            });
            match plain.then(|| fs::read(&path)) {
                Some(Ok(bytes)) => bytes.into(),
                _ => {
                    println!("The libraries could not be read. They come on first use or with kscript update.");
                    return Ok(());
                }
            }
        }
        #[cfg(signed_bundle)]
        None if carried => include_bytes!(env!("KSCRIPT_RELEASE_BUNDLE"))[..].into(),
        None => {
            let _ = carried;
            return Ok(());
        }
    };
    let mut child = Command::new(root.join("bin").join(CLI))
        .arg("--fill-store")
        .current_dir(root)
        .env("KSCRIPT_HOME", root)
        .env("KSCRIPT_ENV", "dev")
        .env("KSCRIPT_USE", VERSION)
        .env_remove("KSCRIPT_CATALOG")
        .stdin(Stdio::piped())
        .spawn()?;
    // One that stops before it has read all says why itself.
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(&bundle);
    }
    match child.wait() {
        Ok(status) if status.success() => Ok(()),
        _ => Err(format!(
            "KScript is installed in {}, but its libraries were not put in the store: see the message above.",
            root.join("bin").display()
        )
        .into()),
    }
}

/// `again` lets an upgrade put the installed release back. Nothing else is
/// different: an older setup is refused with or without it.
fn install_over(
    root: &Path,
    developer: bool,
    assets: Option<(PathBuf, PathBuf)>,
    modify_path: bool,
    upgrade_from: Option<&str>,
    again: bool,
) -> Result<()> {
    if PRODUCTION && assets.is_some() {
        return Err("Production setup cannot install libraries".into());
    }
    let bin = root.join("bin");
    check_destination(&bin)?;
    if upgrade_from.is_none() {
        create_root(root)?;
    }
    let work = Work::create(root)?;
    // Check again under the install lock. An older updater must never
    // replace a newer install or change profiles after a concurrent setup.
    if let Some(old) = upgrade_from {
        let marker = bin.join(MARKER);
        let expected = format!("{old}\n");
        if !check_destination(&bin)?
            || !bin.join(CLI).is_file()
            || [CATALOG, EXTENSION, FORMATTER]
                .iter()
                .any(|name| bin.join(name).is_file() == PRODUCTION)
            || PRODUCTION && bin.join(STYLES).is_file()
            || marker.metadata()?.len() != expected.len() as u64
            || fs::read_to_string(marker)? != expected
            || !(version::Version::parse(VERSION)?
                .compare(&version::Version::parse(old)?)
                .is_gt()
                || again && old == VERSION)
        {
            return Err("Expected an older managed installation of the same profile".into());
        }
    }
    let stage = work.0.join("bin");
    fs::create_dir(&stage)?;
    executable(&stage.join(CLI), include_bytes!(env!("KSCRIPT_CLI")))?;
    #[cfg(not(production))]
    executable(&stage.join(FORMATTER), include_bytes!(env!("KSCRIPT_FMT")))?;
    #[cfg(not(production))]
    executable(&stage.join(STYLES), include_bytes!(env!("KSCRIPT_CSS")))?;
    #[cfg(not(production))]
    let assets = assets.or_else(|| upgrade_from.map(|_| (bin.join(CATALOG), bin.join(EXTENSION))));
    #[cfg(not(production))]
    if let Some((catalog, editor)) = assets {
        copy_asset(&catalog, &stage.join(CATALOG), 16 * 1024 * 1024)?;
        copy_asset(&editor, &stage.join(EXTENSION), 131072)?;
        // The signed index and signature travel together beside the catalogue.
        let index = catalog.with_file_name(INDEX);
        let signature = catalog.with_file_name(SIGNATURE);
        match (index.symlink_metadata(), signature.symlink_metadata()) {
            (Ok(_), Ok(_)) => {
                copy_asset(&index, &stage.join(INDEX), 16384)?;
                copy_asset(&signature, &stage.join(SIGNATURE), 64)?;
            }
            (Err(a), Err(b))
                if a.kind() == io::ErrorKind::NotFound && b.kind() == io::ErrorKind::NotFound => {}
            _ => return Err("Catalogue index and signature must be provided together".into()),
        }
        // A list that the index does not name is read by nobody.
        for (name, limit) in LISTS {
            let list = catalog.with_file_name(name);
            if list.symlink_metadata().is_ok() {
                copy_asset(&list, &stage.join(name), limit)?;
            }
        }
    } else {
        write_catalogue(&stage)?;
    }
    // An update keeps the installed catalogue. One from another publisher, or
    // from before releases were signed, gives way to the one in this release.
    #[cfg(signed_catalogue)]
    if upgrade_from.is_some() && foreign_catalogue(&stage) {
        write_catalogue(&stage)?;
        println!("Replaced the library catalogue: this publisher did not sign the installed one");
    }
    #[cfg(not(production))]
    let ours = place_services(
        &stage,
        env::var_os("KSCRIPT_SETUP_SERVICES").map(PathBuf::from),
        &bin.join(SERVICES),
    )?;
    #[cfg(production)]
    let ours = OURS;
    // What was there and what goes there, to say so once it is installed.
    #[cfg(not(production))]
    let replaced = matches!(
        (fs::read(bin.join(SERVICES)), fs::read(stage.join(SERVICES))),
        (Ok(old), Ok(new)) if old != new
    );
    let tag = verify(&stage)?;
    // Production installs no catalogue, so there is nothing to roll back.
    if !PRODUCTION {
        check_rollback(&bin, tag.as_deref())?;
    }
    // Keep an index only when the staged CLI verified it. An unverified one
    // must never become the next install's rollback baseline.
    if tag.is_none() {
        for name in [INDEX, SIGNATURE].into_iter().chain(LISTS.map(|(name, _)| name)) {
            match fs::remove_file(stage.join(name)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
    }
    fs::write(stage.join(MARKER), format!("{VERSION}\n"))?;
    #[cfg(windows)]
    if upgrade_from.is_some() {
        replace_running(&bin, &stage, ours)?;
    } else {
        replace(&bin, &stage, ours)?;
    }
    #[cfg(not(windows))]
    replace(&bin, &stage, ours)?;
    let profile = if PRODUCTION {
        "production"
    } else {
        "developer"
    };
    println!("Installed KScript {VERSION} ({profile})");
    // Said only now: a setup that fails puts the old one back.
    #[cfg(not(production))]
    if replaced {
        println!("Replaced the kscript-services beside kscript with the one of this release");
    }
    println!("  CLI      {}", bin.join(CLI).display());
    #[cfg(not(production))]
    if !Command::new(bin.join(CLI))
        .arg("--install-default-tools")
        .current_dir(root)
        .env("KSCRIPT_HOME", root)
        .env("KSCRIPT_ENV", "dev")
        .env_remove("KSCRIPT_CATALOG")
        .status()
        .is_ok_and(|s| s.success())
    {
        eprintln!(
            "The CLI is installed but Chrome registration failed. Check the tools directory and run kscript lib add kscript/chrome."
        );
    }
    let activate = path::configure(&bin, modify_path);
    let editor = if developer { install_ide(root) } else { Ok(()) };
    if developer && editor.is_ok() {
        println!("  VS Code  KScript extension installed");
    }
    if let Some(command) = activate {
        println!("\nTo use KScript in this terminal, run\n  {command}");
    }
    editor
}

fn run() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let mut root = None;
    let mut catalog = None;
    let mut editor = None;
    let mut developer = false;
    let mut modify_path = true;
    let mut upgrade_from = None;
    let mut again = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--root") if root.is_none() => {
                let path = args
                    .next()
                    .filter(|s| !s.is_empty() && !s.to_string_lossy().starts_with("--"))
                    .ok_or("--root requires a directory")?;
                root = Some(PathBuf::from(path));
            }
            Some("--catalog") if !PRODUCTION && catalog.is_none() => {
                catalog = Some(PathBuf::from(args.next().ok_or("Expected catalogue path")?))
            }
            Some("--editor") if !PRODUCTION && editor.is_none() => {
                editor = Some(PathBuf::from(args.next().ok_or("Expected editor path")?))
            }
            Some("--production") if PRODUCTION => {}
            Some("--no-modify-path") => modify_path = false,
            Some("--upgrade-from") if upgrade_from.is_none() => {
                let old = args.next().ok_or("Missing previous version")?;
                let profile = if PRODUCTION { "prod" } else { "dev" };
                if args.next().as_deref() != Some(VERSION.as_ref())
                    || args.next().as_deref() != Some(profile.as_ref())
                {
                    return Err("Unexpected installer version or profile".into());
                }
                upgrade_from = Some(old.into_string().map_err(|_| "Invalid previous version")?);
            }
            Some("--again") if upgrade_from.is_some() => again = true,
            Some("--production") => {
                return Err("--production requires the production installer".into());
            }
            Some("--developer") if !PRODUCTION => developer = true,
            Some("--developer") => {
                return Err("--developer requires the developer installer".into());
            }
            Some("-h" | "--help") => {
                let flag = if PRODUCTION {
                    "--production"
                } else {
                    "--developer"
                };
                println!("Usage: kscript-setup [--root DIR] [--no-modify-path] [{flag}]");
                println!("Install KScript {VERSION} in DIR/bin (default ~/.kscript/bin).");
                println!("Use --no-modify-path to skip PATH setup. Custom roots always skip it.");
                if !PRODUCTION {
                    println!(
                        "Use --developer to add kscript/ide and install the editor extension."
                    );
                }
                return Ok(());
            }
            _ => return Err(format!("Unexpected argument {}", arg.to_string_lossy()).into()),
        }
    }
    if developer && env::var("KSCRIPT_ENV").as_deref() == Ok("prod") {
        return Err("--developer is unavailable with KSCRIPT_ENV=prod".into());
    }
    if upgrade_from.is_some()
        && (root.is_none() || developer || catalog.is_some() || editor.is_some())
    {
        return Err("An in-place upgrade requires only a managed root".into());
    }
    let modify_path = modify_path && root.is_none();
    let root = root.unwrap_or_else(|| PathBuf::from("~/.kscript"));
    let root = match root.strip_prefix("~") {
        Ok(relative) => env::home_dir()
            .filter(|home| home.is_absolute())
            .ok_or("Cannot find home directory. Use --root DIR.")?
            .join(relative),
        Err(_) => root,
    };
    let assets = match (catalog, editor) {
        (Some(catalog), Some(editor)) => Some((catalog, editor)),
        (None, None) => None,
        _ => return Err("Catalogue and editor must be provided together".into()),
    };
    let root = std::path::absolute(root)?;
    #[cfg(not(production))]
    let (upgrade, carried) = (upgrade_from.is_some(), assets.is_none());
    install_over(
        &root,
        developer,
        assets,
        modify_path,
        upgrade_from.as_deref(),
        again,
    )?;
    #[cfg(not(production))]
    if !upgrade {
        let downloaded = env::var_os("KSCRIPT_SETUP_BUNDLE").map(PathBuf::from);
        fill_store(&root, downloaded, carried)?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kscript install failed: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Root(PathBuf);

    impl Root {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = env::temp_dir().join(format!(
                "kscript setup '{}' {}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            waiting(&self.0, || fs::remove_dir_all(&self.0)).unwrap();
        }
    }

    /// A CLI built from source has no publisher key, also beside a signed catalogue.
    fn checks_signatures(bin: &Path) -> bool {
        !PRODUCTION
            && probe(bin, CLI, &["--verify-libraries"], "dev").is_ok_and(|tag| !tag.trim().is_empty())
    }

    /// A stop while the store is filled must leave nothing that the next setup
    /// refuses: the step writes no file of its own.
    #[cfg(all(unix, not(production)))]
    #[test]
    fn the_last_step_writes_nothing_that_a_stop_would_leave() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let root = Root::new();
        let bin = root.0.join("bin");
        fs::create_dir_all(&bin)?;
        let bundle = root.0.join("bundle");
        fs::write(&bundle, "libraries")?;
        // It gets the bytes, finds no work folder, and ends as if stopped.
        let stand_in = "#!/bin/sh\nread -r all; test \"$all\" = libraries && test ! -e .kscript-setup && echo seen > seen; kill -INT $$\n";
        fs::write(bin.join(CLI), stand_in)?;
        fs::set_permissions(bin.join(CLI), fs::Permissions::from_mode(0o755))?;
        assert!(fill_store(&root.0, Some(bundle), false).is_err());
        assert!(root.0.join("seen").exists());
        assert!(!root.0.join(".kscript-setup").exists());
        Ok(())
    }

    #[test]
    fn repeat_install_replaces_binaries_and_preserves_settings() -> Result<()> {
        let root = Root::new();
        let bin = root.0.join("bin");
        let manifest = root.0.join("kscript.json");
        fs::write(&manifest, "preserve")?;
        fs::create_dir(&bin)?;
        install(&root.0, false)?;
        fs::write(bin.join(CLI), "old")?;
        fs::write(bin.join(FORMATTER), "old")?;
        install(&root.0, false)?;
        assert_eq!(fs::read_to_string(manifest)?, "preserve");
        assert_eq!(
            fs::read_to_string(bin.join(MARKER))?,
            format!("{VERSION}\n")
        );
        let files = if PRODUCTION { 2 } else { 6 };
        let signed = if checks_signatures(&bin) { 2 } else { 0 };
        let listed = usize::from(cfg!(signed_rights) && signed > 0);
        let versions = if cfg!(signed_lists) && signed > 0 { 3 } else { 0 };
        assert_eq!(fs::read_dir(&bin)?.count(), files + signed + listed + versions);
        assert_eq!(bin.join(FORMATTER).exists(), !PRODUCTION);
        assert_eq!(bin.join(STYLES).exists(), !PRODUCTION);
        assert_eq!(bin.join(EXTENSION).exists(), !PRODUCTION);
        assert_eq!(bin.join(CATALOG).exists(), !PRODUCTION);
        assert!(!root.0.join(".kscript-setup").exists());
        // These installs fetch nothing into a store, and production has none.
        assert!(!root.0.join("store").exists());
        Ok(())
    }

    #[test]
    fn only_asked_for_again_is_the_installed_release_put_back() -> Result<()> {
        let root = Root::new();
        let bin = root.0.join("bin");
        install(&root.0, false)?;
        fs::write(bin.join(CLI), "old")?;
        let over = |old| install_over(&root.0, false, None, false, Some(old), true);
        over(VERSION)?;
        assert_ne!(fs::read(bin.join(CLI))?, b"old");
        fs::write(bin.join(MARKER), "9999.0.0\n")?;
        assert!(over("9999.0.0").is_err());
        Ok(())
    }

    #[test]
    fn upgrade_requires_the_matching_older_installation() -> Result<()> {
        let root = Root::new();
        let bin = root.0.join("bin");
        let upgrade = |old| install_with(&root.0, false, None, false, Some(old));
        assert!(upgrade("0.0.1").is_err());
        assert!(!bin.exists());
        install(&root.0, false)?;
        let marker = bin.join(MARKER);
        fs::write(bin.join(CLI), "old")?;
        assert!(upgrade(VERSION).is_err());
        assert!(upgrade("0.0.1").is_err());
        fs::write(&marker, "9999.0.0\n")?;
        assert!(upgrade("9999.0.0").is_err());
        fs::write(&marker, "0.0.1\n")?;
        if PRODUCTION {
            fs::write(bin.join(FORMATTER), "wrong profile")?;
            assert!(upgrade("0.0.1").is_err());
            fs::remove_file(bin.join(FORMATTER))?;
        } else {
            fs::remove_file(bin.join(FORMATTER))?;
            assert!(upgrade("0.0.1").is_err());
            fs::write(bin.join(FORMATTER), "old")?;
            // An install from before kscript-css upgrades and gains it.
            fs::remove_file(bin.join(STYLES))?;
            // The next test covers a changed catalogue with a signature.
            if cfg!(not(signed_catalogue)) {
                let catalogue = bin.join(CATALOG);
                let mut bytes = fs::read(&catalogue)?;
                fs::write(&catalogue, "corrupt")?;
                assert!(upgrade("0.0.1").is_err());
                bytes.push(b' ');
                fs::write(catalogue, bytes)?;
            }
        }
        fs::create_dir(bin.join("unmanaged"))?;
        assert!(upgrade("0.0.1").is_err());
        fs::remove_dir(bin.join("unmanaged"))?;
        assert_eq!(fs::read_to_string(bin.join(CLI))?, "old");
        let catalogue = fs::read(bin.join(CATALOG)).ok();
        upgrade("0.0.1")?;
        assert_eq!(fs::read_to_string(marker)?, format!("{VERSION}\n"));
        assert_eq!(catalogue, fs::read(bin.join(CATALOG)).ok());
        assert_eq!(bin.join(STYLES).exists(), !PRODUCTION);
        assert!(!root.0.join(".kscript-setup").exists());
        Ok(())
    }

    #[cfg(production)]
    #[test]
    fn production_replaces_a_signed_developer_installation() -> Result<()> {
        let root = Root::new();
        let bin = root.0.join("bin");
        fs::create_dir(&bin)?;
        fs::write(bin.join(MARKER), "0.0.1\n")?;
        fs::write(bin.join(CLI), "old")?;
        fs::write(bin.join(INDEX), r#"{"tag":"catalog/45.1"}"#)?;
        fs::write(bin.join(SIGNATURE), [7; 64])?;
        install(&root.0, false)?;
        assert_eq!(fs::read_dir(&bin)?.count(), 2);
        Ok(())
    }

    #[cfg(signed_catalogue)]
    #[test]
    fn update_replaces_a_catalogue_that_the_publisher_did_not_sign() -> Result<()> {
        let root = Root::new();
        let bin = root.0.join("bin");
        install(&root.0, false)?;
        // tests/signed_catalogue.py runs this with a key.
        if !checks_signatures(&bin) {
            return Ok(());
        }
        let read = |name: &str| fs::read(bin.join(name));
        let released = [CATALOG, EXTENSION, INDEX, SIGNATURE].map(|name| read(name).unwrap());
        let update = || {
            fs::write(bin.join(MARKER), "0.0.1\n")?;
            install_with(&root.0, false, None, false, Some("0.0.1"))
        };
        // Every release up to 0.16.0 left an unsigned catalogue of its own.
        let unsigned = [&released[0][..], b" "].concat();
        fs::write(bin.join(CATALOG), &unsigned)?;
        fs::remove_file(bin.join(INDEX))?;
        fs::remove_file(bin.join(SIGNATURE))?;
        update()?;
        // Another publisher's, or a changed one.
        fs::write(bin.join(SIGNATURE), [7; 64])?;
        update()?;
        fs::write(bin.join(CATALOG), &unsigned)?;
        update()?;
        for (name, bytes) in [CATALOG, EXTENSION, INDEX, SIGNATURE].iter().zip(&released) {
            assert_eq!(&read(name)?, bytes, "{name}");
        }
        // Half a signature is a fault, and a newer catalogue is never replaced.
        fs::remove_file(bin.join(SIGNATURE))?;
        assert!(update().is_err());
        fs::write(bin.join(SIGNATURE), [7; 64])?;
        let newer = r#"{"tag":"catalog/999999999.1"}"#;
        fs::write(bin.join(INDEX), newer)?;
        assert!(update().is_err());
        assert_eq!(fs::read_to_string(bin.join(INDEX))?, newer);
        // Only an update replaces it. An unsigned catalogue that someone names is refused.
        let other = root.0.join("other");
        fs::create_dir(&other)?;
        fs::write(other.join(CATALOG), &released[0])?;
        fs::write(other.join(EXTENSION), &released[1])?;
        let named = Some((other.join(CATALOG), other.join(EXTENSION)));
        assert!(install_with(&root.0.join("new"), false, named, false, None).is_err());
        Ok(())
    }

    #[test]
    fn failed_promotion_restores_previous_install() -> Result<()> {
        let root = Root::new();
        let bin = root.0.join("bin");
        fs::create_dir(&bin)?;
        fs::write(bin.join(MARKER), "0.0.1\n")?;
        fs::write(bin.join(CLI), "old")?;
        let work = Work::create(&root.0)?;
        // The source disappears after staging, so the second rename fails.
        assert!(replace(&bin, &work.0.join("missing"), OURS).is_err());
        assert_eq!(fs::read_to_string(bin.join(CLI))?, "old");
        assert_eq!(fs::read_to_string(bin.join(MARKER))?, "0.0.1\n");
        assert!(!work.0.join("previous").exists());
        Ok(())
    }

    /// An installed `bin` and a staged replacement for it.
    #[cfg(windows)]
    fn staged_upgrade(root: &Path) -> Result<(PathBuf, Work, PathBuf)> {
        let bin = root.join("bin");
        fs::create_dir(&bin)?;
        fs::write(bin.join(MARKER), "0.0.1\n")?;
        fs::write(bin.join(CLI), "old")?;
        let work = Work::create(root)?;
        let stage = work.0.join("bin");
        fs::create_dir(&stage)?;
        fs::write(stage.join(MARKER), format!("{VERSION}\n"))?;
        fs::write(stage.join(CLI), "new")?;
        Ok((bin, work, stage))
    }

    /// An open handle makes Windows refuse to move the directory holding it.
    #[cfg(windows)]
    fn hold(file: PathBuf, then: impl FnOnce() + Send + 'static) -> std::thread::JoinHandle<()> {
        let held = fs::File::open(file).unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(1));
            then();
            drop(held);
        })
    }

    #[cfg(windows)]
    #[test]
    fn fixture_cleanup_waits_for_a_brief_sharing_violation() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let root = Root::new();
        let path = root.0.clone();
        let file = path.join(CLI);
        fs::write(&file, "fixture")?;
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)?;
        assert!(fs::remove_file(&file).is_err());
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(held);
        });
        drop(root);
        release.join().unwrap();
        assert!(!path.try_exists()?);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn upgrade_waits_for_a_briefly_open_installed_or_staged_file() -> Result<()> {
        for staged in [false, true] {
            let root = Root::new();
            let (bin, work, stage) = staged_upgrade(&root.0)?;
            let dir = if staged { &stage } else { &bin };
            let release = hold(dir.join(CLI), || {});
            assert!(fs::rename(dir, root.0.join("moved")).is_err());
            replace(&bin, &stage, OURS)?;
            release.join().unwrap();
            assert_eq!(fs::read_to_string(bin.join(CLI))?, "new");
            assert!(!work.0.join("previous").exists());
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn what_is_added_while_waiting_is_never_deleted() -> Result<()> {
        for folder in [false, true] {
            let root = Root::new();
            let (bin, work, stage) = staged_upgrade(&root.0)?;
            let added = bin.join("mytool.exe");
            let release = hold(bin.join(CLI), {
                let added = added.clone();
                move || {
                    if folder {
                        fs::create_dir(&added).unwrap();
                        fs::write(added.join("data"), "keep").unwrap();
                    } else {
                        fs::write(added, "keep").unwrap();
                    }
                }
            });
            assert_eq!(replace(&bin, &stage, OURS).is_err(), folder);
            release.join().unwrap();
            let kept = if folder { added.join("data") } else { added };
            assert_eq!(fs::read_to_string(kept)?, "keep");
            let cli = if folder { "old" } else { "new" };
            assert_eq!(fs::read_to_string(bin.join(CLI))?, cli);
            assert!(!work.0.join("previous").exists());
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn a_lock_that_stays_fails_and_keeps_the_install() -> Result<()> {
        let root = Root::new();
        let (bin, work, stage) = staged_upgrade(&root.0)?;
        let held = fs::File::open(bin.join(CLI))?;
        assert!(replace(&bin, &stage, OURS).is_err());
        drop(held);
        assert_eq!(fs::read_to_string(bin.join(CLI))?, "old");
        assert!(!work.0.join("previous").exists());
        Ok(())
    }

    #[test]
    fn interrupted_install_keeps_backup_and_blocks_concurrent_setup() -> Result<()> {
        let root = Root::new();
        let work = Work::create(&root.0)?;
        let previous = work.0.join("previous");
        fs::create_dir(&previous)?;
        // While it is alive, nothing is taken over.
        assert!(install(&root.0, false).is_err());
        drop(work);
        assert!(previous.is_dir());
        assert!(!root.0.join("bin").exists());
        Ok(())
    }

    /// The work folder as a setup that was stopped leaves it: nobody holds it.
    fn stopped(root: &Path) -> PathBuf {
        let work = root.join(".kscript-setup");
        fs::create_dir(&work).unwrap();
        fs::write(work.join(OWNER), "").unwrap();
        work
    }

    #[test]
    fn a_stopped_setup_is_taken_over_at_every_step() -> Result<()> {
        // While staging, between the two renames, with an empty new folder,
        // after the new one stands, and in the middle of moving a file.
        for step in 0..5 {
            let root = Root::new();
            let bin = root.0.join("bin");
            install(&root.0, false)?;
            fs::write(bin.join("notes.txt"), "mine")?;
            let work = stopped(&root.0);
            let previous = work.join("previous");
            fs::create_dir(work.join("bin"))?;
            fs::write(work.join("bin").join(CLI), "half")?;
            if step > 0 {
                // Windows can still hold a file that the install has just used.
                rename(&bin, &previous)?;
            }
            if step > 1 {
                fs::create_dir(&bin)?;
            }
            if step > 2 {
                fs::write(bin.join(MARKER), format!("{VERSION}\n"))?;
            }
            if step == 4 {
                if !cfg!(unix) {
                    continue;
                }
                fs::hard_link(previous.join("notes.txt"), bin.join("notes.txt"))?;
            }
            install(&root.0, false)?;
            assert_eq!(fs::read_to_string(bin.join("notes.txt"))?, "mine", "{step}");
            assert!(!root.0.join(".kscript-setup").exists(), "{step}");
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn taking_over_waits_for_a_held_file_and_fails_if_it_stays() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        // A file that never lets go costs the whole wait, so one stands for all.
        let cases = [
            ("bin", false),
            ("output", false),
            ("running.exe", false),
            ("bin", true),
        ];
        for (name, stays) in cases {
            let root = Root::new();
            install(&root.0, false)?;
            let work = stopped(&root.0);
            let file = match name {
                "bin" => {
                    fs::create_dir(work.join(name))?;
                    work.join(name).join(CLI)
                }
                _ => work.join(name),
            };
            fs::write(&file, "half")?;
            // As a scanner does: others may read it, and not delete it.
            let held = fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(&file)?;
            if stays {
                assert!(install(&root.0, false).is_err(), "{name}");
                assert!(file.is_file() && root.0.join("bin").join(CLI).is_file());
                drop(held);
                install(&root.0, false)?;
            } else {
                let release = std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(1));
                    drop(held);
                });
                install(&root.0, false)?;
                release.join().unwrap();
            }
            assert!(!root.0.join(".kscript-setup").exists(), "{name}");
        }
        Ok(())
    }

    #[test]
    fn a_work_folder_that_may_be_in_use_or_holds_more_is_left() -> Result<()> {
        // Without the mark, as an earlier release and the uninstaller leave it,
        // and with something that no stop of a setup leaves.
        for extra in [None, Some("failed")] {
            let root = Root::new();
            let work = stopped(&root.0);
            match extra {
                None => fs::remove_file(work.join(OWNER))?,
                Some(name) => fs::create_dir(work.join(name))?,
            }
            assert!(install(&root.0, false).is_err());
            assert!(work.is_dir());
            assert!(!root.0.join("bin").exists());
        }
        // Two different files of one name both stay.
        let root = Root::new();
        let bin = root.0.join("bin");
        install(&root.0, false)?;
        fs::write(bin.join("notes.txt"), "new")?;
        let previous = stopped(&root.0).join("previous");
        fs::create_dir(&previous)?;
        fs::write(previous.join("notes.txt"), "old")?;
        assert!(install(&root.0, false).is_err());
        assert_eq!(fs::read_to_string(previous.join("notes.txt"))?, "old");
        assert_eq!(fs::read_to_string(bin.join("notes.txt"))?, "new");
        Ok(())
    }

    #[test]
    fn a_setup_that_works_is_not_taken_over() -> Result<()> {
        let root = Root::new();
        let work = Work::create(&root.0)?;
        let refused = install(&root.0, false).unwrap_err().to_string();
        assert!(refused.contains("Another setup is working"), "{refused}");
        drop(work);
        // The lock file stays for good.
        assert!(root.0.join(LOCK).is_file());
        install(&root.0, false)
    }

    #[test]
    fn an_unstaged_service_keeps_the_same_file_across_the_swap() -> Result<()> {
        let root = Root::new();
        let bin = root.0.join("bin");
        let service = bin.join(SERVICES);
        let alias = root.0.join("same-file");
        fs::create_dir(&bin)?;
        fs::write(bin.join(MARKER), "0.0.1\n")?;
        fs::write(&service, "installed")?;
        fs::hard_link(&service, &alias)?;
        let work = Work::create(&root.0)?;
        let stage = work.0.join("bin");
        fs::create_dir(&stage)?;
        fs::write(stage.join(MARKER), format!("{VERSION}\n"))?;
        replace(&bin, &stage, OURS)?;
        drop(work);
        assert!(!root.0.join(".kscript-setup").exists());
        assert_eq!(fs::read(&service)?, b"installed");
        fs::write(&alias, "updated")?;
        assert_eq!(fs::read(&service)?, b"updated");

        // A second file arriving under the same name cannot authorize
        // replacement. Rollback keeps both files, including the late arrival.
        let work = Work::create(&root.0)?;
        fs::create_dir(&stage)?;
        fs::write(stage.join(SERVICES), "late")?;
        assert!(replace(&bin, &stage, OURS).is_err());
        assert_eq!(fs::read(&service)?, b"updated");
        assert_eq!(fs::read(work.0.join("failed").join(SERVICES))?, b"late");
        Ok(())
    }

    #[cfg(not(production))]
    #[test]
    fn a_downloaded_service_replaces_the_installed_one() -> Result<()> {
        let root = Root::new();
        let (stage, installed) = (root.0.join("stage"), root.0.join(SERVICES));
        fs::create_dir(&stage)?;
        assert_eq!(place_services(&stage, None, &installed)?, OURS);
        assert!(!stage.join(SERVICES).exists());
        fs::write(&installed, "")?;
        assert!(place_services(&stage, None, &installed).is_err());
        fs::write(&installed, "installed")?;
        let names = place_services(&stage, None, &installed)?;
        if cfg!(windows) {
            assert_eq!(names, OURS);
            assert!(!stage.join(SERVICES).exists());
        } else {
            assert_eq!(names, WITH_SERVICES);
            assert_eq!(fs::read(stage.join(SERVICES))?, b"installed");
            fs::remove_file(stage.join(SERVICES))?;
        }
        let downloaded = root.0.join("downloaded");
        fs::write(&downloaded, "downloaded")?;
        assert_eq!(
            place_services(&stage, Some(downloaded), &installed)?,
            WITH_SERVICES
        );
        assert_eq!(fs::read(stage.join(SERVICES))?, b"downloaded");
        Ok(())
    }

    #[cfg(all(windows, not(production)))]
    #[test]
    fn a_running_service_is_not_replaced() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let root = Root::new();
        let (stage, installed) = (root.0.join("stage"), root.0.join(SERVICES));
        fs::create_dir(&stage)?;
        fs::write(&installed, "installed")?;
        let downloaded = root.0.join("downloaded");
        fs::write(&downloaded, "downloaded")?;
        // As Windows holds a running program: others may only read it.
        let running = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&installed)?;
        let refused = place_services(&stage, Some(downloaded.clone()), &installed);
        assert!(refused.is_err_and(|e| e.to_string().starts_with("Stop the running site")));
        assert!(!stage.join(SERVICES).exists());
        // The same program needs no replacing.
        fs::write(&downloaded, "installed")?;
        let downloaded_again = downloaded.clone();
        assert_eq!(place_services(&stage, Some(downloaded), &installed)?, OURS);
        drop(running);
        fs::write(&downloaded_again, "downloaded")?;
        let mut rights = installed.metadata()?.permissions();
        rights.set_readonly(true);
        fs::set_permissions(&installed, rights)?;
        let refused = place_services(&stage, Some(downloaded_again), &installed);
        assert!(refused.is_err_and(|e| e.to_string().contains("read-only")));
        Ok(())
    }

    #[test]
    fn signed_catalogue_tags_never_move_backwards() -> Result<()> {
        let root = Root::new();
        let index = |tag: &str| format!(r#"{{"schemaVersion":1,"registry":"r","channel":"stable","tag":"{tag}","sha256":{{}}}}"#);
        assert_eq!(catalogue_tag(&index("catalog/45.1")), Some((45, 1)));
        for bad in ["catalog/045.1", "catalog/0.1", "catalog/4", "catalog/4.1x"] {
            assert_eq!(catalogue_tag(&index(bad)), None, "{bad}");
        }
        // Nothing installed: any verified or unsigned catalogue is accepted.
        check_rollback(&root.0, None)?;
        check_rollback(&root.0, Some("catalog/45.1"))?;
        fs::write(root.0.join(INDEX), index("catalog/45.1"))?;
        check_rollback(&root.0, Some("catalog/45.1"))?;
        check_rollback(&root.0, Some("catalog/45.2"))?;
        check_rollback(&root.0, Some("catalog/46.1"))?;
        assert!(check_rollback(&root.0, Some("catalog/44.9")).is_err());
        assert!(check_rollback(&root.0, Some("catalog/45.0")).is_err());
        assert!(check_rollback(&root.0, None).is_err());
        fs::write(root.0.join(INDEX), "{}")?;
        assert!(check_rollback(&root.0, Some("catalog/46.1")).is_err());
        Ok(())
    }

    #[test]
    fn unmanaged_files_are_never_replaced() -> Result<()> {
        let root = Root::new();
        let bin = root.0.join("bin");
        fs::create_dir(&bin)?;
        fs::write(bin.join(CLI), "unmanaged")?;
        assert!(install(&root.0, false).is_err());
        fs::remove_file(bin.join(CLI))?;
        // Without our marker, a file of another name is refused too.
        fs::write(bin.join(FOREIGN), "keep")?;
        assert!(install(&root.0, false).is_err());
        assert_eq!(fs::read_to_string(bin.join(FOREIGN))?, "keep");
        assert_eq!(fs::read_dir(&bin)?.count(), 1);
        assert!(!root.0.join(".kscript-setup").exists());
        Ok(())
    }

    // A developer setup manages `kscript-services`; a production one does not.
    const FOREIGN: &str = if cfg!(production) {
        if cfg!(windows) {
            "kscript-services.exe"
        } else {
            "kscript-services"
        }
    } else {
        "my-tool"
    };

    /// Put files of others beside a managed installation.
    fn add_foreign(bin: &Path) -> Result<()> {
        fs::write(bin.join(FOREIGN), "not ours")?;
        fs::write(bin.join("kscript-services.json"), "{}")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(bin.join(FOREIGN), fs::Permissions::from_mode(0o710))?;
        }
        Ok(())
    }

    fn check_foreign(bin: &Path) -> Result<()> {
        assert_eq!(fs::read_to_string(bin.join(FOREIGN))?, "not ours");
        assert_eq!(fs::read_to_string(bin.join("kscript-services.json"))?, "{}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = bin.join(FOREIGN).metadata()?.permissions().mode();
            assert_eq!(mode & 0o7777, 0o710);
        }
        Ok(())
    }

    #[test]
    fn upgrades_keep_files_of_others() -> Result<()> {
        let root = Root::new();
        let bin = root.0.join("bin");
        install(&root.0, false)?;
        let installed = fs::read_dir(&bin)?.count();
        add_foreign(&bin)?;
        // An update, a second update, then the installer run again.
        for _ in 0..2 {
            fs::write(bin.join(MARKER), "0.0.1\n")?;
            fs::write(bin.join(CLI), "old")?;
            install_with(&root.0, false, None, false, Some("0.0.1"))?;
            check_foreign(&bin)?;
            assert_ne!(fs::read(bin.join(CLI))?, b"old");
        }
        install(&root.0, false)?;
        check_foreign(&bin)?;
        assert_eq!(fs::read_dir(&bin)?.count(), installed + 2);
        assert!(!root.0.join(".kscript-setup").exists());
        Ok(())
    }

    /// The names that setup installs stay its own, whoever wrote the file.
    #[test]
    fn a_file_with_one_of_our_names_is_replaced() -> Result<()> {
        let root = Root::new();
        let bin = root.0.join("bin");
        fs::create_dir(&bin)?;
        fs::write(bin.join(MARKER), "0.0.1\n")?;
        fs::write(bin.join(STYLES), "not ours")?;
        // Our name too, where the file system ignores the case of letters.
        fs::write(bin.join(CLI.to_uppercase()), "not ours")?;
        install(&root.0, false)?;
        assert_ne!(fs::read(bin.join(CLI))?, b"not ours");
        assert_eq!(bin.join(STYLES).exists(), !PRODUCTION);
        assert!(PRODUCTION || fs::read(bin.join(STYLES))? != b"not ours");
        Ok(())
    }

    #[test]
    fn a_failure_in_the_middle_keeps_files_of_others() -> Result<()> {
        // The staged folder is missing, or it claims a name that is taken.
        for claimed in [false, true] {
            let root = Root::new();
            let bin = root.0.join("bin");
            fs::create_dir(&bin)?;
            fs::write(bin.join(MARKER), "0.0.1\n")?;
            fs::write(bin.join(CLI), "old")?;
            add_foreign(&bin)?;
            let work = Work::create(&root.0)?;
            let stage = work.0.join("bin");
            if claimed {
                fs::create_dir(&stage)?;
                fs::write(stage.join(CLI), "new")?;
                fs::write(stage.join("kscript-services.json"), "staged")?;
            }
            let failure = replace(&bin, &stage, OURS).unwrap_err().to_string();
            assert_eq!(fs::read_to_string(bin.join(CLI))?, "old");
            check_foreign(&bin)?;
            assert_eq!(fs::read_dir(&bin)?.count(), 4);
            assert!(!work.0.join("previous").exists());
            drop(work);
            // What stood in the new folder reached it during the swap. It stays
            // on disk, and the failure says where.
            let kept = root.0.join(".kscript-setup/failed/kscript-services.json");
            assert_eq!(kept.is_file(), claimed);
            if claimed {
                assert_eq!(fs::read_to_string(&kept)?, "staged");
                assert!(failure.contains(".kscript-setup"), "{failure}");
                assert!(!kept.with_file_name(CLI).exists());
            } else {
                assert!(!root.0.join(".kscript-setup").exists());
            }
        }
        Ok(())
    }

    #[test]
    fn deleting_the_old_installation_spares_everything_else() -> Result<()> {
        let root = Root::new();
        let previous = root.0.join("previous");
        fs::create_dir(&previous)?;
        remove_previous(&previous, OURS)?;
        assert!(!previous.exists());
        // A folder that took one of our names after the check. Windows would
        // first wait for it, as for a file that is in use.
        fs::create_dir(&previous)?;
        if cfg!(unix) {
            let folder = previous.join(STYLES);
            fs::create_dir(&folder)?;
            fs::write(folder.join("mine"), "keep")?;
            assert!(remove_previous(&previous, OURS).is_err());
            assert_eq!(fs::read_to_string(folder.join("mine"))?, "keep");
            fs::remove_dir_all(&folder)?;
        }
        // And a new file of another name.
        fs::write(previous.join(CLI), "old")?;
        fs::write(previous.join("mine"), "keep")?;
        assert!(remove_previous(&previous, OURS).is_err());
        assert_eq!(fs::read_to_string(previous.join("mine"))?, "keep");
        assert!(!previous.join(CLI).exists());
        Ok(())
    }

    /// A program creates a file while setup moves one there under that name.
    #[test]
    fn a_move_never_replaces_a_file_that_arrives_meanwhile() -> Result<()> {
        let root = Root::new();
        for turn in 0..600 {
            // Fresh folders, so that no turn waits for a deletion of the last.
            let from = root.0.join(format!("from {turn}"));
            let to = root.0.join(format!("to {turn}"));
            fs::create_dir(&from)?;
            fs::create_dir(&to)?;
            let (old, new) = (from.join("state"), to.join("state"));
            fs::write(&old, "older")?;
            let start = std::sync::Barrier::new(2);
            let arrived = std::thread::scope(|scope| {
                let writer = scope.spawn(|| {
                    start.wait();
                    // Each turn comes a little later, to meet every step.
                    let wait = Duration::from_nanos(turn % 600 * 200);
                    let began = Instant::now();
                    while began.elapsed() < wait {}
                    fs::File::create_new(&new).map(|mut file| file.write_all(b"newer"))
                });
                start.wait();
                let _ = carry(&from, &to, OURS, &mut Vec::new());
                writer.join().unwrap().is_ok()
            });
            if arrived {
                assert_eq!(fs::read_to_string(&new)?, "newer", "turn {turn}");
                assert_eq!(fs::read_to_string(&old)?, "older");
            } else {
                assert_eq!(fs::read_to_string(&new)?, "older");
                assert!(!old.exists());
            }
        }
        Ok(())
    }

    /// Where a disk or an owner allows no second name for a file.
    #[test]
    fn a_move_by_rename_takes_only_a_free_name() -> Result<()> {
        let root = Root::new();
        let (from, to) = (root.0.join("from"), root.0.join("to"));
        fs::write(&from, "moved")?;
        fs::write(&to, "keep")?;
        assert!(take(&from, &to).is_err());
        assert_eq!(fs::read_to_string(&from)?, "moved");
        assert_eq!(fs::read_to_string(&to)?, "keep");
        fs::remove_file(&to)?;
        take(&from, &to)?;
        assert_eq!(fs::read_to_string(&to)?, "moved");
        assert!(!from.exists());
        // A move that fails leaves no empty file behind.
        fs::remove_file(&to)?;
        assert!(take(&from, &to).is_err());
        assert!(!to.exists());
        Ok(())
    }

    #[test]
    fn links_and_folders_beside_are_refused_by_name() -> Result<()> {
        let root = Root::new();
        let bin = root.0.join("bin");
        let other = root.0.join("other");
        fs::create_dir(&other)?;
        fs::create_dir(&bin)?;
        fs::write(bin.join(MARKER), "0.0.1\n")?;
        fs::write(bin.join(CLI), "old")?;
        let beside = bin.join("beside");
        let refused = || {
            let error = install(&root.0, false).unwrap_err().to_string();
            assert!(error.contains("beside"), "{error}");
            assert_eq!(fs::read_to_string(bin.join(CLI)).unwrap(), "old");
            assert!(!root.0.join(".kscript-setup").exists());
        };
        fs::create_dir(&beside)?;
        refused();
        fs::remove_dir(&beside)?;
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&other, &beside)?;
            refused();
            fs::remove_file(&beside)?;
        }
        #[cfg(windows)]
        {
            // A junction needs no extra privilege.
            let made = Command::new("cmd.exe")
                .args(["/d", "/c", "mklink", "/J", "bin\\beside", "other"])
                .current_dir(&root.0)
                .stdout(Stdio::null())
                .status()?;
            assert!(made.success() && linked(&beside.symlink_metadata()?));
            refused();
            fs::remove_dir(&beside)?;
        }
        install(&root.0, false)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn linked_directory_and_linked_file_are_rejected() -> Result<()> {
        use std::os::unix::fs::symlink;
        let root = Root::new();
        let bin = root.0.join("bin");
        let other = root.0.join("other");
        fs::create_dir(&other)?;
        symlink(&other, &bin)?;
        assert!(install(&root.0, false).is_err());
        fs::remove_file(&bin)?;
        fs::create_dir(&bin)?;
        fs::write(bin.join(MARKER), "0.0.1\n")?;
        symlink(other.join("absent"), bin.join(CLI))?;
        assert!(install(&root.0, false).is_err());
        assert!(bin.join(CLI).is_symlink());
        Ok(())
    }

    #[test]
    fn rejects_wrong_version_and_each_wrong_build_feature() -> Result<()> {
        let root = Root::new();
        let stage = root.0.join("bin");
        fs::create_dir(&stage)?;
        executable(&stage.join(CLI), include_bytes!(env!("KSCRIPT_CLI")))?;
        let context = probe(&stage, CLI, &["context"], "prod")?;
        assert!(expected_profile(&context));
        assert!(!expected_profile(&context.replace(VERSION, "wrong")));
        let extended = context.replace(
            r#""toolLibraries":{"#,
            r#""toolLibraries":{"kscript/extra":{"linked":true},"kscript/other":{"linked":false},"#,
        );
        assert!(expected_profile(&extended));
        for field in [
            r#""host":"#,
            r#""kscript/fmt":{"dispatch":"#,
            r#""kscript/lsp":{"linked":"#,
            r#""kscript/ide":{"linked":"#,
            r#""kscript/debug":{"linked":"#,
            r#""kscript/mcp":{"linked":"#,
        ] {
            let wrong = extended.replace(
                &format!("{field}{}", !PRODUCTION),
                &format!("{field}{PRODUCTION}"),
            );
            assert!(!expected_profile(&wrong), "{field}");
        }
        Ok(())
    }

    #[cfg(not(production))]
    #[test]
    fn rejects_cli_packaged_as_formatter() -> Result<()> {
        let root = Root::new();
        let stage = root.0.join("bin");
        fs::create_dir(&stage)?;
        for name in [CLI, FORMATTER] {
            executable(&stage.join(name), include_bytes!(env!("KSCRIPT_CLI")))?;
        }
        assert!(
            verify(&stage)
                .unwrap_err()
                .to_string()
                .contains("formatter")
        );
        Ok(())
    }

    #[cfg(all(unix, not(production)))]
    #[test]
    fn developer_uses_installed_cli_in_order_and_reports_ide_failure() -> Result<()> {
        let root = Root::new();
        let bin = root.0.join("bin");
        fs::create_dir(&bin)?;
        // Simulate the installed CLI without invoking an editor in a test.
        executable(
            &bin.join(CLI),
            br#"#!/bin/sh
[ "$KSCRIPT_ENV" = dev ] && [ "$KSCRIPT_HOME" -ef . ] || exit 2
printf '%s\n' "$*" >> steps
[ ! -f fail ] || [ "$*" != 'ide install' ]
"#,
        )?;
        install_ide(&root.0)?;
        assert_eq!(
            fs::read_to_string(root.0.join("steps"))?,
            "lib add kscript/ide\nide install\n"
        );
        fs::write(root.0.join("fail"), "")?;
        let failure = install_ide(&root.0).unwrap_err().to_string();
        assert!(failure.contains("ide install failed"));
        assert!(failure.contains("CLI remains installed"));
        assert!(bin.join(CLI).is_file());
        Ok(())
    }
}
