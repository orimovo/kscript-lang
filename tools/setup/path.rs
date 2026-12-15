//! PATH updates apply to the default installation only. Setup never sources a profile.
use super::Result;
use std::{env, path::Path};

pub fn configure(bin: &Path, persist: bool) -> Option<String> {
    let separator = if cfg!(windows) { ';' } else { ':' };
    let Some(dir) = bin
        .to_str()
        .filter(|s| !s.contains(separator) && !s.chars().any(char::is_control))
    else {
        eprintln!("Cannot add this directory to PATH safely. Use the full executable path.");
        return None;
    };
    if persist && let Err(error) = save(bin) {
        eprintln!("Could not update PATH ({error}). Add the bin directory manually.");
    }
    if env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|p| {
        if cfg!(windows) {
            p.as_os_str().eq_ignore_ascii_case(bin.as_os_str())
        } else {
            p == bin
        }
    }) {
        return None;
    }
    #[cfg(windows)]
    return Some(format!(
        "$env:Path = '{};' + $env:Path",
        dir.replace('\'', "''")
    ));
    #[cfg(unix)]
    if shell() == "fish" {
        let escaped = dir.replace('\\', "\\\\").replace('\'', "\\'");
        Some(format!("set -gx PATH '{escaped}' $PATH"))
    } else {
        Some(format!(
            "export PATH='{}'${{PATH:+\":$PATH\"}}",
            dir.replace('\'', "'\\''")
        ))
    }
}

#[cfg(unix)]
fn shell() -> String {
    env::var_os("SHELL")
        .as_deref()
        .and_then(|s| Path::new(s).file_name())
        .and_then(|s| s.to_str())
        .unwrap_or(if cfg!(target_os = "macos") {
            "zsh"
        } else {
            "sh"
        })
        .to_owned()
}

#[cfg(unix)]
fn save(bin: &Path) -> Result<()> {
    use std::{fs, io, path::PathBuf};
    // No user-supplied bytes enter the startup code. The guard handles login
    // shells that read multiple files, nested shells and repeated sourcing.
    const POSIX: &str = r#"case ":${PATH-}:" in *":$HOME/.kscript/bin:"*) ;; *) export PATH="$HOME/.kscript/bin${PATH:+:$PATH}" ;; esac"#;
    const FISH: &str =
        r#"contains -- "$HOME/.kscript/bin" $PATH; or set -gx PATH "$HOME/.kscript/bin" $PATH"#;
    let home = bin.ancestors().nth(2).ok_or("Missing home directory")?;
    let location = |key: &str, fallback: PathBuf| -> Result<PathBuf> {
        let dir = env::var_os(key)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or(fallback);
        if !dir.is_absolute() {
            return Err(format!("{key} must be an absolute directory").into());
        }
        Ok(dir)
    };
    let mut entries = Vec::new();
    match shell().as_str() {
        "zsh" => {
            let dir = location("ZDOTDIR", home.to_owned())?;
            fs::create_dir_all(&dir)?;
            entries.push((dir.join(".zshrc"), POSIX));
            entries.push((dir.join(".zprofile"), POSIX));
        }
        "bash" => {
            entries.push((home.join(".bashrc"), POSIX));
            // Bash reads only the first existing login profile. Never create
            // a higher-priority file that would hide the user's profile.
            for name in [".bash_profile", ".bash_login", ".profile"] {
                let file = home.join(name);
                if name == ".profile"
                    || !matches!(file.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound)
                {
                    entries.push((file, POSIX));
                    break;
                }
            }
        }
        "fish" => {
            let dir = location("XDG_CONFIG_HOME", home.join(".config"))?.join("fish/conf.d");
            fs::create_dir_all(&dir)?;
            entries.push((dir.join("kscript.fish"), FISH));
        }
        _ => entries.push((home.join(".profile"), POSIX)),
    }
    for (file, snippet) in entries {
        match append(&file, snippet) {
            Ok(()) => println!("  PATH     {}", file.display()),
            Err(error) => eprintln!("Could not update PATH in {} ({error}).", file.display()),
        }
    }
    Ok(())
}

#[cfg(unix)]
fn append(file: &Path, snippet: &str) -> Result<()> {
    use std::{
        fs,
        io::{self, Write},
        os::unix::fs::{MetadataExt, OpenOptionsExt},
    };
    let mut options = fs::OpenOptions::new();
    options.append(true).mode(0o600);
    match file.symlink_metadata() {
        Ok(meta) => {
            if !meta.is_file() || meta.nlink() != 1 {
                return Err("refusing a linked or non-regular startup file".into());
            }
            let bytes = fs::read(file)?;
            if bytes
                .split(|b| *b == b'\n')
                .any(|line| line.trim_ascii() == snippet.as_bytes())
            {
                return Ok(());
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            options.create_new(true);
        }
        Err(e) => return Err(e.into()),
    }
    options
        .open(file)?
        .write_all(format!("\n# KScript\n{snippet}\n").as_bytes())?;
    Ok(())
}

#[cfg(windows)]
fn save(bin: &Path) -> Result<()> {
    use std::process::{Command, Stdio};
    let system = env::var_os("SystemRoot").ok_or("SystemRoot is missing")?;
    let powershell = Path::new(&system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    if !powershell.is_absolute() {
        return Err("Expected an absolute SystemRoot".into());
    }
    let status = Command::new(powershell)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            concat!(
                include_str!("path.ps1"),
                r#"
$key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
try { Add-KScriptUserPath $key $env:KSCRIPT_SETUP_BIN } finally { $key.Dispose() }
"#
            ),
        ])
        .env("KSCRIPT_SETUP_BIN", bin)
        .stdin(Stdio::null())
        .status()?;
    if !status.success() {
        return Err(format!("Windows PowerShell exited with {status}").into());
    }
    println!("  PATH     Windows user PATH");
    Ok(())
}
