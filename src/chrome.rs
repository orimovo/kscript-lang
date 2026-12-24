//! Explicit developer command. No project manifest, package hook or browser profile.
use crate::json::json;
use crate::{Result, catalogue::Catalogue, diagnostic, global_root};
use rawzip::{CompressionMethod, ZipArchive};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
};

const BUNDLED_VERSION: &str = "0.1.0";
const LIMIT: usize = 1024 * 1024;
const FILES: [&str; 6] = [
    "manifest.json",
    "syntax.json",
    "updates.js",
    "lexer.js",
    "highlight.js",
    "highlight.css",
];

fn invalid() -> Value {
    diagnostic(
        "KS_CHROME_INTEGRITY",
        "Invalid Chrome release or archive. Check your developer catalogue.",
    )
}

fn failed() -> Value {
    diagnostic(
        "KS_CHROME_DOWNLOAD",
        "Chrome download failed. Check system curl, network access and the library release.",
    )
}

struct Release<'a> {
    tag: &'a str,
    version: &'a str,
    hash: &'a str,
    size: usize,
}

impl<'a> Release<'a> {
    fn pin(asset: Option<&'a Value>) -> Result<Self> {
        // Offline builds containing exactly this Chrome version omit the release index.
        let Some(asset) = asset else {
            return Ok(Self {
                tag: "catalog/30.1",
                version: BUNDLED_VERSION,
                size: 11149,
                hash: "68eb2a03b8acd80f7c64246308f65d6c541133a7a7a27e8b98c4e93bdbeb415b",
            });
        };
        let tag = asset["tag"].as_str().ok_or_else(invalid)?;
        let hash = asset["sha256"].as_str().ok_or_else(invalid)?;
        let size = asset["size"].as_u64().ok_or_else(invalid)?;
        let version = asset["version"].as_str().ok_or_else(invalid)?;
        let number =
            |s: &str| !s.is_empty() && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit());
        if asset["name"] != "library-chrome.zip"
            || tag.len() > 64
            || !tag
                .strip_prefix("catalog/")
                .and_then(|t| t.split_once('.'))
                .is_some_and(|(a, b)| number(a) && number(b))
            || !(1..=LIMIT as u64).contains(&size)
            || hash.len() != 64
            || !hash
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(invalid());
        }
        Ok(Self {
            tag,
            hash,
            size: size as usize,
            version,
        })
    }

    /// The system's own curl with nothing of the caller's environment, held to
    /// HTTPS through every redirect.
    fn request(&self) -> Result<Command> {
        #[cfg(unix)]
        let mut curl = Command::new("/usr/bin/curl");
        #[cfg(windows)]
        let mut curl = {
            let root = std::env::var_os("SystemRoot")
                .map(std::path::PathBuf::from)
                .filter(|dir| dir.is_absolute())
                .ok_or_else(failed)?;
            let mut cmd = Command::new(root.join(r"System32\curl.exe"));
            cmd.current_dir(&root);
            cmd
        };
        curl.env_clear().args(["-q", "-fsL", "--proto", "=https", "--proto-redir", "=https",
            "--max-redirs", "5", "--max-time", "60", "--max-filesize", &self.size.to_string()])
            .arg(format!("https://github.com/orimovo/kscript-libraries/releases/download/{}/library-chrome.zip", self.tag))
            .stdin(Stdio::null()).stdout(Stdio::piped());
        Ok(curl)
    }

    fn download(&self) -> Result<Vec<u8>> {
        let mut child = self.request()?.spawn().map_err(|_| failed())?;
        let mut bytes = Vec::new();
        let read = child
            .stdout
            .take()
            .unwrap()
            .take(self.size as u64 + 1)
            .read_to_end(&mut bytes);
        if read.is_err() || bytes.len() > self.size {
            let _ = child.kill();
        }
        if !child.wait().is_ok_and(|status| status.success()) || read.is_err() {
            return Err(failed());
        }
        Ok(bytes)
    }

    fn files(&self, bytes: &[u8]) -> Result<BTreeMap<&'static str, Vec<u8>>> {
        if bytes.len() != self.size || format!("{:x}", Sha256::digest(bytes)) != self.hash {
            return Err(invalid());
        }
        let archive = ZipArchive::from_slice(bytes).map_err(|_| invalid())?;
        let mut entries = archive.entries();
        let mut files = BTreeMap::new();
        while let Some(entry) = entries.next_entry().map_err(|_| invalid())? {
            let name = FILES
                .into_iter()
                .find(|name| name.as_bytes() == entry.file_path().as_bytes())
                .ok_or_else(invalid)?;
            if entry.mode().is_symlink()
                || entry.compression_method() != CompressionMethod::STORE
                || files.contains_key(name)
            {
                return Err(invalid());
            }
            let local = archive
                .get_entry(entry.wayfinder())
                .map_err(|_| invalid())?;
            if local.local_header().file_path().as_bytes() != name.as_bytes()
                || local.data().is_empty()
            {
                return Err(invalid());
            }
            let mut data = Vec::new();
            local
                .verifying_reader(local.data())
                .read_to_end(&mut data)
                .map_err(|_| invalid())?;
            files.insert(name, data);
        }
        if files.len() != FILES.len() {
            return Err(invalid());
        }
        let manifest: Value =
            serde_json::from_slice(&files["manifest.json"]).map_err(|_| invalid())?;
        if manifest["manifest_version"] != 3 || manifest["version"] != self.version {
            return Err(invalid());
        }
        Ok(files)
    }

    fn write(&self, home: &Path, bytes: &[u8]) -> Result<Value> {
        let files = self.files(bytes)?;
        let failed = || {
            diagnostic(
                "KS_CHROME_PATH",
                "Cannot install into the KScript home. Check permissions and existing extension files.",
            )
        };
        if home.to_str().is_none() {
            return Err(failed());
        }
        fs::create_dir_all(home).map_err(|_| failed())?;
        if !home.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(failed());
        }
        let directory = home.join(format!("chrome-{}", self.hash));
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        match builder.create(&directory) {
            Ok(()) => {
                for (name, data) in &files {
                    if fs::File::create_new(directory.join(name))
                        .and_then(|mut f| f.write_all(data))
                        .is_err()
                    {
                        let _ = fs::remove_dir_all(&directory);
                        return Err(failed());
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if !directory.symlink_metadata().is_ok_and(|m| m.is_dir())
                    || fs::read_dir(&directory)
                        .map_err(|_| failed())?
                        .take(FILES.len() + 1)
                        .count()
                        != FILES.len()
                {
                    return Err(failed());
                }
                for (name, data) in &files {
                    let path = directory.join(name);
                    if !path
                        .symlink_metadata()
                        .is_ok_and(|m| m.is_file() && m.len() == data.len() as u64)
                        || fs::read(path).map_err(|_| failed())? != *data
                    {
                        return Err(failed());
                    }
                }
            }
            Err(_) => return Err(failed()),
        }
        Ok(
            json!({"directory":directory, "version":self.version, "tag":self.tag,
            "instructions":"Open chrome://extensions, enable Developer mode and choose Load unpacked:"}),
        )
    }
}

