//! A release catalogue is installed data. Never open a package from the
//! current directory as a CLI service, or use an entry name as a file path.
use crate::Result;
use serde_json::{Value, json};
use std::{env, fs, path::PathBuf};

const FILE: &str = "kscript-libraries-v1.json";
fn invalid() -> Value {
    crate::diagnostic(
        "KS_CATALOG",
        "Install a compatible KScript library release with the developer installer",
    )
}

pub(crate) struct Catalogue(Value);

impl Catalogue {
    pub(crate) fn load() -> Result<Self> {
        let exe = env::current_exe().map_err(|_| invalid())?;
        let mut path = exe.with_file_name(FILE);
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
        if !path.is_absolute()
            || !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 4194304)
        {
            return Err(invalid());
        }
        let data: Value = serde_json::from_slice(&fs::read(&path).map_err(|_| invalid())?)
            .map_err(|_| invalid())?;
        if data["schemaVersion"] != 1 || !data["files"].is_object() {
            return Err(invalid());
        }
        Ok(Self(data))
    }

    pub(crate) fn file(&self, key: &str) -> Result<&str> {
        self.0["files"][key]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(invalid)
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

    #[cfg(feature = "ide")]
    pub(crate) fn chrome(&self, bundled_version: &str) -> Result<Option<&Value>> {
        let index = self.0.get("artifacts");
        let (manifest, _) = self.package("kscript/chrome")?;
        let info: Value = serde_json::from_str(manifest).map_err(|_| invalid())?;
        match index {
            Some(assets) if assets["chrome"]["version"] == info["version"] => {
                Ok(Some(&assets["chrome"]))
            }
            // Offline catalogue builds have source packages but no release index.
            None if info["version"] == bundled_version => Ok(None),
            _ => Err(invalid()),
        }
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
        let path = env::current_exe()
            .map_err(|_| failure())?
            .with_file_name("kscript-ide.vsix");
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
            if name == "service"
                && !self.0["files"]
                    .as_object()
                    .is_some_and(|files| files.keys().any(|k| k.starts_with("kscript-service/")))
            {
                continue; // Pre-service catalogue.
            }
            let id = format!("kscript/{name}");
            let (raw, entry) = self.package(&id)?;
            let manifest: Value = serde_json::from_str(raw).map_err(|_| invalid())?;
            let mut hashes = json!({});
            let parts = crate::modules::part_names(&manifest)?;
            for part in &parts {
                let text = self.file(&format!("kscript-{name}/{part}"))?;
                hashes[part.trim_start_matches("src/")] = json!(crate::modules::digest(text));
            }
            if !crate::modules::reviewed(&id, entry, (!parts.is_empty()).then_some(&hashes)) {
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
