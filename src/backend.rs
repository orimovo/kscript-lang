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

pub fn build(code: &str, dest: &std::path::Path) -> Result<(), String> {
    use std::{
        fs,
        io::Write,
        process::{Command, Stdio},
    };
    let target = std::path::absolute(dest).map_err(|e| e.to_string())?;
    if target.try_exists().map_err(|e| e.to_string())? {
        return Err("Output already exists".into());
    }
    let dir = target.with_file_name(format!(
        ".kscript-build-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let result = (|| {
        let binary = dir.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        let mut child = Command::new("rustc")
            .args([
                "--edition=2024",
                "--crate-name",
                "kscript_app",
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
            .arg(&binary)
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Cannot launch rustc: {e}"))?;
        let sent = child.stdin.take().unwrap().write_all(code.as_bytes());
        let status = child.wait().map_err(|e| e.to_string())?;
        if !status.success() || sent.is_err() {
            return Err("Native build failed".into());
        }
        fs::hard_link(&binary, target).map_err(|e| e.to_string())
    })();
    fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
    result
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
