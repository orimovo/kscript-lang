//! Every converted sample of the C# KScript still does what C# did, on the VM
//! and as a built program (`tools/samples.py inventory`).
#![cfg(all(target_os = "linux", feature = "testing", feature = "host"))]
use std::process::Command;

#[test]
fn the_converted_samples_do_what_the_originals_did() {
    crate::support::needs_released_catalogue!();
    let home = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("samples-home");
    let output = Command::new("python3")
        .args(["-B", "tools/samples.py", "native", "--kscript"])
        .arg(env!("CARGO_BIN_EXE_kscript"))
        .env_remove("KSCRIPT_ENV")
        .env("KSCRIPT_HOME", &home)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
