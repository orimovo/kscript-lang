// Build the optional application runtime once on the publisher's machine.
// The Linux and Windows hosts also use Cargo's locked offline dependencies.
// Embed it in the build-capable CLI so linking never trusts project archives.
#![forbid(unsafe_code)]
use std::{env, path::PathBuf, process::Command};
#[path = "src/image_codec.rs"]
mod image_codec;
#[path = "src/pack_codec.rs"]
mod pack_codec;
#[path = "src/template_delta.rs"]
mod template_delta;

// Keep the standalone emitter's Rust sources out of the CLI's read-only
// data in plain text. Only the compiler build creates this stream: comments
// and blank lines are dropped, files are joined by NUL (never present in
// source text) and the result is entropy coded by `pack_codec`.
fn pack(out: &std::path::Path, name: &str, files: &[&str]) {
    let mut text = Vec::new();
    for (i, file) in files.iter().enumerate() {
        println!("cargo:rerun-if-changed={file}");
        if i > 0 {
            text.push(0);
        }
        let source = std::fs::read_to_string(file).unwrap();
        text.extend(pack_codec::strip(&source).bytes());
    }
    std::fs::write(out.join(name), pack_codec::encode(&text)).unwrap();
}

// Every `text!("…")` of the sources, packed (src/texts.rs). The list keeps
// each literal as written, so that the compiler reads the same words.
fn texts(out: &std::path::Path) {
    let mut pending = vec![std::path::PathBuf::from("src")];
    let mut found = std::collections::BTreeMap::new();
    while let Some(path) = pending.pop() {
        println!("cargo:rerun-if-changed={}", path.display());
        if path.is_dir() {
            pending.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
        } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("texts.rs") {
            let source = std::fs::read_to_string(&path).unwrap().replace('\r', "");
            for (at, _) in source.match_indices("text!(") {
                if let Some((words, literal)) = literal(source[at + 6..].trim_start()) {
                    found.insert(words, literal.to_owned());
                }
            }
        }
    }
    let list: String = found
        .values()
        .map(|literal| format!("{literal},\n"))
        .collect();
    let list = format!("const LIST: &[&str] = &[\n{list}];\n");
    std::fs::write(out.join("texts.rs"), list).unwrap();
    let words: Vec<&str> = found.keys().map(String::as_str).collect();
    let packed = pack_codec::encode(words.join("\0").as_bytes());
    std::fs::write(out.join("texts.pack"), packed).unwrap();
}

/// The words of the string literal that `source` starts with, and the literal.
fn literal(source: &str) -> Option<(String, &str)> {
    if let Some(raw) = source.strip_prefix('r') {
        let hashes = raw.len() - raw.trim_start_matches('#').len();
        let body = raw[hashes..].strip_prefix('"')?;
        let close = format!("\"{}", "#".repeat(hashes));
        let end = body.find(&close)?;
        let length = 1 + hashes + 1 + end + close.len();
        return Some((body[..end].to_owned(), &source[..length]));
    }
    let mut rest = source.strip_prefix('"')?.chars();
    let mut words = String::new();
    loop {
        match rest.next()? {
            '"' => {
                let length = source.len() - rest.as_str().len();
                return Some((words, &source[..length]));
            }
            '\\' => match rest.next()? {
                'n' => words.push('\n'),
                't' => words.push('\t'),
                'r' => words.push('\r'),
                '\n' => rest = rest.as_str().trim_start().chars(),
                'u' => {
                    let (code, after) = rest.as_str().strip_prefix('{')?.split_once('}')?;
                    words.push(char::from_u32(u32::from_str_radix(code, 16).ok()?)?);
                    rest = after.chars();
                }
                other @ ('\\' | '"' | '\'') => words.push(other),
                _ => return None,
            },
            other => words.push(other),
        }
    }
}

