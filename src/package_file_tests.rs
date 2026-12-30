use super::*;
use ed25519_dalek::{Signer, SigningKey};

/// A throwaway key. Never a release key.
fn key() -> SigningKey {
    SigningKey::from_bytes(&[7; 32])
}

fn files() -> BTreeMap<String, String> {
    [
        (
            "kscript.json",
            r#"{"name":"kscript/probe","version":"1.0.0"}"#,
        ),
        (
            "src/index.kscript",
            "export fn made(): string => \"é\u{1}\t\"\n",
        ),
    ]
    .map(|(path, text)| (path.to_owned(), text.to_owned()))
    .into()
}

fn signed(body: &[u8], files: &BTreeMap<String, String>) -> (Vec<u8>, String, u64) {
    let (digest, size) = (digest(files), size(files));
    let pin = Pin {
        name: "kscript/probe",
        version: "1.0.0",
        digest: &digest,
        size,
    };
    let claim = Claim {
        pin,
        bytes: &hex(body),
    };
    let signature = key().sign(claim.signed_text().as_bytes());
    let digits: String = signature
        .to_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let mut file = format!("{WORD} {digits}\n").into_bytes();
    file.extend_from_slice(body);
    (file, digest, size)
}

fn public(key: &SigningKey) -> String {
    let bytes = key.verifying_key().to_bytes();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn publisher(claim: &Claim, signature: &[u8; 64]) -> bool {
    signed_by(Some(&public(&key())), claim, signature)
}

#[test]
fn only_the_publishers_signature_of_these_values_vouches() {
    let (file, digest, size) = signed(body().as_bytes(), &files());
    let other = public(&SigningKey::from_bytes(&[8; 32]));
    let mut wrong = file.clone();
    wrong[19] = if wrong[19] == b'0' { b'1' } else { b'0' };
    let right = public(&key());
    let zero = "0".repeat(64);
    for (file, key, holds) in [
        (&file, Some(right.as_str()), true),
        (&wrong, Some(right.as_str()), false),
        (&file, Some(other.as_str()), false),
        (&file, Some(zero.as_str()), false),
        (&file, None, false),
    ] {
        let pin = Pin {
            name: "kscript/probe",
            version: "1.0.0",
            digest: &digest,
            size,
        };
        let opened = open(file, pin, &|claim, signature| {
            signed_by(key, claim, signature)
        });
        assert_eq!(opened.is_ok(), holds, "{key:?}");
    }
}

fn open_as(file: &[u8], digest: &str, size: u64, version: &str) -> Result<Files> {
    let pin = Pin {
        name: "kscript/probe",
        version,
        digest,
        size,
    };
    open(file, pin, &publisher)
}

fn reason(result: Result<Files>) -> Value {
    result.unwrap_err()["reason"].clone()
}

fn body() -> String {
    encode("kscript/probe", "1.0.0", &files())
}

#[test]
fn a_signed_package_opens_as_it_was_written() {
    let (file, digest, size) = signed(body().as_bytes(), &files());
    assert_eq!(file.len() - body().len(), 148);
    let opened = open_as(&file, &digest, size, "1.0.0").unwrap();
    assert_eq!(opened.0, files());
}

#[test]
fn files_at_hand_are_judged_as_their_package_file_is() {
    let (file, digest, size) = signed(body().as_bytes(), &files());
    let head = &file[..148];
    let mut changed = files();
    changed.insert(
        "src/index.kscript".into(),
        "export fn made(): int => 1\n".into(),
    );
    let mut more = files();
    more.insert("src/extra.kscript".into(), String::new());
    for held in [files(), changed, more] {
        let pin = Pin {
            name: "kscript/probe",
            version: "1.0.0",
            digest: &digest,
            size,
        };
        let mut whole = head.to_vec();
        whole.extend_from_slice(encode(pin.name, pin.version, &held).as_bytes());
        let read = open(&whole, pin, &publisher).map(|_| ());
        let at_hand = open_files(head, &held, pin, &publisher);
        assert_eq!(at_hand.is_ok(), held == files());
        assert_eq!(
            at_hand.map_err(|e| e["reason"].clone()),
            read.map_err(|e| e["reason"].clone())
        );
    }
}

#[test]
fn a_text_is_quoted_as_serde_json_quotes_it() {
    let all: String = (0..=0x7f_u8)
        .map(char::from)
        .chain("é\u{2028}日😀".chars())
        .collect();
    for text in [all.as_str(), "", "\"", "plain", "é\né"] {
        let mut out = String::new();
        quote(text, &mut out);
        assert_eq!(out, serde_json::to_string(text).unwrap());
    }
}

#[test]
fn nothing_is_read_before_the_publisher_vouches_for_it() {
    // Not JSON at all: the refusal is about the publisher, not the bytes.
    let (mut file, digest, size) = signed(b"{", &files());
    *file.last_mut().unwrap() = b'[';
    assert_eq!(reason(open_as(&file, &digest, size, "1.0.0")), "publisher");
    let (file, digest, size) = signed(body().as_bytes(), &files());
    for (digest, size, version) in [
        (digest.as_str(), size, "1.0.1"),
        (digest.as_str(), size + 1, "1.0.0"),
        (&format!("k1:{}", "0".repeat(64)), size, "1.0.0"),
    ] {
        assert_eq!(reason(open_as(&file, digest, size, version)), "publisher");
    }
}

#[test]
fn only_one_encoding_is_accepted() {
    let good = body();
    for other in [
        good.replace("é", "\\u00e9"),
        good.replace("/probe\"", "\\/probe\""),
        good.replace("\"format\":1", "\"format\": 1"),
        good.replace("\"format\":1", "\"format\":1.0"),
        good.replace("\"format\":1", "\"extra\":1,\"format\":1"),
        good.replace("\"format\":1", "\"format\":1,\"format\":1"),
        format!("{good}\n"),
    ] {
        let (file, digest, size) = signed(other.as_bytes(), &files());
        let got = reason(open_as(&file, &digest, size, "1.0.0"));
        assert_eq!(got, "encoding", "{other}");
    }
}

#[test]
fn the_first_line_has_one_form() {
    let (file, digest, size) = signed(body().as_bytes(), &files());
    let upper = [
        &file[..19],
        &file[19..147].to_ascii_uppercase(),
        &file[147..],
    ]
    .concat();
    let windows = [&file[..147], b"\r\n", &file[148..]].concat();
    for bad in [upper, windows, file[..148].to_vec()] {
        assert!(open_as(&bad, &digest, size, "1.0.0").is_err());
    }
}

#[test]
fn names_versions_and_paths_keep_to_their_form() {
    for name in ["kscript/http", "kscript/test-app", "kscript/a2"] {
        assert!(name_fits(name), "{name}");
    }
    for name in [
        "acme/http",
        "kscript/",
        "kscript/-a",
        "kscript/a--b",
        "kscript/A",
        "kscript/a/b",
    ] {
        assert!(!name_fits(name), "{name}");
    }
    for version in ["0.1.0", "1.2.3-rc.18", "1.0.0-alpha-1"] {
        assert!(version_fits(version), "{version}");
    }
    for version in [
        "v1.0.0",
        "1.0",
        "01.0.0",
        "1.0.0+b",
        "1.0.0-rc.01",
        "1.0.0-RC",
        "1.0.0-",
        "9223372036854775808.0.0",
    ] {
        assert!(!version_fits(version), "{version}");
    }
    let long = "a".repeat(121);
    for path in [
        "../x",
        "a/../b",
        "/a",
        "a//b",
        ".env",
        "a.",
        "con",
        "a/Nul.txt",
        "com1",
        "a b",
        "a\\b",
        "a:b",
        &long,
        "a/b/c/d/e/f/g/h/i",
    ] {
        assert!(!path_fits(path), "{path}");
    }
    assert!(path_fits("src/index.kscript") && path_fits("console.kscript"));
    // As the publisher's signer: the numbered devices start at 1.
    assert!(path_fits("com0") && path_fits("lpt0.txt") && !path_fits("lpt9"));
    for together in [["a", "A"], ["src/a", "SRC/b"], ["a", "A/b"], ["a/b", "a"]] {
        assert!(!apart(together.into_iter()), "{together:?}");
    }
    assert!(apart(["src/a", "src/b", "kscript.json"].into_iter()));
}

#[test]
fn the_manifest_names_the_same_package_once() {
    for manifest in [
        r#"{"name":"kscript/other","version":"1.0.0"}"#,
        r#"{"name":"kscript/probe","version":"2.0.0"}"#,
        r#"{"name":"kscript/other","name":"kscript/probe","version":"1.0.0"}"#,
        r#"{"name":"kscript/probe","version":"1.0.0","a":{"b":1,"\u0062":2}}"#,
    ] {
        let mut files = files();
        files.insert("kscript.json".to_owned(), manifest.to_owned());
        let failed = check("kscript/probe", "1.0.0", &files).unwrap_err();
        assert_eq!(failed["reason"], "manifest", "{manifest}");
    }
}

/// Every package of the release that catalogue.json names keeps to the rules,
/// and two of them have the values that the publisher's review computed.
#[test]
fn every_released_package_fits() {
    let Some(path) = std::env::var_os("KSCRIPT_CATALOG") else {
        return;
    };
    let data: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    if data["fixture"] == true {
        return;
    }
    let all = data["files"].as_object().unwrap();
    let mut found = 0;
    for (key, manifest) in all {
        let Some(slug) = key.strip_suffix("/kscript.json") else {
            continue;
        };
        if !slug.starts_with("kscript-") || slug.contains('/') {
            continue;
        }
        let info: Value = serde_json::from_str(manifest.as_str().unwrap()).unwrap();
        let (name, version) = (
            info["name"].as_str().unwrap(),
            info["version"].as_str().unwrap(),
        );
        let parts = info["parts"].as_array().into_iter().flatten();
        let parts = parts.map(|part| part.as_str().unwrap());
        let files: BTreeMap<String, String> = ["kscript.json", "src/index.kscript"]
            .into_iter()
            .chain(parts)
            .map(|path| {
                let text = all[&format!("{slug}/{path}")].as_str().unwrap();
                (path.to_owned(), text.to_owned())
            })
            .collect();
        check(name, version, &files).unwrap_or_else(|e| panic!("{name}: {e}"));
        let body = encode(name, version, &files);
        let expected = match (name, version) {
            ("kscript/http", "0.3.0-rc.18") => Some((
                "k1:a44d8c79c086a6393a200d69e89b575faf31d97cdd2cce6933a10dcc74f3df64",
                74298,
                "6b19c94804a36a8aa3bfa16dce6fd27e379ad2056de6b1a416b93a1d5d9c357b",
            )),
            ("kscript/unicode", "0.1.0") => Some((
                "k1:f41425100c0322c625efa937d321b0bae022ba0d81fadfadb14a6d9d008de300",
                340539,
                "169428dbdfac201128eaf3366863b5547080c8786b5ac9aeb6b43e75a0762274",
            )),
            _ => None,
        };
        if let Some((known, bytes, hash)) = expected {
            assert_eq!(
                (digest(&files).as_str(), size(&files), hex(body.as_bytes())),
                (known, bytes, hash.to_owned()),
                "{name}"
            );
        }
        found += 1;
    }
    assert!(found > 50, "{found}");
}
