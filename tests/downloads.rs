//! The installer, `kscript update` and `kscript chrome` start or unpack what
//! they download, so no part of a download may leave HTTPS. The real scripts
//! run here with the real curl, against release hosts that redirect
//! (`tests/support/releases.py`). `install.ps1` has its own test,
//! `tests/installer/powershell.py`.
#![cfg(unix)]
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

/// Stands in for the installer that a release has for each system.
const SETUP: &str = "#!/bin/sh\necho \"$@\" >\"$KSCRIPT_TEST_MARK\"\n";

struct Release(PathBuf);

impl Drop for Release {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Release {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-downloads-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("files")).unwrap();
        let release = Self(root);
        let mut sums = String::new();
        for os in ["linux", "macos"] {
            for cpu in ["x64", "arm64"] {
                let name = format!("kscript-setup-{os}-{cpu}-prod");
                sums += &format!("{:x}  {name}\n", Sha256::digest(SETUP));
                fs::write(release.0.join("files").join(name), SETUP).unwrap();
            }
        }
        fs::write(release.0.join("files/SHA256SUMS"), sums).unwrap();
        // `update` reads the newest version from the installer on `main`.
        fs::write(
            release.0.join("files/install.sh"),
            "#!/bin/sh\n    version=9.9.9\n",
        )
        .unwrap();
        release
    }

    fn mark(&self) -> PathBuf {
        self.0.join("installed")
    }

    /// Runs a command whose downloads are redirected, and tells how it ended.
    fn run(&self, command: &[&str], path: Option<&Path>, downgrade: bool) -> Value {
        let _ = fs::remove_file(self.mark());
        let mut env = json!({"KSCRIPT_TEST_MARK": self.mark()});
        if let Some(path) = path {
            env["PATH"] = json!(path);
        }
        let plan = json!({"command": command, "folder": self.0.join("files"), "env": env,
            "downgrade": downgrade});
        let output = Command::new("python3")
            .arg("-B")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/support/releases.py"
            ))
            .arg(plan.to_string())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }

    /// It follows redirects, and never to plain HTTP: not one request goes there.
    fn stays_on_https(&self, command: &[&str], path: Option<&Path>, first: &str) {
        let seen = self.run(command, path, false);
        assert_eq!(seen["code"], 0, "{seen}");
        assert!(seen["https"].as_array().unwrap().len() >= 4, "{seen}");
        assert_eq!(seen["http"], json!([]), "{seen}");
        assert!(self.mark().exists(), "{seen}");

        let seen = self.run(command, path, true);
        assert_ne!(seen["code"], 0, "{seen}");
        assert_eq!(seen["https"][0], first, "{seen}");
        assert_eq!(seen["http"], json!([]), "{seen}");
        assert!(!self.mark().exists(), "{seen}");
    }

    fn installs(&self, path: Option<&Path>) {
        let root = self.0.join("home");
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/install.sh");
        let command = [
            "/bin/sh",
            script,
            "--production",
            "--root",
            root.to_str().unwrap(),
        ];
        self.stays_on_https(&command, path, "SHA256SUMS");
    }
}

#[test]
fn the_installer_downloads_over_https_only() {
    Release::new("install").installs(None);
}

/// Without curl it says so and downloads nothing, also where wget is.
#[test]
fn the_installer_needs_curl() {
    let release = Release::new("no-curl");
    let tools = release.0.join("tools");
    fs::create_dir(&tools).unwrap();
    let folders = std::env::var_os("PATH").unwrap();
    for tool in ["uname", "mktemp", "rm", "wc", "chmod", "sh", "wget"] {
        let found = std::env::split_paths(&folders)
            .map(|folder| folder.join(tool))
            .find(|file| file.is_file());
        if let Some(found) = found {
            std::os::unix::fs::symlink(found, tools.join(tool)).unwrap();
        }
    }
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/install.sh");
    let seen = release.run(&["/bin/sh", script, "--production"], Some(&tools), false);
    assert_ne!(seen["code"], 0, "{seen}");
    assert!(
        seen["output"].as_str().unwrap().contains("Install curl"),
        "{seen}"
    );
    assert_eq!(
        (&seen["https"], &seen["http"]),
        (&json!([]), &json!([])),
        "{seen}"
    );
}

#[test]
fn an_update_downloads_over_https_only() {
    let release = Release::new("update");
    let bin = release.0.join("home/bin");
    fs::create_dir_all(&bin).unwrap();
    let cli = bin.join("kscript");
    fs::write(&cli, "").unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(bin.join(".kscript-install"), "0.0.1\n").unwrap();
    let os = std::env::consts::OS;
    // As `src/update.rs` starts it: first for the release lines, then with the
    // release to install.
    let command = |target| {
        [
            "/bin/sh",
            "-ec",
            include_str!("../src/update.sh"),
            "kscript",
            cli.to_str().unwrap(),
            "0.0.1",
            os,
            "x64",
            "prod",
            target,
        ]
    };
    for (downgrade, ends) in [(false, true), (true, false)] {
        let seen = release.run(&command(""), None, downgrade);
        assert_eq!(seen["code"] == 0, ends, "{seen}");
        assert_eq!(seen["https"][0], "install.sh", "{seen}");
        assert_eq!(seen["http"], json!([]), "{seen}");
        assert!(!release.mark().exists(), "{seen}");
    }
    release.stays_on_https(&command("9.9.9"), None, "SHA256SUMS");
}