// The error-code table for `kscript docs` comes from the code itself: every
// "KS_*" literal in the sources, with the first message written beside it.
fn error_table(out: &std::path::Path) {
    fn visit(dir: &std::path::Path, found: &mut std::collections::BTreeMap<String, String>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                visit(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                let bytes = text.as_bytes();
                let mut i = 0;
                while let Some(at) = text[i..].find("\"KS_") {
                    let start = i + at + 1;
                    let Some(end) = text[start..].find('"') else {
                        break;
                    };
                    let code = &text[start..start + end];
                    i = start + end + 1;
                    if code.len() <= "KS_".len()
                        || !code
                            .bytes()
                            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                    {
                        continue;
                    }
                    let message = found.entry(code.to_owned()).or_default();
                    let mut j = i;
                    while j < bytes.len() && (bytes[j] == b',' || bytes[j].is_ascii_whitespace()) {
                        j += 1;
                    }
                    // A packed message is written the same, inside `text!(`.
                    if bytes[j..].starts_with(b"text!(") {
                        j += 6;
                        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                            j += 1;
                        }
                    }
                    if message.is_empty() && j > i && bytes.get(j) == Some(&b'"') {
                        let mut k = j + 1;
                        let mut value = String::new();
                        while k < bytes.len() && bytes[k] != b'"' {
                            if bytes[k] == b'\\' {
                                k += 1;
                                if bytes.get(k) == Some(&b'\n') {
                                    while bytes.get(k).is_some_and(|b| b.is_ascii_whitespace()) {
                                        k += 1;
                                    }
                                    continue;
                                }
                            }
                            if let Some(c) = text[k..].chars().next() {
                                value.push(c);
                                k += c.len_utf8();
                            }
                        }
                        if !value.contains('{') && !value.contains('\t') && !value.contains('\n') {
                            *message = value;
                        }
                    }
                }
            }
        }
    }
    let mut found = std::collections::BTreeMap::new();
    visit(std::path::Path::new("src"), &mut found);
    let table: String = found
        .iter()
        .map(|(code, message)| format!("{code}\t{message}\n"))
        .collect();
    std::fs::write(out.join("errors.tsv"), table).unwrap();
}

// Release builds abort on panic, so nothing reads the unwind tables. Debug
// information in the prebuilt standard library makes LLVM emit them for every
// function anyway, about 190 KB of the CLI. The panic message, its location
// and the exit status do not use them. `INSERT` keeps the default layout. GNU
// ld takes it only through `-T`, and the C startup objects refer to their own tables.
const DISCARD: &str = "SECTIONS { /DISCARD/ : { \
    *(EXCLUDE_FILE(*crtbegin*.o *crtend*.o) .eh_frame) \
    *(.eh_frame.* .gcc_except_table .gcc_except_table.*) } } INSERT AFTER .text;\n";

fn discard_unwind_tables(out: &std::path::Path) -> Option<std::ffi::OsString> {
    let is = |name: &str, value: &str| env::var(name).is_ok_and(|v| v == value);
    // A glibc build with debug information is for a profiler, which reads them.
    let unread = is("CARGO_CFG_TARGET_ENV", "musl")
        || is("CARGO_CFG_TARGET_ENV", "gnu")
            && is("CARGO_CFG_TARGET_OS", "linux")
            && is("DEBUG", "false");
    if !unread || !is("PROFILE", "release") {
        return None;
    }
    let script = out.join("discard-unwind.ld");
    std::fs::write(&script, DISCARD).unwrap();
    println!("cargo:rustc-link-arg-bins=-T{}", script.display());
    let mut flag = std::ffi::OsString::from("-Clink-arg=-T");
    flag.push(script);
    Some(flag)
}

// Release builds for Linux x86-64 are linked with the LLD of the Rust toolchain,
// which rustc itself uses for glibc. It keeps one copy of functions that have the
// same machine code: Rust never promises that two functions have two addresses.
// Without that LLD the build falls back to the linker it had, and is larger.
fn link_once() {
    let is = |name: &str, value: &str| env::var(name).is_ok_and(|v| v == value);
    if !is("CARGO_CFG_TARGET_OS", "linux")
        || !is("CARGO_CFG_TARGET_ARCH", "x86_64")
        || !is("PROFILE", "release")
    {
        return;
    }
    let option = |text: String| println!("cargo:rustc-link-arg-bins={text}");
    // Addresses to correct at the start take a bit each and not 24 bytes. The
    // musl of Rust 1.93 and later reads them. An older one crashes at the start.
    if is("CARGO_CFG_TARGET_ENV", "musl") {
        option("-zpack-relative-relocs".into());
    }
    if env::var("RUSTC_LINKER").is_ok_and(|linker| linker.ends_with("rust-lld")) {
        return option("--icf=all".into());
    }
    if let Some(flags) = folding_flags() {
        for flag in flags {
            option(flag);
        }
    }
}