pub fn install(stored: &Value) -> Result<Value> {
    let catalogue = Catalogue::load()?;
    let (manifest, source) = catalogue.package("kscript/chrome")?;
    if stored["source"] != source
        || stored["manifestSha256"] != crate::modules::digest(manifest)
        || stored["export"] != "extension"
    {
        return Err(diagnostic(
            "KS_LOCK_DRIFT",
            "Refresh kscript/chrome with lib add",
        ));
    }
    let release = Release::pin(catalogue.chrome(BUNDLED_VERSION)?)?;
    if stored["version"] != release.version {
        return Err(diagnostic(
            "KS_LOCK_DRIFT",
            "Refresh kscript/chrome with lib add",
        ));
    }
    let home = global_root()?;
    release.write(&home, &release.download()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(names: &[&str]) -> Vec<u8> {
        let mut zip = rawzip::ZipArchiveWriter::new(Vec::new());
        for name in names {
            let (mut file, config) = zip.new_file(*name).start().unwrap();
            let mut writer = config.wrap(&mut file);
            writer
                .write_all(br#"{"manifest_version":3,"version":"0.1.0"}"#)
                .unwrap();
            let (_, descriptor) = writer.finish().unwrap();
            file.finish(descriptor).unwrap();
        }
        zip.finish().unwrap()
    }

    #[test]
    fn rejects_redirects_and_bad_pins() {
        let mut asset = json!({"name":"library-chrome.zip","tag":"catalog/30.1",
            "size":11149,"version":"0.1.0","sha256":"a".repeat(64)});
        assert!(Release::pin(Some(&asset)).is_ok());
        for (field, bad) in [
            ("name", json!("other.zip")),
            ("size", json!(LIMIT + 1)),
            ("size", json!(0)),
            ("sha256", json!("ff")),
            ("tag", json!("catalog/30.1/other")),
            ("tag", json!("catalog/0.1")),
            ("tag", json!("https://example.invalid")),
        ] {
            let previous = asset[field].take();
            asset[field] = bad;
            assert!(Release::pin(Some(&asset)).is_err());
            asset[field] = previous;
        }
    }

    /// `tests/downloads.rs` holds the installers to the same.
    #[cfg(unix)]
    #[test]
    fn never_leaves_https_on_the_way_to_the_file() {
        let root = std::env::temp_dir().join(format!("kscript-chrome-get-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("library-chrome.zip"), "archive").unwrap();
        let request = Release::pin(None).unwrap().request().unwrap();
        let words = std::iter::once(request.get_program()).chain(request.get_args());
        let words: Vec<_> = words.map(|word| word.to_str().unwrap()).collect();
        let run = |downgrade: bool| -> Value {
            let plan = json!({"command":words, "folder":root, "env":{}, "downgrade":downgrade});
            let output = Command::new("python3")
                .args([
                    "-B",
                    concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/releases.py"),
                ])
                .arg(plan.to_string())
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            serde_json::from_slice(&output.stdout).unwrap()
        };
        let (direct, plain) = (run(false), run(true));
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(direct["output"], "archive", "{direct}");
        assert_eq!(direct["http"], json!([]), "{direct}");
        assert_ne!(plain["code"], 0, "{plain}");
        assert_eq!(plain["http"], json!([]), "{plain}");
    }

    #[test]
    fn verifies_before_writing_and_never_overwrites() {
        let root = std::env::temp_dir().join(format!("kscript-chrome-{}", std::process::id()));
        let bytes = fixture(&FILES);
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let mut release = Release::pin(None).unwrap();
        release.size = bytes.len();
        assert!(release.write(&root, &bytes).is_err());
        assert!(!root.exists());
        release.hash = &hash;
        #[cfg(unix)]
        {
            use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
            assert!(
                release
                    .write(&root.join(OsStr::from_bytes(b"bad\xff")), &bytes)
                    .is_err()
            );
            assert!(!root.exists());
        }
        let first = release.write(&root, &bytes).unwrap();
        assert_eq!(release.write(&root, &bytes).unwrap(), first);
        let dir = Path::new(first["directory"].as_str().unwrap());
        let file = dir.join("lexer.js");
        fs::write(&file, b"modified").unwrap();
        assert!(release.write(&root, &bytes).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"modified");
        #[cfg(unix)]
        {
            fs::remove_file(&file).unwrap();
            std::os::unix::fs::symlink(dir.join("updates.js"), &file).unwrap();
            assert!(release.write(&root, &bytes).is_err());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_unexpected_duplicate_missing_or_malformed_members() {
        let mut duplicate = FILES.to_vec();
        duplicate.push("lexer.js");
        for bytes in [
            fixture(&duplicate),
            fixture(&FILES[1..]),
            fixture(&["other.js"]),
            b"invalid".to_vec(),
        ] {
            let hash = format!("{:x}", Sha256::digest(&bytes));
            let release = Release {
                hash: &hash,
                size: bytes.len(),
                ..Release::pin(None).unwrap()
            };
            assert!(release.files(&bytes).is_err());
        }
    }
}
