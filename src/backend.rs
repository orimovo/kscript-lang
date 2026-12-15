use crate::host;

/// Checked IR for the single operation supported by the prototype.
pub struct Copy {
    pub recursive: bool,
}
const VERSION: u8 = 1;
const COPY: u8 = 1;
const HALT: u8 = 0;

impl Copy {
    pub fn bytecode(&self) -> [u8; 4] {
        [VERSION, COPY, u8::from(self.recursive), HALT]
    }

    // Embed only a compiler-produced Boolean. Never interpolate source or paths.
    pub fn rust_source(&self) -> String {
        format!(
            r#"#![forbid(unsafe_code)]
{}
fn main() {{
    let args: Vec<String> = std::env::args().skip(1).collect();
    match execute({}, &args) {{
        Ok(files) => println!("{{files}}"),
        Err(code) => {{ eprintln!("{{code}}"); std::process::exit(3) }}
    }}
}}
"#,
            include_str!("host.rs"),
            self.recursive
        )
    }
}

pub fn run(bytes: &[u8], grants: &[String]) -> Result<u32, &'static str> {
    match bytes {
        [VERSION, COPY, flag @ 0..=1, HALT] => host::execute(*flag == 1, grants),
        _ => Err("KS_BYTECODE"),
    }
}

use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

struct Workspace(PathBuf);

impl Workspace {
    fn new(parent: &Path) -> Result<Self, String> {
        let dir = parent.join(format!(
            ".kscript-build-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        #[cfg(unix)]
        let created =
            std::os::unix::fs::DirBuilderExt::mode(&mut fs::DirBuilder::new(), 0o700).create(&dir);
        #[cfg(not(unix))]
        let created = fs::create_dir(&dir);
        created.map_err(|e| e.to_string())?;
        Ok(Self(dir))
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn compile(
    code: &str,
    output: &Path,
    archive: Option<&Path>,
    library: bool,
    musl: bool,
) -> Result<(), String> {
    let mut cmd = Command::new("rustc");
    if musl {
        cmd.args([
            "--target=x86_64-unknown-linux-musl",
            "-C",
            "linker=rust-lld",
        ]);
    }
    if library {
        cmd.args(["--crate-type=rlib", "--crate-name", "kscript_image"]);
    } else {
        cmd.args(["--crate-name", "kscript_app"]);
    }
    if let Some(path) = archive {
        let mut arg = std::ffi::OsString::from("kscript_image=");
        arg.push(path);
        cmd.arg("--extern").arg(arg);
    }
    let mut child = cmd
        .args([
            "--edition=2024",
            "-O",
            "-C",
            "overflow-checks=yes",
            "-C",
            "debuginfo=0",
            "-C",
            "strip=symbols",
            "-",
            "-o",
        ])
        .arg(output)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Cannot launch rustc: {e}"))?;
    let sent = child.stdin.take().unwrap().write_all(code.as_bytes());
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() || sent.is_err() {
        return Err("Native build failed".into());
    }
    Ok(())
}

fn output(dest: &Path, build: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let target = std::path::absolute(dest).map_err(|e| e.to_string())?;
    if target.try_exists().map_err(|e| e.to_string())? {
        return Err("Output already exists".into());
    }
    let dir = Workspace::new(target.parent().ok_or("Missing output directory")?)?;
    let binary = dir.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    build(&binary)?;
    fs::hard_link(binary, target).map_err(|e| e.to_string())
}

pub fn build(code: &str, dest: &Path, musl: bool) -> Result<(), String> {
    output(dest, |binary| compile(code, binary, None, false, musl))
}

// Keep exactly one image, in a fresh private directory. Never load a cached
// archive from the source tree or a prior invocation. A session fixes the
// compiler, flags, target, entry module and environment for its lifetime.
pub struct Session {
    musl: bool,
    image: Option<Image>,
}

struct Image {
    dir: Workspace,
    key: [u8; 32],
    digest: [u8; 32],
}

impl Image {
    fn path(&self) -> PathBuf {
        self.dir.0.join("libkscript_image.rlib")
    }

    fn checksum(&self) -> std::io::Result<[u8; 32]> {
        let mut hash = Sha256::new();
        use std::io::Read;
        let mut file = fs::File::open(self.path())?;
        let mut bytes = [0; 16384];
        loop {
            let n = file.read(&mut bytes)?;
            if n == 0 {
                break;
            }
            hash.update(&bytes[..n]);
        }
        Ok(hash.finalize().into())
    }
}

impl Session {
    pub fn new(musl: bool) -> Self {
        Self { musl, image: None }
    }

    pub fn build(&mut self, code: &str, entry: &str, dest: &Path) -> Result<bool, String> {
        let key: [u8; 32] = Sha256::digest(code).into();
        let mut reused = false;
        output(dest, |binary| {
            reused = self.image.as_ref().is_some_and(|image| {
                key == image.key && image.checksum().is_ok_and(|v| v == image.digest)
            });
            if !reused {
                self.image = None;
                let mut next = Image {
                    dir: Workspace::new(&std::env::temp_dir())?,
                    key,
                    digest: [0; 32],
                };
                compile(code, &next.path(), None, true, self.musl)?;
                next.digest = next.checksum().map_err(|e| e.to_string())?;
                self.image = Some(next);
            }
            let archive = self.image.as_ref().unwrap().path();
            compile(entry, binary, Some(&archive), false, self.musl)
        })?;
        Ok(reused)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_malformed_programs_before_io() {
        let good = Copy { recursive: true }.bytecode();
        for i in 0..good.len() {
            let mut bad = good;
            bad[i] = 255;
            assert_eq!(run(&bad, &[]), Err("KS_BYTECODE"));
            assert_eq!(run(&good[..i], &[]), Err("KS_BYTECODE"));
        }
        assert_eq!(run(&good, &[]), Err("KS_GRANT"));
    }
}
