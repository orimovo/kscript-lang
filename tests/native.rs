use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Script {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-domains-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let script = Self(dir);
        fs::write(script.0.join("main.test.kscript"), source).unwrap();
        script
    }

    fn invoke(&self, action: &str, args: &[&str], status: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .arg(action)
            .arg(self.0.join("main.test.kscript"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let mut json: Value = serde_json::from_slice(&output.stdout).unwrap();
        if status == 0 {
            json["result"].take()
        } else {
            json["diagnostics"][0].take()
        }
    }

    fn native(&self) -> std::process::Output {
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        Command::new(binary).output().unwrap()
    }
}

#[test]
fn checked_network_values_and_version_precedence_on_both_backends() {
    let s = Script::new(
        r#"
let site: cidr = "192.168.0.99/24"
let ip: ip = "192.168.0.12"
assert(ip in site)
assert(ip->in("0.0.0.0/0"))
assert(site == "192.168.0.0/24")
assert(site.last - ip == 243)
assert(ip > "192.168.0.9")
assert(3 + ip == "192.168.0.15")
assert(ip - 3 == "192.168.0.9")
assert(ip.isPrivate and not ip.isLoopback)
let all: cidr = "::/0"
let local: ip = "[::1]"
assert(local.version == 6 and local.isLoopback)
assert(all->contains(local) and not all->contains(ip))
assert(all.last == "ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff")
let one: cidr = "2001:db8::c/128"
assert(one.network == one.last and one.size == 1)
let v: semver = "v1.10.0-rc.10+abc"
assert(v > "1.10.0-rc.2" and v < "1.10.0")
assert(v == "1.10.0-rc.10+build.2" and v != "1.10.0-rc.9")
assert(v->bump("patch") == "1.10.0")
assert(v->compare("1.9.0") == 1)
assert(v->satisfies(">=1.9.0 <2.0.0") and not v->satisfies("~1.10"))
assert(v->satisfies("0.x || ^1.2.0") and not v->satisfies("1.9.*"))
let init: semver = "0.0.3"
assert(not init->satisfies("^0.0.2"))
assert(init->satisfies("^0.0.3"))
let tag: slug = "order-by-id"
let code: hex = "0x00fF"
let hw: mac = "001a.2B3C.4d5e"
let port: port = 443
let lo: port = "80"
assert(port > lo and port == 443)
assert(code.bytes == 2 and code->toNumber() == 255)
let text: string = code
assert(text == "00ff")
// A live component carries each changed field as JSON.
let kept = [ip->toJson(), site->toJson(), hw->toJson(), port->toJson(), v->toJson(), code->toJson(), tag->toJson()]
for text in kept { assert(text->parseJson()->type() == "string") }
assert(tag->toJson()->parseJson() == "order-by-id")
echo tag.words->join(" ")
echo "{site} {site.size} {v} {v.prerelease} {hw} {port}"
"#,
    );
    let expected = "order by id\n192.168.0.0/24 256 1.10.0-rc.10+abc rc.10 00:1a:2b:3c:4d:5e 443";
    assert_eq!(s.invoke("run", &[], 0)["output"], expected);
    let out = s.native();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, format!("{expected}\n").as_bytes());
}

#[test]
fn malformed_literals_and_dynamic_boundaries_have_precise_diagnostics() {
    for (kind, literal, code) in [
        ("ip", "'1.2.3.999'", "KS_IP"),
        ("ip", "'fe80::1%7'", "KS_IP"),
        ("cidr", "'::1/129'", "KS_CIDR"),
        ("cidr", "'127.0.0.1/33'", "KS_CIDR"),
        ("semver", "'1.2.03'", "KS_SEMVER"),
        ("semver", "'1.2.3-rc..1'", "KS_SEMVER"),
        ("hex", "'0x'", "KS_HEX"),
        ("hex", "'aZ'", "KS_HEX"),
        ("mac", "'abcd'", "KS_MAC"),
        ("port", "0", "KS_PORT"),
        ("port", "65536", "KS_PORT"),
        ("slug", "'bad--tag'", "KS_SLUG"),
    ] {
        let prefix = format!("// 🧭\nlet x: {kind} = ");
        let s = Script::new(&format!("{prefix}{literal}"));
        let error = s.invoke("check", &[], 3);
        assert_eq!(error["code"], code);
        assert_eq!(error["start"], prefix.len());
        assert_eq!(error["end"], prefix.len() + literal.len());
    }
    for (i, (source, code)) in [
        ("let ip: ip = '255.255.255.255'\necho ip + 1", "KS_OVERFLOW"),
        ("let data = '1.2'\nlet v: semver = data", "KS_SEMVER"),
        (
            "let v: semver = '1.0.0'\necho v->satisfies('^broken')",
            "KS_SEMVER_RANGE",
        ),
        (
            "let a: ip = '::1'\nlet b: ip = '127.0.0.1'\necho a - b",
            "KS_IP_VERSION",
        ),
        (
            "let raw: hex = 'FFFFFFFFFFFFFFFF'\necho raw->toNumber()",
            "KS_OVERFLOW",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let s = Script::new(source);
        assert_eq!(s.invoke("run", &[], 3)["code"], code);
        if i < 2 {
            let out = s.native();
            assert_eq!(out.status.code(), Some(3));
            assert!(String::from_utf8(out.stderr).unwrap().starts_with(code));
        }
    }
}

#[test]
fn editor_offers_typed_members_once() {
    for (t, suffix, item) in [
        ("ip", ".isL", "isLoopback"),
        ("cidr", "->con", "contains()"),
        ("semver", "->sat", "satisfies()"),
        ("slug", ".wo", "words"),
        ("hex", "->toN", "toNumber()"),
    ] {
        let prefix = format!("fn demo(value: {t}) => value{suffix}");
        let s = Script::new(&format!("{prefix}XX"));
        let result = s.invoke("complete", &[&prefix.len().to_string()], 0);
        assert_eq!(result["items"], json!([item]));
        assert_eq!(result["end"], prefix.len() + 2);
    }
}

#[test]
fn method_results_cannot_bypass_nested_collection_limits() {
    let script = Script::new("var x = {}\nfor i in 0..100 { x = x->set('item', x) }");
    assert_eq!(script.invoke("run", &[], 3)["code"], "KS_VALUE_LIMIT");
    let native = script.native();
    assert_eq!(native.status.code(), Some(3));
    assert!(native.stderr.starts_with(b"KS_VALUE_LIMIT "));
}
