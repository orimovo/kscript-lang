#![forbid(unsafe_code)]
#![allow(dead_code)]
mod domain;
mod email;
mod gc;
mod refinement;
mod runtime;
mod values;
mod version;
mod vm;
pub use vm::Op;
pub struct RuleData {
    pub base: &'static str,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub numbers: &'static [i64],
    pub text: &'static [&'static str],
    pub variants: &'static [&'static str],
    pub fields: &'static [(&'static str, &'static str)],
}
pub fn start(bodies: &[(usize, &[Op])], strings: &[&str], slots: &[&[usize]], rules: &[RuleData]) {
    let program = vm::Program {
        bodies: bodies
            .iter()
            .map(|(n, b)| vm::Body {
                slots: *n,
                ops: b.to_vec(),
            })
            .collect(),
        strings: strings.iter().map(|s| (*s).into()).collect(),
        slots: slots.iter().map(|v| v.to_vec()).collect(),
        rules: rules
            .iter()
            .map(|r| refinement::Rule {
                base: r.base,
                min: r.min,
                max: r.max,
                one_of: false,
                numbers: r.numbers.to_vec(),
                text: r.text.iter().map(|x| x.to_string()).collect(),
                variants: r.variants.iter().map(|x| x.to_string()).collect(),
                fields: r
                    .fields
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            })
            .collect(),
    };
    match program.run() {
        Ok(text) => print!("{text}"),
        Err(e) => {
            eprintln!("{} {} {}", e.code, e.body, e.pc);
            std::process::exit(3)
        }
    }
}
