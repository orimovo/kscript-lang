// Shared by the tests that read the library catalogue named by
// KSCRIPT_CATALOG. PR CI uses two catalogues:
// - offline stand-ins that each test builds for itself with `Catalogue` and
//   `stand_in`, written from the protocol specifications and no copies of
//   library sources;
// - the release named by catalogue.json, for cases that run real library
//   code such as the reviewed host adapters, starters and deploy plans.
// Mark such a case with `needs_released_catalogue!()`. It returns early
// without a release. `catalogue_for` runs a stand-in case against the release
// when one is named, which is how the compatibility job compares them. KSCRIPT_REQUIRE_RELEASED_CATALOGUE=1 turns that into a failure
// so the release run can never skip one silently.
#![allow(dead_code, unused_macros)]
use std::{env, fs, path::Path, path::PathBuf};

mod builder;
pub mod program;
#[allow(unused_imports)]
pub use builder::{Catalogue, Package, stand_in};

/// Marks every library of the project in `root` as an installed copy, with the
/// pin of what its folder holds now. The project did not write such a library,
/// so no edit of one is taken without a review.
pub fn installed(root: &Path) {
    use sha2::{Digest, Sha256};
    let read = |path: PathBuf| fs::read_to_string(path).unwrap();
    let digest = |text: &str| format!("{:x}", Sha256::digest(text));
    let json = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
    let mut manifest = json(&read(root.join("kscript.json")));
    for field in ["dependencies", "devDependencies"] {
        let all = manifest.get_mut(field).and_then(|all| all.as_object_mut());
        for dep in all.into_iter().flat_map(|all| all.values_mut()) {
            let Some(path) = dep["path"].as_str() else {
                continue;
            };
            let folder = root.join(path);
            let Ok(own) = fs::read_to_string(folder.join("kscript.json")) else {
                continue;
            };
            let info = json(&own);
            let entry = info["exports"]["."].as_str().unwrap();
            dep["pin"] = serde_json::json!({
                "version": info["version"],
                "sourceSha256": digest(&read(folder.join(entry))),
                "manifestSha256": digest(&own)
            });
        }
    }
    fs::write(root.join("kscript.json"), manifest.to_string()).unwrap();
}

/// Group native probes only in unoptimised default tests. Linux opts in
/// for the shared archive run. Main still compiles each top-level script.
pub fn batch_native() -> bool {
    cfg!(all(not(feature = "fast-build"), debug_assertions))
        && env::var_os("KSCRIPT_TEST_NO_OPT").is_some_and(|v| v == "1")
        && (cfg!(any(windows, target_os = "macos"))
            || env::var_os("KSCRIPT_TEST_BATCH_NATIVE").is_some_and(|v| v == "1"))
}

/// Explicit --native builds can share a link even when the default
/// backend is fast. Keep every separate --fast build in that suite.
pub fn batch_explicit_native() -> bool {
    batch_native()
        || (cfg!(all(feature = "fast-build", debug_assertions))
            && env::var_os("KSCRIPT_TEST_NO_OPT").is_some_and(|v| v == "1")
            && env::var_os("KSCRIPT_TEST_BATCH_NATIVE").is_some_and(|v| v == "1"))
}

/// The catalogue a host-side test runs against: the release named by
/// KSCRIPT_CATALOG when there is one, else `offline`, built here.
pub fn catalogue_for(offline: Catalogue) -> PathBuf {
    match catalogue() {
        Some((path, data)) if data["fixture"] != true => path,
        _ => offline.build(),
    }
}

/// A catalogue whose kscript/mcp fits this host, and whether it is the released
/// one. Without one, `kscript mcp` gets the stand-in and the two small
/// libraries that its tests look up and run.
pub fn mcp_catalogue() -> (PathBuf, bool) {
    if let Some((path, data)) = catalogue()
        && data["fixture"] != true
        && data["files"]["kscript-mcp/src/index.kscript"]
            .as_str()
            .is_some_and(|source| source.contains("answers: list"))
    {
        return (path, true);
    }
    (mcp_stand_in(), false)
}