// Both Cargo and the fast-build templates use the same bundled linker.
fn folding_flags() -> Option<[String; 3]> {
    let found = Command::new(env::var_os("RUSTC")?)
        .args(["--print", "sysroot"])
        .output()
        .ok()?;
    let folder = PathBuf::from(std::str::from_utf8(&found.stdout).ok()?.trim())
        .join("lib/rustlib")
        .join(env::var_os("HOST")?)
        .join("bin/gcc-ld");
    (found.status.success() && folder.is_absolute() && folder.join("ld.lld").is_file()).then(|| {
        [
            format!("-B{}", folder.display()),
            "-fuse-ld=lld".into(),
            "-Wl,--icf=all".into(),
        ]
    })
}

// The parser and the checker recurse, and stop at their nesting limit. Linux and
// macOS give the main thread 8 MiB. Windows gives 1 MiB, which an unoptimised
// build fills before the limit. This reserves addresses and takes no memory.
fn windows_stack() {
    let is = |name: &str, value: &str| env::var(name).is_ok_and(|v| v == value);
    if !is("CARGO_CFG_TARGET_OS", "windows") {
        return;
    }
    let option = if is("CARGO_CFG_TARGET_ENV", "msvc") {
        "/STACK:8388608"
    } else {
        "-Wl,--stack,8388608"
    };
    println!("cargo:rustc-link-arg-bins={option}");
}

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let discard = discard_unwind_tables(&out);
    link_once();
    windows_stack();
    pack(
        &out,
        "runtime.pack",
        &[
            "src/values.rs",
            "src/domain.rs",
            "src/version.rs",
            "src/email.rs",
            "src/gc.rs",
            "src/refinement.rs",
            "src/name.rs",
            "src/form.rs",
            "src/mapped.rs",
            "src/problems.rs",
            "src/faults.rs",
            "src/room.rs",
            "src/title.rs",
            "src/currencies.rs",
            "src/maps.rs",
            "src/runtime.rs",
            "src/codec.rs",
            "src/assign.rs",
            "src/sha256.rs",
            "src/slots.rs",
            "src/memory.rs",
            "src/words.rs",
            "src/regex.rs",
            "meter/src/lib.rs",
            "src/vm/cycle.rs",
            "src/standalone.in",
        ],
    );
    pack(&out, "host.pack", &["src/sockets.rs", "src/system.rs"]);
    // emit-rust exposes the copy host verbatim. Keep comments and whitespace.
    println!("cargo:rerun-if-changed=src/host.rs");
    let copy = pack_codec::encode(include_str!("src/host.rs").as_bytes());
    std::fs::write(out.join("copy-host.pack"), copy).unwrap();
    texts(&out);
    println!("cargo:rerun-if-changed=src/codes.tsv");
    println!("cargo:rerun-if-changed=src/regex.tsv");
    let mut codes = std::fs::read("src/codes.tsv").unwrap();
    codes.push(0);
    codes.extend(std::fs::read("src/regex.tsv").unwrap());
    std::fs::write(out.join("codes.pack"), pack_codec::encode(&codes)).unwrap();
    println!("cargo:rerun-if-changed=build.rs");
    if env::var_os("CARGO_FEATURE_DOCS").is_some() {
        println!("cargo:rerun-if-changed=src");
        error_table(&out);
    }
    println!("cargo:rerun-if-env-changed=KSCRIPT_FAST_TARGET");
    println!("cargo:rustc-check-cfg=cfg(fast_musl)");
    println!("cargo:rustc-check-cfg=cfg(fast_gnu_host)");
    if env::var_os("CARGO_FEATURE_FAST_BUILD").is_none() {
        return;
    }
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=meter");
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
    // Each set of templates takes several seconds of rustc, on every change to
    // src. The sets share no file, so they are built at the same time.
    let discard = discard.as_deref();
    std::thread::scope(|scope| {
        scope.spawn(|| templates(&out, &target, "", discard));
        if env::var_os("CARGO_FEATURE_HOST").is_some() {
            scope.spawn(|| templates(&out, &target, "host", discard));
            scope.spawn(|| templates(&out, &target, "own", discard));
            // The GNU developer distribution can also build a static Linux
            // executable on request. Avoid musl allocator contention in the
            // default host-enabled runtime when running several server workers.
            if host != target {
                let native = out.join("native");
                std::fs::create_dir_all(&native).unwrap();
                println!("cargo:rustc-cfg=fast_gnu_host");
                for feature in ["host", "own"] {
                    let (host, native) = (host.clone(), native.clone());
                    scope.spawn(move || templates(&native, &host, feature, discard));
                }
            }
        }
    });
}

