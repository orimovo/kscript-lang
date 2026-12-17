// Only the embedded bootstrap is interpreted. The remote version pin is data.
use crate::Result;
use std::{
    env,
    process::{Command, ExitCode},
};

#[cold]
pub fn run(human: bool) -> Result<ExitCode> {
    #[cold]
    fn failure() -> serde_json::Value {
        crate::diagnostic(
            "KS_UPDATE",
            "Update failed. Use a managed KScript installation and check the installer output.",
        )
    }
    let exe = env::current_exe().map_err(|_| failure())?;
    let profile = if cfg!(feature = "ide") { "dev" } else { "prod" };
    let cpu = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let current = env!("CARGO_PKG_VERSION");

    #[cfg(unix)]
    let mut command = {
        let mut sh = Command::new("/bin/sh");
        sh.args(["-ec", include_str!("update.sh"), "kscript"])
            .arg(exe)
            .args([
                current,
                env::consts::OS,
                cpu,
                profile,
                if human { "text" } else { "json" },
            ])
            .env_clear();
        sh
    };
    #[cfg(windows)]
    let mut command = {
        let system = env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .ok_or_else(failure)?;
        let mut ps = Command::new(system.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
        ps.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            concat!("& {\n", include_str!("../install.ps1"), "\n} -Update"),
        ])
        .env("KSCRIPT_UPDATE_CLI", exe)
        .env("KSCRIPT_UPDATE_VERSION", current)
        .env("KSCRIPT_UPDATE_PROFILE", profile)
        .env("KSCRIPT_UPDATE_PID", std::process::id().to_string())
        .env("KSCRIPT_UPDATE_FORMAT", if human { "text" } else { "json" })
        .env("KSCRIPT_UPDATE_CPU", cpu);
        ps
    };
    if command.status().is_ok_and(|status| status.success()) {
        Ok(ExitCode::SUCCESS)
    } else {
        Err(failure())
    }
}
