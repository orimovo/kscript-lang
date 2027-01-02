use crate::host;

/// Checked IR for the single operation supported by the prototype.
pub struct Copy {
    pub recursive: bool,
}
const VERSION: u8 = 1;
const COPY: u8 = 1;
const HALT: u8 = 0;
const COPY_HOST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/copy-host.pack"));

impl Copy {
    pub fn bytecode(&self) -> [u8; 4] {
        [VERSION, COPY, u8::from(self.recursive), HALT]
    }

    // Embed only a compiler-produced Boolean. Never interpolate source or paths.
    pub fn rust_source(&self) -> String {
        let host = crate::pack_codec::decode(COPY_HOST).expect("compiler-owned copy host");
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
            std::str::from_utf8(&host).expect("compiler-owned copy host"),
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

pub(crate) struct Workspace(pub(crate) PathBuf);

impl Workspace {
    pub(crate) fn new(parent: &Path) -> Result<Self, String> {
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
    release: bool,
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
    if release {
        // Slower to build, smaller to ship (docs/performance.md).
        cmd.args(["-O", "-C", "lto=fat", "-C", "codegen-units=1"]);
    } else if optimise() {
        cmd.arg("-O");
    } else {
        // Without -O rustc turns these on, which would change what a program does.
        cmd.args(["-C", "debug-assertions=no"]);
    }
    // So that the tests stop at a warning in what a build compiles.
    #[cfg(debug_assertions)]
    if std::env::var_os("KSCRIPT_TEST_DENY_WARNINGS").is_some() {
        cmd.args(["-D", "warnings"]);
    }
    link(cmd, code, output)
}

// A test-only saving of rustc time. A release build of kscript has no such knob.
#[cfg(debug_assertions)]
fn optimise() -> bool {
    std::env::var_os("KSCRIPT_TEST_NO_OPT").is_none_or(|value| value != "1")
}

#[cfg(not(debug_assertions))]
fn optimise() -> bool {
    true
}

fn link(mut cmd: Command, code: &str, output: &Path) -> Result<(), String> {
    let mut child = cmd
        .args([
            "--edition=2024",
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
        return Err(text!("Native build failed").into());
    }
    Ok(())
}

fn output(dest: &Path, build: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let target = std::path::absolute(dest).map_err(|e| e.to_string())?;
    if target.try_exists().map_err(|e| e.to_string())? {
        return Err(text!("Output already exists").into());
    }
    let dir = Workspace::new(target.parent().ok_or(text!("Missing output directory"))?)?;
    let binary = dir.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    build(&binary)?;
    fs::hard_link(binary, target).map_err(|e| e.to_string())
}

/// `release` spends build time on a smaller executable. A session never does.
pub fn build(code: &str, dest: &Path, musl: bool, release: bool) -> Result<(), String> {
    output(dest, |binary| {
        compile(code, binary, None, false, musl, release)
    })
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
                compile(code, &next.path(), None, true, self.musl, false)?;
                next.digest = next.checksum().map_err(|e| e.to_string())?;
                self.image = Some(next);
            }
            let archive = self.image.as_ref().unwrap().path();
            compile(entry, binary, Some(&archive), false, self.musl, false)
        })?;
        Ok(reused)
    }
}
#[cfg(feature = "fast-build")]
#[derive(Default)]
pub struct Fast(Option<(&'static [u8], &'static [u8])>);

#[cfg(feature = "fast-build")]
impl Fast {
    pub fn link(
        &mut self,
        image: &crate::image::Image,
        files: &[u8],
        dest: &Path,
        musl: bool,
    ) -> Result<bool, String> {
        if musl && !cfg!(fast_musl) {
            return Err("This build has no static Linux runtime".into());
        }
        // The files of `build.files` stand behind the program, in its slot.
        let size = image.bytes.len() + files.len();
        use crate::image::Kind;
        // A template, and what turns it into the one for a larger slot.
        macro_rules! whole {
            ($name:literal) => {
                (include_bytes!(concat!(env!("OUT_DIR"), $name)), &[])
            };
        }
        macro_rules! derived {
            ($base:literal, $name:literal) => {
                (
                    include_bytes!(concat!(env!("OUT_DIR"), $base)),
                    include_bytes!(concat!(env!("OUT_DIR"), $name, ".delta")),
                )
            };
        }
        let parts: (&'static [u8], &'static [u8]) = match image.kind {
            Kind::Copy => whole!("/copy"),
            Kind::Scalar => whole!("/scalar"),
            Kind::Pure if size <= crate::image_codec::INLINE => whole!("/small"),
            Kind::Pure if size <= 262144 => derived!("/small", "/medium"),
            Kind::Pure => derived!("/small", "/large"),
            #[cfg(all(feature = "host", fast_gnu_host))]
            Kind::Host if !musl && size <= 262144 => whole!("/native/host"),
            #[cfg(all(feature = "host", fast_gnu_host))]
            Kind::Host if !musl => derived!("/native/host", "/native/host-large"),
            #[cfg(feature = "host")]
            Kind::Host if size <= 262144 => whole!("/host"),
            #[cfg(feature = "host")]
            Kind::Host => derived!("/host", "/host-large"),
            #[cfg(all(feature = "host", fast_gnu_host))]
            Kind::Own if !musl => whole!("/native/own"),
            #[cfg(feature = "host")]
            Kind::Own => whole!("/own"),
        };
        let reused = self
            .0
            .is_some_and(|old| std::ptr::eq(old.0, parts.0) && std::ptr::eq(old.1, parts.1));
        let template = if parts.1.is_empty() {
            std::borrow::Cow::Borrowed(parts.0)
        } else {
            std::borrow::Cow::Owned(crate::template_delta::apply(parts.0, parts.1))
        };
        let (data, meta) = template.split_at(template.len() - 8);
        let offset = u32::from_le_bytes(meta[..4].try_into().unwrap()) as usize;
        let capacity = u32::from_le_bytes(meta[4..].try_into().unwrap()) as usize;
        if size > capacity {
            return Err(if files.is_empty() {
                "The program is too large for --fast. Build it with --native".into()
            } else {
                let most = capacity / 1024;
                format!("The program and its build.files are larger than it can hold ({most} KB)")
            });
        }
        output(dest, |binary| {
            use std::io::{Seek, SeekFrom};
            let write = || -> std::io::Result<()> {
                let mut file = fs::File::create_new(binary)?;
                file.write_all(&data[..offset])?;
                file.write_all(&(image.bytes.len() as u32).to_le_bytes())?;
                file.write_all(&image.bytes)?;
                file.write_all(files)?;
                file.seek(SeekFrom::Current((capacity - size) as i64))?;
                file.write_all(&data[offset..])?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mut permissions = file.metadata()?.permissions();
                    permissions.set_mode(permissions.mode() | ((permissions.mode() & 0o444) >> 2));
                    file.set_permissions(permissions)?;
                }
                Ok(())
            };
            write().map_err(|e| e.to_string())?;
            #[cfg(target_os = "macos")]
            if !Command::new("/usr/bin/codesign")
                .args(["--force", "--sign", "-"])
                .arg(binary)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
            {
                return Err("Could not ad-hoc sign the application with macOS codesign".into());
            }
            Ok(())
        })?;
        self.0 = Some(parts);
        Ok(reused)
    }
}

