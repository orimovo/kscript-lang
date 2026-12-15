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
