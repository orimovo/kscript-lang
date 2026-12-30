//! A release catalogue is installed data. Never open a package from the
//! current directory as a CLI service, or use an entry name as a file path.
use crate::Result;
#[cfg(any(feature = "ide", test))]
use crate::json::json;
use serde_json::Value;
use std::{env, fs, io::Write, path::PathBuf, sync::OnceLock};

/// The library sets that `kscript update` keeps.
pub(crate) mod sets;

pub(crate) const FILE: &str = "kscript-libraries-v1.json";
fn invalid() -> Value {
    crate::diagnostic(
        "KS_CATALOG",
        "Install a compatible KScript library release with the developer installer",
    )
}

pub(crate) const INDEX: &str = "kscript-registry-v1.json";
pub(crate) const SIGNATURE: &str = "kscript-registry-v1.sig";
const REGISTRY: &str = "orimovo/kscript-libraries";
/// The release build fixes the publisher's Ed25519 key. A build without one
/// accepts an unsigned catalogue.
/// An empty value, as Actions passes for an unset variable, means no key.
pub(crate) const PUBLISHER: Option<&str> = match option_env!("KSCRIPT_CATALOGUE_PUBLIC_KEY") {
    Some(key) if !key.is_empty() => Some(key),
    _ => None,
};

fn unsigned() -> Value {
    crate::diagnostic(
        "KS_CATALOG_SIGNATURE",
        "Reinstall a KScript library release signed by its publisher",
    )
}

// Read the signed index and signature beside the catalogue. Links, other
// file types and oversized files are refused like the catalogue itself.
fn signed_tag(catalogue: &[u8], path: &std::path::Path, key: &str) -> Result<String> {
    let sibling = |name: &str, limit: u64| {
        let file = path.with_file_name(name);
        fs::symlink_metadata(&file)
            .ok()
            .filter(|m| m.is_file() && (1..=limit).contains(&m.len()))
            .and_then(|_| fs::read(file).ok())
            .ok_or_else(unsigned)
    };
    verify_signed(
        catalogue,
        &sibling(INDEX, 16384)?,
        &sibling(SIGNATURE, 64)?,
        key,
    )
}

/// Check a publisher signature over the release index, then the catalogue
/// digest it lists. Returns the signed `catalog/N.M` tag.
pub(crate) fn verify_signed(
    catalogue: &[u8],
    index: &[u8],
    signature: &[u8],
    key: &str,
) -> Result<String> {
    use sha2::{Digest, Sha256};
    let data = signed_index(index, signature, key)?;
    if data["sha256"][FILE] != format!("{:x}", Sha256::digest(catalogue)) {
        return Err(unsigned());
    }
    data["tag"].as_str().map(str::to_owned).ok_or_else(unsigned)
}

/// The release index, once the publisher's signature over its bytes holds.
pub(crate) fn signed_index(index: &[u8], signature: &[u8], key: &str) -> Result<Value> {
    use ed25519_dalek::{Signature, VerifyingKey};
    let mut bytes = [0u8; 32];
    if key.len() != 64 || !key.is_ascii() {
        return Err(unsigned());
    }
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&key[2 * i..2 * i + 2], 16).map_err(|_| unsigned())?;
    }
    let publisher = VerifyingKey::from_bytes(&bytes)
        .ok()
        .filter(|k| !k.is_weak())
        .ok_or_else(unsigned)?;
    let signature = Signature::from_slice(signature).map_err(|_| unsigned())?;
    publisher
        .verify_strict(index, &signature)
        .map_err(|_| unsigned())?;
    let data: Value = serde_json::from_slice(index).map_err(|_| unsigned())?;
    let tag = data["tag"].as_str().filter(|t| tag_number(t).is_some());
    if tag.is_none()
        || data.as_object().is_none_or(|o| o.len() != 5)
        || data["schemaVersion"] != 1
        || data["registry"] != REGISTRY
        || !matches!(data["channel"].as_str(), Some("stable" | "prerelease"))
    {
        return Err(unsigned());
    }
    Ok(data)
}