pub fn mcp_stand_in() -> PathBuf {
    let released = catalogue().filter(|_| released()).map(|(_, data)| data);
    // Only reviewed source may ask the host for a file or a connection.
    let adapter = |name: &str, stand_in: &str| {
        let key = format!("kscript-{name}/src/index.kscript");
        let source = released.as_ref().and_then(|d| d["files"][key].as_str());
        Package::new(&format!("kscript/{name}"), "0.1.0")
            .file("src/index.kscript", source.unwrap_or(stand_in))
    };
    Catalogue::new()
        .add(stand_in::mcp())
        .add(Package::new("kscript/mail", "0.1.0").file(
            "src/index.kscript",
            "/// Builds a stand-in letter.\nexport fn compose(to: email, text: string): string => text\n",
        ))
        .add(adapter(
            "io",
            "export fn readText(path: string): string => hostRead(path)\n",
        ))
        .add(adapter(
            "net",
            "export fn line(s: string): string => hostExchange(s, \"\")\n",
        ))
        .build()
}

/// The catalogue under test and its parsed contents.
pub fn catalogue() -> Option<(PathBuf, serde_json::Value)> {
    let path = PathBuf::from(env::var_os("KSCRIPT_CATALOG")?);
    let data = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
    Some((path, data))
}

/// True for a released catalogue, false for the fixture or none.
pub fn released() -> bool {
    let released = catalogue().is_some_and(|(_, data)| data["fixture"] != true);
    if !released && env::var_os("KSCRIPT_REQUIRE_RELEASED_CATALOGUE").is_some() {
        panic!("this case needs the released catalogue named by catalogue.json");
    }
    released
}

macro_rules! needs_released_catalogue {
    () => {
        if !crate::support::released() {
            eprintln!("skipped: needs the released library catalogue");
            return;
        }
    };
}
#[allow(unused_imports)]
pub(crate) use needs_released_catalogue;

/// Copies a program that the test then starts. A thread that starts another
/// program at the same moment would hand it the open copy, and Linux does not
/// run a file that is open for writing. So a process of its own writes it.
pub fn copy_program(from: impl AsRef<Path>, to: impl AsRef<Path>) {
    let (from, to) = (from.as_ref(), to.as_ref());
    if cfg!(unix) {
        let status = std::process::Command::new("cp").args([from, to]).status();
        assert!(status.unwrap().success(), "{from:?} {to:?}");
    } else {
        std::fs::copy(from, to).unwrap();
    }
}

/// Copies a catalogue package into `dest`. The reviewed host adapters exist
/// only in a released catalogue. A build without `host` uses a forged adapter
/// to show that it is refused.
pub fn adapter(name: &str, dest: &Path) {
    fs::create_dir_all(dest.join("src")).unwrap();
    if name == "mcp" && !mcp_catalogue().1 {
        stand_in::mcp().write_to(dest);
        return;
    }
    if !cfg!(feature = "host") && name != "mcp" && !released() {
        let manifest = serde_json::json!({"schemaVersion":1,"kind":"library","name":format!("kscript/{name}"),"version":"0.1.0","exports":{".":"src/index.kscript"}});
        let code = match name {
            "io" => r#"export fn readText(path: string): string => hostRead(path)"#,
            "net" => r#"export fn line(s: string): string => hostExchange(s, "")"#,
            "redis" => r#"export fn ping(): string => hostExchange("PING", "")"#,
            "process" => r#"export fn run(args: list): any => hostProcess(args)"#,
            _ => unreachable!(),
        };
        fs::write(dest.join("kscript.json"), manifest.to_string()).unwrap();
        fs::write(dest.join("src/index.kscript"), format!("{code}\n")).unwrap();
        return;
    }
    let (_, catalog) = catalogue().expect("set KSCRIPT_CATALOG as described in docs/status.md");
    for key in ["kscript.json", "src/index.kscript"] {
        let source = catalog["files"][format!("kscript-{name}/{key}")]
            .as_str()
            .unwrap();
        fs::write(dest.join(key), source).unwrap();
    }
}

/// How a command that finds mistakes ends: `check` with 1, the others with 3.
pub fn stopped(command: &str) -> i32 {
    if command == "check" { 1 } else { 3 }
}

/// Of the two ways to fail, `check` takes the first and no other command does.
/// A command that failed otherwise, as one written wrong, says nothing here,
/// and nor does a flag that `check` does not take.
pub fn ended(args: &[&str], output: &std::process::Output) {
    let code = output.status.code();
    let flag = String::from_utf8_lossy(&output.stdout).contains("KS_JOBS_NOW");
    if matches!(code, Some(1 | 3)) && args.first() != Some(&"test") && !flag {
        assert_eq!(
            code,
            args.first().map(|command| stopped(command)),
            "{args:?} {output:?}"
        );
    }
}
