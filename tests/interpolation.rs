use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// Compare the CLI's JSON output with the native process, including the
// instruction responsible for each diagnostic via the VM source map.
fn parity(source: &str, expected: Result<&str, (&str, &str)>) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "ks-interpolate-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&path).unwrap();
    let dir = Fixture(path);
    let script = dir.0.join("main.test.kscript");
    let binary = dir.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
    fs::write(&script, source).unwrap();
    let cli = |command: &str, status: i32| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript"));
        cmd.arg(command).arg(&script);
        if command == "build" {
            cmd.arg("--out").arg(&binary);
        }
        let output = cmd.output().unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let status = if expected.is_ok() { 0 } else { 3 };
    let vm = cli("run", status);
    cli("build", 0);
    let native = Command::new(&binary).output().unwrap();
    assert_eq!(native.status.code(), Some(status), "{native:?}");
    match expected {
        Ok(text) => {
            assert_eq!(vm["result"]["output"], text);
            assert_eq!(
                String::from_utf8(native.stdout).unwrap(),
                format!("{text}\n")
            );
            assert!(native.stderr.is_empty());
        }
        Err((code, span)) => {
            let error = &vm["diagnostics"][0];
            let start = source.rfind(span).unwrap();
            assert_eq!(error["code"], code, "{error}");
            assert_eq!(error["start"], start);
            assert_eq!(error["end"], start + span.len());
            let bytecode = cli("bytecode", 0);
            let pc = bytecode["result"]["bodies"][0]["instructions"]
                .as_array()
                .unwrap()
                .iter()
                .position(|op| op["start"] == start && op["end"] == start + span.len())
                .unwrap();
            assert_eq!(
                String::from_utf8(native.stderr).unwrap(),
                format!("{code} (function 0, instruction {pc})\n")
            );
            assert!(native.stdout.is_empty());
        }
    }
}

#[test]
fn mixed_values_and_empty_fields() {
    parity(
        r#"
let address: email = " Jo@EXAMPLE.COM "
let name = @Jo
let path: filePath = "./🧭/<a&b>"
let minimum = -9223372036854775807 - 1
let empty = ""
let details = {z: [GBP19.99, -90s, 250ms], a: [null, true, 1.25, []]}
echo "{empty}{address} {name} {path}{empty}"
echo "{minimum} {-42} {0} {details}"
echo "{-GBP0.05} {5m + 30s} {false} {null}"
echo "{empty}{empty}"
"#,
        Ok(concat!(
            "Jo@example.com @jo ./🧭/<a&b>\n",
            "-9223372036854775808 -42 0 {a: [null, true, 1.25, []], z: [GBP 19.99, -1m30s, 0.25s]}\n",
            "GBP -0.05 5m30s false null\n",
        )),
    );
}

#[test]
fn repeated_joins_preserve_aliases_and_unicode_lengths() {
    parity(
        r#"
let prefix = "🦀🦀🦀🦀🦀"
var line = "{prefix}/00"
let saved = [line]
let path: filePath = line
for i in 100..110 {
    line = "{prefix}{i}"
}
let price = KWD1.001
let address: email = "LongName@EXAMPLE-DOMAIN.COM"
echo "{saved[0]} {line} {path.name} {line.length}"
echo "{address} {price} {address.domain} {price.currency}"
"#,
        Ok(concat!(
            "🦀🦀🦀🦀🦀/00 🦀🦀🦀🦀🦀109 00 8\n",
            "LongName@example-domain.com KWD 1.001 example-domain.com KWD"
        )),
    );
}

#[test]
fn interpolation_workloads() {
    parity(
        include_str!("../examples/bench/interpolate.kscript"),
        Ok("<li>99999: User 99999</li>"),
    );
    parity(
        include_str!("../examples/bench/mixed.kscript"),
        Ok("9999: @joan Joan@example.com 5m GBP 19.50 [1, 2, 3] ✓"),
    );
}

#[test]
fn depth_boundary() {
    let script = |depth| {
        format!(
            r#"
var nested = []
for i in 0..{depth} {{ nested = [nested] }}
echo "{{nested}}"
"#
        )
    };
    parity(
        &script(64),
        Ok(&format!("{}{}", "[".repeat(65), "]".repeat(65))),
    );
    parity(&script(65), Err(("KS_VALUE_LIMIT", "[nested]")));
}

// After 18 doublings, tile has 2^18 scalars at four bytes each. The
// accumulated body is one tile character shorter, leaving four bytes free.
const MULTIBYTE: &str = r#"
var body = ""
var tile = "🦀"
for i in 0..18 {
    body += tile
    tile += tile
}
let below = "{body}€"
let full = "{body}🦀"
"#;

#[test]
fn aggregate_byte_limit() {
    parity(
        &format!(
            "{MULTIBYTE}\nassert(full == tile)\nassert(below == body + '€')\necho \"{{below.length}} {{full.length}}\""
        ),
        Ok("262144 262144"),
    );
    parity(
        &format!("{MULTIBYTE}\necho \"{{full}}a\""),
        Err(("KS_RESOURCE_LIMIT", r#""{full}a""#)),
    );
}

#[test]
fn oversized_operand_and_error_precedence() {
    let huge = "🦀".repeat(1 << 18) + "x";
    let prefix = format!("{MULTIBYTE}\nlet huge = '{huge}'\n");
    for (expr, code) in [
        (r#""{full}{huge}""#, "KS_VALUE_LIMIT"),
        (r#""{full}x{huge}""#, "KS_RESOURCE_LIMIT"),
    ] {
        parity(&format!("{prefix}echo {expr}"), Err((code, expr)));
    }
}