/// `catalog/RUN.ATTEMPT` without leading zeros, as kscript-libraries tags it.
pub(crate) fn tag_number(tag: &str) -> Option<(u64, u64)> {
    let (run, attempt) = tag.strip_prefix("catalog/")?.split_once('.')?;
    let pair = (run.parse().ok()?, attempt.parse().ok()?);
    (pair.0 > 0 && pair.1 > 0 && format!("catalog/{}.{}", pair.0, pair.1) == tag).then_some(pair)
}

/// The release tag, and the digest that the index of the release lists for one
/// of its files. A build with a publisher key checks who signed the index. Any
/// other checks that it is the index of this catalogue.
#[cfg(all(feature = "host", feature = "ide"))]
pub(crate) fn listed(asset: &str) -> Result<(Option<String>, Option<String>)> {
    use sha2::{Digest, Sha256};
    let catalogue = Catalogue::load()?;
    let path = Catalogue::place()?;
    let index = path.with_file_name(INDEX);
    if !fs::symlink_metadata(&index).is_ok_and(|m| m.is_file() && m.len() <= 16384) {
        return Ok((catalogue.1, None));
    }
    let bytes = fs::read(&path).map_err(|_| invalid())?;
    let index: Value = fs::read(&index)
        .ok()
        .and_then(|index| serde_json::from_slice(&index).ok())
        .ok_or_else(invalid)?;
    let files = &index["sha256"];
    if files[FILE] != format!("{:x}", Sha256::digest(&bytes)) {
        return Err(invalid());
    }
    let tag = index["tag"]
        .as_str()
        .filter(|tag| tag_number(tag).is_some());
    let digest = files[asset].as_str().map(str::to_owned);
    Ok((tag.map(str::to_owned), digest))
}

pub(crate) struct Catalogue(
    Value,
    #[cfg_attr(not(feature = "ide"), allow(dead_code))] Option<String>,
    /// The folder that the catalogue and the files beside it are read from.
    #[cfg_attr(not(feature = "ide"), allow(dead_code))]
    PathBuf,
);

/// The bin folder of this command, when setup installed it.
pub(crate) fn installation() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    let bin = exe.parent()?;
    let marked = bin.join(".kscript-install").symlink_metadata();
    (marked.is_ok_and(|m| m.is_file()) && bin.file_name()? == "bin").then(|| bin.to_owned())
}

/// The folder of the library set in use: see [`sets`]. Chosen once, so that
/// one command never mixes two sets.
pub(crate) fn library_dir() -> Result<PathBuf> {
    static SET: OnceLock<Option<PathBuf>> = OnceLock::new();
    let chosen = SET.get_or_init(|| {
        let (bin, key) = (installation()?, PUBLISHER?);
        let choice = sets::choose(&bin, env!("CARGO_PKG_VERSION"), key);
        if !choice.damaged.is_empty() {
            let damaged: Vec<_> = choice
                .damaged
                .iter()
                .map(|(run, attempt)| format!("catalog/{run}.{attempt}"))
                .collect();
            let used = sets::tag(&choice.dir, key).map_or_else(
                || "the installed libraries".to_owned(),
                |(run, attempt)| format!("catalog/{run}.{attempt}"),
            );
            // A closed stderr is no reason to fail.
            let _ = writeln!(
                std::io::stderr(),
                "warning: the libraries of {} are damaged. Using {used}. Run kscript update to get them again.",
                damaged.join(", ")
            );
        }
        Some(choice.dir)
    });
    match chosen {
        Some(dir) => Ok(dir.clone()),
        None => {
            let exe = env::current_exe().map_err(|_| invalid())?;
            exe.parent().map(PathBuf::from).ok_or_else(invalid)
        }
    }
}