/// The runtime that a packaged app has on this system. Its last eight bytes
/// say where a program goes and how large it can be.
#[cfg(all(feature = "fast-build", feature = "host"))]
pub const PACKAGED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/own"));

/// A program and its files inside such a runtime, of this system or another
/// one. None when the runtime is broken, and an error when they are too large.
#[cfg(all(feature = "fast-build", feature = "host"))]
pub fn filled(runtime: &[u8], program: &[u8], files: &[u8]) -> Option<Result<Vec<u8>, usize>> {
    let (data, meta) = runtime.split_last_chunk::<8>()?;
    let number =
        |at: usize| u32::from_le_bytes([meta[at], meta[at + 1], meta[at + 2], meta[at + 3]]);
    let (offset, capacity) = (number(0) as usize, number(4) as usize);
    let (before, after) = data.split_at_checked(offset)?;
    if capacity > crate::image_codec::LIMIT {
        return None;
    }
    if program.len() + files.len() > capacity {
        return Some(Err(capacity));
    }
    let mut file = Vec::with_capacity(data.len() + 4 + capacity);
    file.extend_from_slice(before);
    file.extend_from_slice(&(program.len() as u32).to_le_bytes());
    file.extend_from_slice(program);
    file.extend_from_slice(files);
    file.resize(offset + 4 + capacity, 0);
    file.extend_from_slice(after);
    Some(Ok(file))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_copy_host_is_smaller_in_the_cli_but_unchanged_in_output() {
        let original = include_str!("host.rs");
        assert!(COPY_HOST.len() < original.len());
        for recursive in [false, true] {
            let source = Copy { recursive }.rust_source();
            let after_header = source.strip_prefix("#![forbid(unsafe_code)]\n").unwrap();
            let main = after_header.strip_prefix(original).unwrap();
            assert!(main.starts_with("\nfn main() {"));
            assert!(main.contains(&format!("match execute({recursive}, &args)")));
        }
    }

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

    #[cfg(all(feature = "fast-build", feature = "host"))]
    #[test]
    fn a_runtime_takes_a_program_that_fits() {
        let runtime = |offset: u32, capacity: u32| {
            [&b"abcd"[..], &offset.to_le_bytes(), &capacity.to_le_bytes()].concat()
        };
        let full = filled(&runtime(3, 4), b"xy", b"").unwrap().unwrap();
        assert_eq!(full, b"abc\x02\0\0\0xy\0\0d");
        // Files are beside the program, and the length is that of the program.
        let full = filled(&runtime(3, 4), b"xy", b"f").unwrap().unwrap();
        assert_eq!(full, b"abc\x02\0\0\0xyf\0d");
        assert_eq!(filled(&runtime(3, 4), b"12345", b""), Some(Err(4)));
        assert_eq!(filled(&runtime(3, 4), b"123", b"45"), Some(Err(4)));
        assert_eq!(filled(&runtime(5, 4), b"", b""), None);
        assert_eq!(filled(&runtime(3, u32::MAX), b"", b""), None);
        assert_eq!(filled(b"short", b"", b""), None);
    }
}

#[cfg(all(test, feature = "fast-build"))]
#[test]
fn a_derived_template_is_the_one_that_was_built() {
    macro_rules! same {
        ($base:literal, $name:literal) => {{
            let made = crate::template_delta::apply(
                include_bytes!(concat!(env!("OUT_DIR"), $base)),
                include_bytes!(concat!(env!("OUT_DIR"), $name, ".delta")),
            );
            assert!(
                made == include_bytes!(concat!(env!("OUT_DIR"), $name)),
                $name
            );
        }};
    }
    same!("/small", "/medium");
    same!("/small", "/large");
    #[cfg(feature = "host")]
    same!("/host", "/host-large");
    #[cfg(all(feature = "host", fast_gnu_host))]
    same!("/native/host", "/native/host-large");
}
