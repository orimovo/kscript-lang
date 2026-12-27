// Cargo's RUSTC_WORKSPACE_WRAPPER for the host test archive only. Compiling
// the whole test profile at level 1 would also optimise the large test
// harnesses, which are built once and run only a fraction of their tests.
use std::{env, ffi::OsString, process::Command};

fn host_cli(args: &[OsString]) -> bool {
    let option = |name: &str, value: &str| args.windows(2).any(|p| p[0] == name && p[1] == value);
    option("--crate-name", "kscript")
        && option("--crate-type", "bin")
        && !args.iter().any(|arg| arg == "--test")
}

fn main() {
    let mut args = env::args_os().skip(1);
    let mut rustc = Command::new(args.next().expect("Cargo supplies rustc"));
    let args: Vec<_> = args.collect();
    rustc.args(&args);
    if host_cli(&args) {
        eprintln!("Optimising the host test CLI with debug checks");
        rustc.args([
            "-Copt-level=1",
            "-Cdebug-assertions=yes",
            "-Coverflow-checks=yes",
        ]);
        // Level 1 also enables local ThinLTO. Skip its cross-unit work
        // for Linux and Windows test CLIs, keeping per-unit optimisation.
        if cfg!(any(windows, target_os = "linux")) {
            rustc.arg("-Clto=off");
        }
    }
    let status = rustc.status().expect("start rustc");
    std::process::exit(status.code().unwrap_or(1));
}

#[test]
fn only_the_cli_is_optimised() {
    let selects = |args: &str| {
        host_cli(
            &args
                .split_whitespace()
                .map(OsString::from)
                .collect::<Vec<_>>(),
        )
    };
    assert!(selects("--crate-name kscript src/main.rs --crate-type bin"));
    assert!(!selects("--crate-name kscript --crate-type bin --test"));
    assert!(!selects("--crate-name it --test"));
    assert!(!selects("--crate-name kscript_fmt --crate-type bin"));
    assert!(!selects("--crate-name build_script_build --crate-type bin"));
    assert!(!selects("-vV"));
}