impl Catalogue {
    pub(crate) fn place() -> Result<PathBuf> {
        let path = Self::path()?;
        if !path.is_absolute()
            || !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 4194304)
        {
            return Err(invalid());
        }
        Ok(path)
    }

    /// Where the catalogue is read from, whether or not one is there.
    pub(crate) fn path() -> Result<PathBuf> {
        let exe = env::current_exe().map_err(|_| invalid())?;
        let mut path = library_dir()?.join(FILE);
        // Source-tree tools can supply an absolute path. Never substitute a
        // missing catalogue in a managed installation or replace a sibling.
        if !path.try_exists().map_err(|_| invalid())?
            && !exe
                .with_file_name(".kscript-install")
                .try_exists()
                .map_err(|_| invalid())?
            && let Some(value) = env::var_os("KSCRIPT_CATALOG")
        {
            path = PathBuf::from(value);
        }
        Ok(path)
    }

    pub(crate) fn load() -> Result<Self> {
        Self::load_from(&Self::place()?, PUBLISHER)
    }

    /// The catalogue at `path`, signed with `key` when there is one.
    pub(crate) fn load_from(path: &std::path::Path, key: Option<&str>) -> Result<Self> {
        let bytes = fs::read(path).map_err(|_| invalid())?;
        let tag = match key {
            Some(key) => Some(signed_tag(&bytes, path, key)?),
            None => None,
        };
        let data: Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if data["schemaVersion"] != 1 || !data["files"].is_object() {
            return Err(invalid());
        }
        let dir = path.parent().map(PathBuf::from).ok_or_else(invalid)?;
        Ok(Self(data, tag, dir))
    }

    /// The verified `catalog/N.M` tag when this build requires signatures.
    #[cfg(any(feature = "ide", feature = "docs"))]
    pub(crate) fn signed(&self) -> Option<&str> {
        self.1.as_deref()
    }

    pub(crate) fn file(&self, key: &str) -> Result<&str> {
        self.0["files"][key]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(invalid)
    }

    /// Every entry below `prefix`, in key order.
    #[cfg(feature = "host")]
    pub(crate) fn under(&self, prefix: &str) -> impl Iterator<Item = (&String, &Value)> {
        self.0["files"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(move |(key, _)| key.starts_with(prefix))
    }

    /// Every `kscript/*` library manifest in the catalogue, sorted.
    #[cfg(feature = "docs")]
    pub(crate) fn library_names(&self) -> Result<Vec<String>> {
        let files = self.0["files"].as_object().ok_or_else(invalid)?;
        let mut names = Vec::new();
        for key in files.keys() {
            if let Some(slug) = key
                .strip_prefix("kscript-")
                .and_then(|k| k.strip_suffix("/kscript.json"))
                .filter(|s| {
                    !s.is_empty()
                        && s.bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                })
                && let Ok((raw, _)) = self.package(&format!("kscript/{slug}"))
                && serde_json::from_str::<Value>(raw).is_ok_and(|m| m["kind"] == "library")
            {
                names.push(format!("kscript/{slug}"));
            }
        }
        names.sort();
        Ok(names)
    }

    #[cfg(any(feature = "lsp", feature = "mcp"))]
    pub(crate) fn package(&self, name: &str) -> Result<(&str, &str)> {
        let slug = name
            .strip_prefix("kscript/")
            .filter(|s| !s.contains('/'))
            .ok_or_else(invalid)?;
        let raw = self.file(&format!("kscript-{slug}/kscript.json"))?;
        let info: Value = serde_json::from_str(raw).map_err(|_| invalid())?;
        if info["name"] != name
            || info["kind"] != "library"
            || info["exports"]["."] != "src/index.kscript"
            || info["version"]
                .as_str()
                .is_none_or(|v| crate::version::Version::parse(v).is_err())
        {
            return Err(invalid());
        }
        Ok((
            raw,
            self.file(&format!("kscript-{slug}/src/index.kscript"))?,
        ))
    }

    /// The file of a library's own program for one system: see `programs.rs`.
    #[cfg(feature = "host")]
    pub(crate) fn program(&self, name: &str, target: &str) -> Option<&Value> {
        self.0.get("programs")?.get(name)?.get(target)
    }

    #[cfg(all(test, feature = "host"))]
    pub(crate) fn with(programs: Value) -> Self {
        Self(json!({"programs": programs}), None, PathBuf::new())
    }

    #[cfg(feature = "ide")]
    pub(crate) fn chrome(&self) -> Result<&Value> {
        let asset = &self.0["artifacts"]["chrome"];
        let (manifest, _) = self.package("kscript/chrome")?;
        let info: Value = serde_json::from_str(manifest).map_err(|_| invalid())?;
        if asset["version"] != info["version"] {
            return Err(invalid());
        }
        Ok(asset)
    }

    #[cfg(feature = "ide")]
    pub(crate) fn editor(&self) -> Result<Vec<u8>> {
        use sha2::{Digest, Sha256};
        let failure = || {
            crate::diagnostic(
                "KS_IDE_INTEGRITY",
                "Reinstall the developer distribution to restore the verified IDE library",
            )
        };
        let path = self.2.join(sets::EDITOR);
        if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 131072) {
            return Err(failure());
        }
        let bytes = fs::read(path).map_err(|_| failure())?;
        if self.0["ideSha256"] != format!("{:x}", Sha256::digest(&bytes)) {
            return Err(failure());
        }
        Ok(bytes)
    }

    #[cfg(feature = "ide")]
    pub(crate) fn verify(&self) -> Result<()> {
        self.editor()?;
        for key in [
            "kscript.json",
            "kscript.lock",
            "web.kscript",
            "_components/home.kscript",
            "_components/hello-card.kscript",
        ] {
            self.file(key)?;
        }
        #[cfg(feature = "host")]
        for name in ["http", "io", "net", "process", "redis", "service"] {
            let id = format!("kscript/{name}");
            let (raw, entry) = self.package(&id)?;
            if name == "redis" && !connects(entry) {
                continue; // From 0.2.0 it asks kscript/service and has no host right of its own.
            }
            let manifest: Value = serde_json::from_str(raw).map_err(|_| invalid())?;
            let mut hashes = json!({});
            let parts = crate::modules::part_names(&manifest)?;
            for part in &parts {
                let text = self.file(&format!("kscript-{name}/{part}"))?;
                hashes[part.trim_start_matches("src/")] = json!(crate::modules::digest(text));
            }
            if !crate::modules::reviewed(&id, &entry.into(), (!parts.is_empty()).then_some(&hashes))
            {
                return Err(
                    json!({"code":"KS_CATALOG_INCOMPATIBLE","message":format!("The {id} host adapter requires a matching compiler version")}),
                );
            }
        }
        for (name, export) in [
            ("kscript/lsp", "reply"),
            ("kscript/mcp", "reply"),
            ("kscript/debug", "reply"),
            ("kscript/ide", "command"),
        ] {
            crate::embedded::Handler::compile(self.package(name)?.1, export)
                .map_err(|_| invalid())?;
        }
        Ok(())
    }
}

