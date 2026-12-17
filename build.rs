// Build the optional application runtime once on the publisher's machine.
// The Linux stream host also uses Cargo's locked offline dependencies.
// Embed it in the build-capable CLI so linking never trusts project archives.
#![forbid(unsafe_code)]
use std::{env, path::PathBuf, process::Command};
#[path = "src/image_codec.rs"]
mod image_codec;

// Keep the standalone emitter's largest Rust source out of the CLI's
// read-only data in plain text. Only the compiler build creates this stream.
// Embedded runtime sources are stored with back-references. FF cannot occur
// in UTF-8 text, so it marks a copy of `length` bytes from `distance` back.
fn pack(out: &std::path::Path, name: &str, files: &[&str]) {
    let mut text = Vec::new();
    for (i, file) in files.iter().enumerate() {
        println!("cargo:rerun-if-changed={file}");
        if i > 0 {
            // NUL separates files. It never occurs in compiler source text.
            text.push(0);
        }
        text.extend(std::fs::read(file).unwrap());
    }
    let bytes = &text[..];
    let mut offsets = std::collections::HashMap::new();
    let mut packed = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if let Some(key) = bytes.get(i..i + 5)
            && let Some(previous) = offsets.insert(key, i)
            && let Ok(distance) = u16::try_from(i - previous)
        {
            let length = bytes[previous..]
                .iter()
                .zip(&bytes[i..])
                .take(usize::from(distance).min(255))
                .take_while(|(a, b)| a == b)
                .count();
            if length >= 5 {
                packed.extend([0xff, length as u8]);
                packed.extend(distance.to_le_bytes());
                i += length;
                continue;
            }
        }
        packed.push(bytes[i]);
        i += 1;
    }
    std::fs::write(out.join(name), packed).unwrap();
}

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    pack(&out, "values.pack", &["src/values.rs"]);
    pack(
        &out,
        "runtime.pack",
        &[
            "src/domain.rs",
            "src/version.rs",
            "src/email.rs",
            "src/gc.rs",
            "src/refinement.rs",
            "src/runtime.rs",
        ],
    );
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=KSCRIPT_FAST_TARGET");
    println!("cargo:rustc-check-cfg=cfg(fast_musl)");
    println!("cargo:rustc-check-cfg=cfg(fast_gnu_host)");
    if env::var_os("CARGO_FEATURE_FAST_BUILD").is_none() {
        return;
    }
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=image/Cargo.toml");
    println!("cargo:rerun-if-changed=Cargo.lock");
    let host = env::var("TARGET").unwrap();
    let target = env::var("KSCRIPT_FAST_TARGET")
        .ok()
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| host.clone());
    if target == "x86_64-unknown-linux-musl" {
        assert!(host == target || host == "x86_64-unknown-linux-gnu");
        println!("cargo:rustc-cfg=fast_musl");
    } else {
        assert_eq!(host, target, "Unsupported fast-build target");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    templates(&out, &target, false);
    if env::var_os("CARGO_FEATURE_HOST").is_some() {
        templates(&out, &target, true);
        // The GNU developer distribution can also build a static Linux
        // executable on request. Avoid musl allocator contention in the
        // default host-enabled runtime when running several server workers.
        if host != target {
            let native = out.join("native");
            std::fs::create_dir_all(&native).unwrap();
            templates(&native, &host, true);
            println!("cargo:rustc-cfg=fast_gnu_host");
        }
    }
}

fn templates(out: &std::path::Path, target: &str, host: bool) {
    let lib = if host && target.contains("-linux-") {
        // A private target directory keeps the inner build independent of
        // the publisher's lock. Only this template needs a socket helper.
        let dir = out.join("runtime");
        let status = Command::new(env::var_os("CARGO").unwrap())
            .args([
                "build",
                "--package",
                "kscript-image",
                "--frozen",
                "--profile",
                "image",
                "--features",
                "host",
                "--target",
                target,
                "--target-dir",
            ])
            .arg(&dir)
            .status()
            .expect("Cannot build the KScript stream host");
        assert!(status.success(), "Failed to build the KScript stream host");
        dir.join(target).join("image")
    } else {
        compile_runtime(out, target, host);
        out.to_owned()
    };
    use image_codec::{INLINE, LIMIT, MARKER};
    use std::fs;
    let variants: &[(&str, usize)] = if host {
        &[("host", 256 * 1024), ("host-large", LIMIT)]
    } else {
        &[
            ("copy", INLINE),
            ("scalar", INLINE),
            ("small", INLINE),
            ("medium", 256 * 1024),
            ("large", LIMIT),
        ]
    };
    for &(name, cap) in variants {
        let app = out.join(format!("{name}.exe"));
        let slot = out.join("capacity");
        fs::write(slot.with_extension("rs"), cap.to_string()).unwrap();
        let mut command = Command::new(env::var_os("RUSTC").unwrap());
        let mut archive = std::ffi::OsString::from("ks_image=");
        archive.push(lib.join("libks_image.rlib"));
        if lib != out {
            command.arg("-L").arg(lib.join("deps"));
        }
        command
            .env("KSCRIPT_SLOT", slot)
            .args([
                "--edition=2024",
                "--target",
                target,
                "-Copt-level=s",
                "-Cpanic=abort",
                "-Coverflow-checks=yes",
                "-Cstrip=symbols",
                "--extern",
            ])
            .arg(archive);
        if target == "x86_64-unknown-linux-musl" {
            command.arg("-Clinker=rust-lld");
        }
        if matches!(name, "scalar" | "copy") {
            command.arg("--cfg").arg(name);
        }
        assert!(
            command
                .arg("src/image_template.rs")
                .arg("-o")
                .arg(&app)
                .status()
                .unwrap()
                .success()
        );
        // Remove padding while embedded in the CLI. Store the only insertion
        // point at build time, never search for markers in user data.
        let mut bytes = fs::read(app).unwrap();
        let mut offsets = bytes
            .windows(MARKER.len())
            .enumerate()
            .filter_map(|(n, s)| (s == MARKER).then_some(n));
        let index = offsets.next().expect("Missing program slot");
        assert!(offsets.next().is_none());
        assert!(
            bytes[index + MARKER.len()..index + 4 + cap]
                .iter()
                .all(|&b| b == 0)
        );
        bytes.drain(index..index + 4 + cap);
        bytes.extend_from_slice(&(index as u32).to_le_bytes());
        bytes.extend_from_slice(&(cap as u32).to_le_bytes());
        fs::write(out.join(name), bytes).unwrap();
    }
}

fn compile_runtime(out: &std::path::Path, target: &str, host: bool) {
    let mut rustc = Command::new(env::var_os("RUSTC").unwrap());
    if host {
        rustc.args(["--cfg", "feature=\"host\""]);
    }
    let status = rustc
        .args([
            "--edition=2024",
            "--target",
            target,
            "--crate-name=ks_image",
            "--crate-type=rlib",
            "-Copt-level=s",
            "-Ccodegen-units=1",
            "-Cembed-bitcode=no",
            "-Cpanic=abort",
            "-Coverflow-checks=yes",
            "-Cdebuginfo=0",
            "-Funsafe_code",
            "src/image_runtime.rs",
            "-o",
        ])
        .arg(out.join("libks_image.rlib"))
        .status()
        .expect("Cannot launch rustc to build the KScript runtime");
    assert!(status.success(), "Failed to build the KScript runtime");
}