// `feature` is empty for programs without host calls, and `own` for those that
// also have a library's own program.
fn templates(
    out: &std::path::Path,
    target: &str,
    feature: &str,
    discard: Option<&std::ffi::OsStr>,
) {
    let host = !feature.is_empty();
    // These hosts link crates: a socket helper on Linux, the system's random
    // source on Windows. Bare rustc has none, so Cargo builds them.
    let windows = target.contains("-windows-");
    let cargo = host && (windows || target.contains("-linux-"));
    let lib = if cargo {
        // A private target directory keeps the inner build independent of
        // the publisher's lock.
        let dir = out.join(match feature {
            "own" => "runtime-own",
            _ => "runtime",
        });
        let mut command = Command::new(env::var_os("CARGO").unwrap());
        // Built programs on Windows are for size, like those without a host.
        if windows {
            command.env("CARGO_PROFILE_IMAGE_OPT_LEVEL", "s");
        }
        // Keep the optimiser and overflow checks. Use four-byte function
        // alignment for the GNU host runtime to reduce padding between functions.
        let compact =
            target == "x86_64-unknown-linux-gnu" && env::var("PROFILE").as_deref() == Ok("release");
        command
            .args([
                if compact { "rustc" } else { "build" },
                "--lib",
                "--package",
                "kscript-image",
                "--frozen",
                "--profile",
                "image",
                "--features",
                feature,
                "--target",
                target,
                "--target-dir",
            ])
            .arg(&dir);
        if compact {
            // Limit loop padding without changing the inliner.
            command.args([
                "--",
                "-Cllvm-args=-align-all-functions=2",
                "-Cllvm-args=-align-loops=4",
            ]);
        }
        let status = command.status().expect("Cannot build the KScript host");
        assert!(status.success(), "Failed to build the KScript host");
        dir.join(target).join("image")
    } else {
        let dir = out.join(format!("rlib{feature}"));
        std::fs::create_dir_all(&dir).unwrap();
        compile_runtime(&dir, target, feature);
        dir
    };
    use image_codec::{INLINE, LIMIT, MARKER};
    use std::fs;
    let variants: &[(&str, usize)] = match feature {
        "own" => &[("own", 1024 * 1024)],
        "host" => &[("host", 256 * 1024), ("host-large", LIMIT)],
        _ => &[
            ("copy", INLINE),
            ("scalar", INLINE),
            ("small", INLINE),
            ("medium", 256 * 1024),
            ("large", LIMIT),
        ],
    };
    let template = |name: &str, cap: usize| {
        let app = out.join(format!("{name}.exe"));
        let slot = out.join(format!("{name}-capacity"));
        fs::write(slot.with_extension("rs"), cap.to_string()).unwrap();
        let mut command = Command::new(env::var_os("RUSTC").unwrap());
        let mut archive = std::ffi::OsString::from("ks_image=");
        archive.push(lib.join("libks_image.rlib"));
        if cargo {
            command.arg("-L").arg(lib.join("deps"));
        } else {
            command.arg("-L").arg(&lib);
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
        } else if let Some(linker) = env::var_os("RUSTC_LINKER") {
            // Cargo's linker for the target: set when Linux builds for macOS.
            let mut flag = std::ffi::OsString::from("-Clinker=");
            flag.push(linker);
            command.arg(flag);
        }
        if target == "x86_64-unknown-linux-gnu"
            && env::var_os("RUSTC_LINKER").is_none()
            && env::var("PROFILE").as_deref() == Ok("release")
            && let Some(flags) = folding_flags()
        {
            for flag in flags {
                command.arg(format!("-Clink-arg={flag}"));
            }
            // Addresses to correct at the start take a bit each and not 24
            // bytes, as with musl. A built program for GNU needs glibc 2.36,
            // which reads them; an older one refuses it at the start.
            command.arg("-Clink-arg=-Wl,-z,pack-relative-relocs");
        }
        // The crates of a runtime that Cargo built hold bitcode only, for one
        // optimisation of the whole program.
        if cargo {
            command.arg("-Clto=fat");
        }
        // A built program aborts on a panic too.
        command.args(discard);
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
    };
    std::thread::scope(|scope| {
        for &(name, cap) in variants {
            let template = &template;
            scope.spawn(move || template(name, cap));
        }
    });
    // The compiler carries these as what differs from a template of the same
    // program, which has only a smaller slot.
    let deltas: &[(&str, &str)] = match feature {
        "own" => &[],
        "host" => &[("host-large", "host")],
        _ => &[("medium", "small"), ("large", "small")],
    };
    for (name, base) in deltas {
        let read = |name: &str| fs::read(out.join(name)).unwrap();
        let (base, made) = (read(base), read(name));
        let delta = template_delta::encode(&base, &made);
        // The unit test sees only its own build. This covers the one shipped.
        assert!(
            template_delta::apply(&base, &delta) == made,
            "{name}.delta does not give back the template"
        );
        fs::write(out.join(format!("{name}.delta")), delta).unwrap();
    }
}