/// Whether a source names a host call that needs `connect`.
#[cfg(all(feature = "ide", feature = "host"))]
fn connects(source: &str) -> bool {
    source.contains("hostExchange") || source.contains("hostRedisRead")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use sha2::{Digest, Sha256};

    // A throwaway test key. Never a release key.
    const SEED: [u8; 32] = [7; 32];
    const CATALOGUE: &[u8] = br#"{"schemaVersion":1,"files":{}}"#;

    #[cfg(all(feature = "ide", feature = "host"))]
    #[test]
    fn a_redis_library_needs_a_review_only_for_host_calls_of_its_own() {
        assert!(!connects("import \"kscript/service\" as service\n"));
        for call in ["hostExchange(a, b)", "hostRedisRead([a])"] {
            assert!(connects(&format!("export fn f(): string => {call}\n")));
        }
    }

    fn key_hex(key: &SigningKey) -> String {
        key.verifying_key()
            .as_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn index(tag: &str, catalogue: &[u8]) -> Vec<u8> {
        json!({"schemaVersion":1,"registry":REGISTRY,"channel":"prerelease","tag":tag,
            "sha256":{FILE: format!("{:x}", Sha256::digest(catalogue))}})
        .to_string()
        .into_bytes()
    }

    fn code(result: Result<String>) -> Value {
        result.unwrap_err()["code"].clone()
    }

    #[test]
    fn accepts_only_an_intact_index_signed_by_the_pinned_key() {
        let key = SigningKey::from_bytes(&SEED);
        let pin = key_hex(&key);
        let signed = index("catalog/45.1", CATALOGUE);
        let signature = key.sign(&signed).to_bytes();
        assert_eq!(
            verify_signed(CATALOGUE, &signed, &signature, &pin).unwrap(),
            "catalog/45.1"
        );

        let failures = [
            // Digest mismatch: a different catalogue under a valid signature.
            verify_signed(
                br#"{"schemaVersion":1,"files":{"x":""}}"#,
                &signed,
                &signature,
                &pin,
            ),
            // Tampered tag: the index no longer matches its signature.
            verify_signed(
                CATALOGUE,
                &index("catalog/46.1", CATALOGUE),
                &signature,
                &pin,
            ),
            // Missing, truncated or foreign signatures.
            verify_signed(CATALOGUE, &signed, &[], &pin),
            verify_signed(CATALOGUE, &signed, &signature[..63], &pin),
            verify_signed(CATALOGUE, &signed, &[0; 64], &pin),
            verify_signed(
                CATALOGUE,
                &signed,
                &signature,
                &key_hex(&SigningKey::from_bytes(&[8; 32])),
            ),
            // Malformed or weak pins.
            verify_signed(CATALOGUE, &signed, &signature, "zz"),
            verify_signed(CATALOGUE, &signed, &signature, &"0".repeat(64)),
            verify_signed(
                CATALOGUE,
                &signed,
                &signature,
                &format!("{}€", "0".repeat(61)),
            ),
        ];
        for result in failures {
            assert_eq!(code(result), "KS_CATALOG_SIGNATURE");
        }
    }

    #[test]
    fn rejects_signed_documents_outside_the_schema() {
        let key = SigningKey::from_bytes(&SEED);
        let pin = key_hex(&key);
        let good: Value = serde_json::from_slice(&index("catalog/2.1", CATALOGUE)).unwrap();
        let mut cases = Vec::new();
        for tag in [
            "catalog/01.1",
            "catalog/0.1",
            "catalog/2",
            "v2.1",
            "catalog/2.1.1",
        ] {
            let mut doc = good.clone();
            doc["tag"] = json!(tag);
            cases.push(doc);
        }
        for (field, value) in [
            ("registry", json!("someone/else")),
            ("channel", json!("nightly")),
            ("schemaVersion", json!(2)),
            ("extra", json!(true)),
        ] {
            let mut doc = good.clone();
            doc[field] = value;
            cases.push(doc);
        }
        for doc in cases {
            let bytes = doc.to_string().into_bytes();
            let signature = key.sign(&bytes).to_bytes();
            assert_eq!(
                code(verify_signed(CATALOGUE, &bytes, &signature, &pin)),
                "KS_CATALOG_SIGNATURE",
                "{doc}"
            );
        }
    }

    #[test]
    fn a_missing_or_linked_sibling_signature_fails() {
        let key = SigningKey::from_bytes(&SEED);
        let pin = key_hex(&key);
        let dir = std::env::temp_dir().join(format!("ks-signed-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        fs::write(&path, CATALOGUE).unwrap();
        assert_eq!(
            code(signed_tag(CATALOGUE, &path, &pin)),
            "KS_CATALOG_SIGNATURE"
        );
        let signed = index("catalog/3.1", CATALOGUE);
        fs::write(dir.join(INDEX), &signed).unwrap();
        assert_eq!(
            code(signed_tag(CATALOGUE, &path, &pin)),
            "KS_CATALOG_SIGNATURE"
        );
        fs::write(dir.join(SIGNATURE), key.sign(&signed).to_bytes()).unwrap();
        assert_eq!(signed_tag(CATALOGUE, &path, &pin).unwrap(), "catalog/3.1");
        #[cfg(unix)]
        {
            let real = dir.join("real.sig");
            fs::rename(dir.join(SIGNATURE), &real).unwrap();
            std::os::unix::fs::symlink(&real, dir.join(SIGNATURE)).unwrap();
            assert_eq!(
                code(signed_tag(CATALOGUE, &path, &pin)),
                "KS_CATALOG_SIGNATURE"
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tags_order_by_run_then_attempt() {
        assert!(tag_number("catalog/10.1") > tag_number("catalog/9.3"));
        assert!(tag_number("catalog/9.2") > tag_number("catalog/9.1"));
        assert_eq!(tag_number("catalog/09.1"), None);
    }
}
