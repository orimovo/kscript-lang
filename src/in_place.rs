//! Reading and replacing one source file of a person, for the formatter and
//! for `kscript check --fix`.
use crate::json::json;
use serde_json::Value;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, Value>;

const SOURCE: u64 = 4 * 1024 * 1024;
const MANIFEST: &str = "kscript.json";
/// As much of it as the compiler reads.
const PROJECT: u64 = 64 * 1024;

fn failure(code: &str, message: &str) -> Value {
    json!({"code":code,"message":message})
}

pub(crate) fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

/// The text of one file. Its name must not be a link, so nothing outside the
/// folder that was given is read or replaced.
pub(crate) fn read(path: &Path) -> Result<(String, fs::Metadata)> {
    let unreadable = || failure("KS_INPUT", text!("Cannot read UTF-8 source"));
    let meta = path.symlink_metadata().map_err(|_| unreadable())?;
    if is_link(&meta) || named_link(path) {
        return Err(failure(
            "KS_INPUT",
            "This is a link. Name the file that it leads to.",
        ));
    }
    if !meta.is_file() {
        return Err(unreadable());
    }
    if meta.len() > SOURCE {
        return Err(failure("KS_LIMIT", "A source file has at most 4 MiB"));
    }
    let file = fs::File::open(path).map_err(|_| unreadable())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let open = file.metadata().map_err(|_| unreadable())?;
        if (open.dev(), open.ino()) != (meta.dev(), meta.ino()) {
            return Err(changed());
        }
    }
    let mut text = String::new();
    file.take(SOURCE + 1)
        .read_to_string(&mut text)
        .map_err(|_| unreadable())?;
    if text.len() as u64 > SOURCE {
        return Err(failure("KS_LIMIT", "A source file has at most 4 MiB"));
    }
    Ok((text, meta))
}

fn changed() -> Value {
    failure("KS_IO", "The file changed meanwhile. It was left as it is.")
}

/// A link that was named must say so, also when it leads to a folder and was
/// written with a slash behind it.
pub(crate) fn named_link(path: &Path) -> bool {
    let plain: PathBuf = path.components().collect();
    plain.symlink_metadata().is_ok_and(|meta| is_link(&meta))
}

/// Replaces a file in one step, so a reader sees the old text or the new one.
pub(crate) fn write(path: &Path, before: &str, after: &str, meta: &fs::Metadata) -> Result<()> {
    let refused = || {
        failure(
            "KS_IO",
            "Cannot write the file. Check the rights on it and its folder.",
        )
    };
    if meta.permissions().readonly() {
        return Err(refused());
    }
    let name = path.file_name().ok_or_else(refused)?.to_string_lossy();
    let beside = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    // Until it has the rights of the old file, only its owner reads it.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&beside).map_err(|_| refused())?;
    let done = (|| {
        file.write_all(after.as_bytes()).map_err(|_| refused())?;
        file.set_permissions(meta.permissions())
            .map_err(|_| refused())?;
        file.sync_all().map_err(|_| refused())?;
        drop(file);
        if read(path)?.0 != before {
            return Err(changed());
        }
        fs::rename(&beside, path).map_err(|_| refused())
    })();
    if done.is_err() {
        let _ = fs::remove_file(&beside);
    }
    done
}

/// The libraries that `kscript lib add` installed for the project in `folder`.
/// It pins those. One that is named by its path alone is the project's own.
/// A `kscript.json` that cannot be read could name some, so it is an error.
pub(crate) fn installed(folder: &Path) -> Result<Vec<PathBuf>> {
    let path = folder.join(MANIFEST);
    if path.symlink_metadata().is_err() {
        return Ok(vec![]);
    }
    let unreadable = || {
        let mut error = failure(
            "KS_MANIFEST",
            "This file cannot be read, and it says which libraries are installed. Correct it first.",
        );
        error["file"] = json!(path.to_string_lossy());
        error
    };
    let mut text = String::new();
    let file = fs::File::open(&path).map_err(|_| unreadable())?;
    file.take(PROJECT + 1)
        .read_to_string(&mut text)
        .map_err(|_| unreadable())?;
    let manifest = serde_json::from_str::<Value>(&crate::jsonc::plain(text.clone())).ok();
    let manifest = manifest.filter(|m| m.is_object() && text.len() as u64 <= PROJECT);
    let manifest = manifest.ok_or_else(unreadable)?;
    let mut found = vec![];
    for field in ["dependencies", "devDependencies"] {
        for (id, package) in manifest[field].as_object().into_iter().flatten() {
            if let (Some(path), Some(_)) = (package["path"].as_str(), package.get("pin")) {
                found.extend(folder.join(path).canonicalize());
            }
            // One from GitHub names no path: see `modules/publisher.rs`.
            if package.get("sha256").is_some() {
                let kept = folder.join("libraries").join(id.replacen('/', ".", 1));
                found.extend(kept.canonicalize());
            }
        }
    }
    Ok(found)
}
