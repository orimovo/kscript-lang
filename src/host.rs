// Shared by the VM and generated native programs. For trusted, stationary
// directory trees only. This portable prototype is not an OS sandbox.
use std::{
    fs,
    io::{self, Read},
    path::Path,
    time::{Duration, Instant},
};

#[cfg(windows)]
fn link(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}
#[cfg(not(windows))]
fn link(meta: &fs::Metadata) -> bool {
    meta.is_symlink()
}

enum Failure {
    Copy,
    Cancelled,
}

impl From<io::Error> for Failure {
    fn from(_: io::Error) -> Self {
        Self::Copy
    }
}

struct Budget<'a> {
    entries: u32,
    bytes: u64,
    files: u32,
    cancelled: &'a dyn Fn() -> bool,
}

impl Budget<'_> {
    fn checkpoint(&self) -> Result<(), Failure> {
        if (self.cancelled)() {
            return Err(Failure::Cancelled);
        }
        Ok(())
    }

    fn visit(
        &mut self,
        src: &Path,
        dst: &Path,
        recursive: bool,
        depth: u32,
    ) -> Result<(), Failure> {
        self.checkpoint()?;
        if depth > 64 {
            return Err(Failure::Copy);
        }
        for entry in fs::read_dir(src)? {
            self.checkpoint()?;
            self.entries = self.entries.checked_sub(1).ok_or(Failure::Copy)?;
            let entry = entry?;
            let path = entry.path();
            let target = dst.join(entry.file_name());
            let meta = fs::symlink_metadata(&path)?;
            if link(&meta) {
                return Err(Failure::Copy);
            }
            if meta.is_dir() {
                if recursive {
                    fs::create_dir(&target)?;
                    self.visit(&path, &target, true, depth + 1)?;
                }
            } else if meta.is_file() {
                if meta.len() > self.bytes {
                    return Err(Failure::Copy);
                }
                let mut file = fs::File::open(&path)?;
                let mut out = fs::File::create_new(&target)?;
                loop {
                    self.checkpoint()?;
                    let limit = (self.bytes + 1).min(64 * 1024);
                    let size = io::copy(&mut (&mut file).take(limit), &mut out)?;
                    self.bytes = self.bytes.checked_sub(size).ok_or(Failure::Copy)?;
                    if size < limit {
                        break;
                    }
                }
                self.files += 1;
            } else {
                return Err(Failure::Copy);
            }
        }
        self.checkpoint()
    }
}

pub fn execute(recursive: bool, args: &[String]) -> Result<u32, &'static str> {
    let result = run(recursive, args);
    if args.iter().any(|arg| arg == "--audit") {
        // Only emit fixed host codes and scalar values. Paths never enter the event.
        let (outcome, detail) = match result {
            Ok(files) => ("success", format!(r#""files":{files}"#)),
            Err(code) => {
                let outcome = match code {
                    "KS_GRANT" | "KS_SOURCE" | "KS_DESTINATION" => "denied",
                    "KS_CANCELLED" => "cancelled",
                    _ => "failed",
                };
                (outcome, format!(r#""code":"{code}""#))
            }
        };
        eprintln!(
            r#"{{"audit":{{"operation":"folder.copy","recursive":{recursive},"outcome":"{outcome}",{detail}}}}}"#
        );
    }
    result
}

fn run(recursive: bool, args: &[String]) -> Result<u32, &'static str> {
    let [read, src, write, dst, options @ ..] = args else {
        return Err("KS_GRANT");
    };
    let flag = |s: &String| {
        matches!(
            s.as_str(),
            "--read" | "--write" | "--audit" | "--timeout-ms"
        )
    };
    if read != "--read" || write != "--write" || flag(src) || flag(dst) {
        return Err("KS_GRANT");
    }
    let mut timeout = None;
    let mut audit = false;
    let mut options = options.iter();
    while let Some(option) = options.next() {
        match option.as_str() {
            "--audit" if !audit => audit = true,
            "--timeout-ms" if timeout.is_none() => {
                let ms = options
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or("KS_TIMEOUT")?;
                timeout = Some(Duration::from_millis(ms));
            }
            _ => return Err("KS_GRANT"),
        }
    }
    let start = Instant::now();
    copy(recursive, Path::new(src), Path::new(dst), &|| {
        timeout.is_some_and(|limit| start.elapsed() >= limit)
    })
}

fn copy(
    recursive: bool,
    src: &Path,
    dst: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<u32, &'static str> {
    if cancelled() {
        return Err("KS_CANCELLED");
    }
    // Rebuild the source from its components. A trailing separator or dot
    // would otherwise make symlink_metadata follow a linked directory.
    let src = &src.components().collect::<std::path::PathBuf>();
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
    if cancelled() {
        return Err("KS_CANCELLED");
    }
    fs::create_dir(dst).map_err(|_| "KS_DESTINATION")?;
    let mut budget = Budget {
        entries: 10000,
        bytes: 64 * 1024 * 1024,
        files: 0,
        cancelled,
    };
    if let Err(failure) = budget.visit(&root, dst, recursive, 0) {
        fs::remove_dir_all(dst).map_err(|_| "KS_CLEANUP")?;
        return Err(match failure {
            Failure::Copy => "KS_COPY",
            Failure::Cancelled => "KS_CANCELLED",
        });
    }
    Ok(budget.files)
}

#[test]
fn cancellation_during_a_file_removes_the_entire_destination() {
    let root = std::env::temp_dir().join(format!(
        "kscript-cancel-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let src = root.join("src");
    let dst = root.join("dst");
    fs::create_dir(&root).unwrap();
    fs::create_dir_all(src.join("nested")).unwrap();
    let bytes = vec![7; 256 * 1024];
    fs::write(src.join("nested/file"), &bytes).unwrap();
    let partial = dst.join("nested/file");
    let result = copy(true, &src, &dst, &|| {
        fs::read(&partial).is_ok_and(|v| !v.is_empty() && v.len() < bytes.len())
    });
    assert_eq!(result, Err("KS_CANCELLED"));
    assert!(!dst.exists());
    assert_eq!(fs::read(src.join("nested/file")).unwrap(), bytes);
    assert_eq!(copy(true, &src, &dst, &|| false), Ok(1));
    assert_eq!(fs::read(&partial).unwrap(), bytes);
    fs::remove_dir_all(root).unwrap();
}