// The runtime forbids unsafe code. Only the allocator it links is compiled
// without that, so it stays a crate of its own here as well.
fn compile_runtime(out: &std::path::Path, target: &str, feature: &str) {
    println!("cargo:rerun-if-changed=meter/src/terminal.rs");
    println!("cargo:rerun-if-changed=meter/src/links.rs");
    let meter = out.join("libkscript_meter.rlib");
    library(target, "kscript_meter", "meter/src/lib.rs", &meter, &[]);
    let mut link = std::ffi::OsString::from("kscript_meter=");
    link.push(&meter);
    let mut flags: Vec<std::ffi::OsString> = vec!["-Funsafe_code".into(), "--extern".into(), link];
    let features: &[&str] = match feature {
        "own" => &["host", "own"],
        "host" => &["host"],
        _ => &[],
    };
    for name in features {
        flags.extend(["--cfg".into(), format!("feature=\"{name}\"").into()]);
    }
    // Bare rustc does not inherit Cargo's RUSTFLAGS. Include the test
    // clock in standalone host images only in the dedicated test build.
    #[cfg(kscript_socket_test_clock)]
    if !feature.is_empty() {
        flags.extend(["--cfg".into(), "kscript_socket_test_clock".into()]);
    }
    let runtime = out.join("libks_image.rlib");
    library(target, "ks_image", "src/image_runtime.rs", &runtime, &flags);
}

fn library(
    target: &str,
    name: &str,
    source: &str,
    output: &std::path::Path,
    flags: &[std::ffi::OsString],
) {
    let status = Command::new(env::var_os("RUSTC").unwrap())
        .args([
            "--edition=2024",
            "--target",
            target,
            "--crate-name",
            name,
            "--crate-type=rlib",
            "-Copt-level=s",
            "-Ccodegen-units=1",
            "-Cembed-bitcode=no",
            "-Cpanic=abort",
            "-Coverflow-checks=yes",
            "-Cdebuginfo=0",
        ])
        .args(flags)
        .arg(source)
        .arg("-o")
        .arg(output)
        .status()
        .expect("Cannot launch rustc to build the KScript runtime");
    assert!(status.success(), "Failed to build the KScript runtime");
}
