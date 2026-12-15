// Shared by the VM and generated native programs. For trusted, stationary
// directory trees only. This portable prototype is not an OS sandbox.
use std::{fs, io, path::Path};

#[cfg(windows)]
fn link(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}
#[cfg(not(windows))]
fn link(meta: &fs::Metadata) -> bool {
    meta.is_symlink()
}

struct Budget {
    entries: u32,
    bytes: u64,
    files: u32,
}
impl Budget {
    fn visit(&mut self, src: &Path, dst: &Path, recursive: bool, depth: u32) -> io::Result<()> {
        if depth > 64 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        for entry in fs::read_dir(src)? {
            self.entries = self
                .entries
                .checked_sub(1)
                .ok_or(io::ErrorKind::InvalidData)?;
            let entry = entry?;
            let path = entry.path();
            let target = dst.join(entry.file_name());
            let meta = fs::symlink_metadata(&path)?;
            if link(&meta) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            if meta.is_dir() {
                if recursive {
                    fs::create_dir(&target)?;
                    self.visit(&path, &target, true, depth + 1)?;
                }
            } else if meta.is_file() {
                use std::io::Read;
                if meta.len() > self.bytes {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                let mut file = fs::File::open(&path)?.take(self.bytes + 1);
                let mut out = fs::File::create_new(&target)?;
                let size = io::copy(&mut file, &mut out)?;
                self.bytes = self
                    .bytes
                    .checked_sub(size)
                    .ok_or(io::ErrorKind::InvalidData)?;
                self.files += 1;
            } else {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        Ok(())
    }
}

pub fn execute(recursive: bool, args: &[String]) -> Result<u32, &'static str> {
    let [read, src, write, dst] = args else {
        return Err("KS_GRANT");
    };
    if read != "--read" || write != "--write" {
        return Err("KS_GRANT");
    }
    let src = Path::new(src);
    let dst = Path::new(dst);
    let meta = src.symlink_metadata().map_err(|_| "KS_SOURCE")?;
    if link(&meta) || !meta.is_dir() {
        return Err("KS_SOURCE");
    }
    let root = src.canonicalize().map_err(|_| "KS_SOURCE")?;
    let parent = dst.parent().ok_or("KS_DESTINATION")?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    if dst.file_name().is_none()
        || parent
            .canonicalize()
            .map_err(|_| "KS_DESTINATION")?
            .starts_with(&root)
    {
        return Err("KS_DESTINATION");
    }
    fs::create_dir(dst).map_err(|_| "KS_DESTINATION")?;
    let mut budget = Budget {
        entries: 10000,
        bytes: 64 * 1024 * 1024,
        files: 0,
    };
    if budget.visit(&root, dst, recursive, 0).is_err() {
        fs::remove_dir_all(dst).map_err(|_| "KS_CLEANUP")?;
        return Err("KS_COPY");
    }
    Ok(budget.files)
}
