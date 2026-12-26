// Builds library catalogues inside a test, in the release format
// (`kscript-libraries-v1.json`) with `"fixture": true`, so the host treats it
// like any catalogue and a test shows exactly which packages it depends on.
//
//     Catalogue::new().add(stand_in::lsp()).build()
//     Package::new("acme/demo", "0.1.0").file("src/index.kscript", SRC)
//
// The stand-ins in `stand_in` are written for these tests from the protocol
// specifications. They are not copies of kscript-libraries packages.
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
};

const FILE: &str = "kscript-libraries-v1.json";

/// One library: a manifest plus its files. `file` paths are relative to the
/// package folder, and `src/index.kscript` is the `.` export.
#[derive(Clone)]
pub struct Package {
    name: String,
    version: String,
    commands: Vec<(String, Value)>,
    capabilities: Vec<String>,
    files: Vec<(String, String)>,
    shared: Vec<String>,
    compiler: Option<String>,
}

impl Package {
    pub fn new(name: &str, version: &str) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
            commands: Vec::new(),
            capabilities: Vec::new(),
            files: Vec::new(),
            shared: Vec::new(),
            compiler: None,
        }
    }

    pub fn file(mut self, path: &str, contents: &str) -> Self {
        self.files.push((path.into(), contents.into()));
        self
    }

    /// Declares a command and the export that runs it.
    pub fn command(mut self, name: &str, export: &str) -> Self {
        self.commands.push((name.into(), export.into()));
        self
    }

    /// Declares a command that runs as a program in the project.
    #[cfg(all(feature = "host", feature = "ide"))]
    pub fn program(mut self, name: &str, function: &str) -> Self {
        self.commands
            .push((name.into(), json!({"program": function})));
        self
    }

    /// Declares a library that the application chooses.
    pub fn shared(mut self, names: &[&str]) -> Self {
        self.shared.extend(names.iter().map(|n| n.to_string()));
        self
    }

    /// The range of compilers the package needs.
    pub fn compiler(mut self, range: &str) -> Self {
        self.compiler = Some(range.into());
        self
    }

    pub fn grants(mut self, capabilities: &[&str]) -> Self {
        self.capabilities = capabilities.iter().map(|c| c.to_string()).collect();
        self
    }

    fn manifest(&self) -> Value {
        let shared: Map<_, _> = (self.shared.iter())
            .map(|name| (name.clone(), json!({"shared": true})))
            .collect();
        let mut manifest = json!({
            "schemaVersion": 1, "name": self.name, "kind": "library",
            "version": self.version, "exports": {".": "src/index.kscript"},
            "dependencies": shared, "capabilities": self.capabilities,
        });
        if let Some(range) = &self.compiler {
            manifest["kscript"] = range.clone().into();
        }
        if !self.commands.is_empty() {
            manifest["commands"] = self.commands.iter().cloned().collect();
        }
        manifest
    }

    fn insert(&self, files: &mut Map<String, Value>) {
        let folder = self.name.replace('/', "-");
        files.insert(
            format!("{folder}/kscript.json"),
            self.manifest().to_string().into(),
        );
        for (path, contents) in &self.files {
            files.insert(format!("{folder}/{path}"), contents.clone().into());
        }
    }
}

impl Package {
    /// Writes the package folder as `kscript lib add` would install it.
    pub fn write_to(&self, dest: &Path) {
        fs::create_dir_all(dest).unwrap();
        fs::write(dest.join("kscript.json"), self.manifest().to_string()).unwrap();
        for (path, contents) in &self.files {
            let target = dest.join(path);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, contents).unwrap();
        }
    }
}

#[derive(Default)]
pub struct Catalogue {
    packages: Vec<Package>,
    files: Vec<(String, String)>,
}

impl Catalogue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(mut self, package: Package) -> Self {
        self.packages.push(package);
        self
    }

    /// A file of the catalogue that belongs to no package.
    pub fn file(mut self, key: &str, text: &str) -> Self {
        self.files.push((key.into(), text.into()));
        self
    }

    /// The catalogue document, byte-for-byte what `build` writes.
    pub fn document(&self) -> Value {
        let mut files = Map::new();
        for package in &self.packages {
            package.insert(&mut files);
        }
        for (key, text) in &self.files {
            files.insert(key.clone(), text.clone().into());
        }
        json!({"schemaVersion": 1, "fixture": true,
            "ideSha256": format!("{:x}", Sha256::digest(EDITOR)), "files": files})
    }

    /// Writes the catalogue and returns its path. The folder is named by the
    /// content, under Cargo's per-package test directory, so equal catalogues
    /// share one file and concurrent tests never see a partial write.
    pub fn build(&self) -> PathBuf {
        let payload = self.document().to_string();
        let mut hasher = DefaultHasher::new();
        payload.hash(&mut hasher);
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("catalogue-{:016x}", hasher.finish()));
        self.build_in(&dir, &payload)
    }

    fn build_in(&self, dir: &Path, payload: &str) -> PathBuf {
        let path = dir.join(FILE);
        if fs::read_to_string(&path).is_ok_and(|text| text == payload) {
            return path;
        }
        fs::create_dir_all(dir).unwrap();
        let partial = dir.join(format!(
            ".{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::write(&partial, payload).unwrap();
        fs::write(dir.join("kscript-ide.vsix"), EDITOR).unwrap();
        fs::rename(&partial, &path).unwrap();
        path
    }
}

/// The editor archive the document's `ideSha256` names. Tests never install it.
const EDITOR: &[u8] = b"stand-in editor archive";

/// Stand-ins for the library commands the host runs: `kscript lsp`, `mcp`,
/// `debug` and `ide`. Each handler source lives in `stand_ins/`.
pub mod stand_in {
    use super::Package;

    fn index(package: Package, source: &str) -> Package {
        package.file("src/index.kscript", source)
    }

    pub fn lsp() -> Package {
        index(
            Package::new("kscript/lsp", "0.3.2"),
            include_str!("stand_ins/lsp.kscript"),
        )
    }

    pub fn mcp() -> Package {
        index(
            Package::new("kscript/mcp", "0.1.0"),
            include_str!("stand_ins/mcp.kscript"),
        )
    }

    pub fn debug() -> Package {
        index(
            Package::new("kscript/debug", "0.1.0"),
            include_str!("stand_ins/debug.kscript"),
        )
    }

    pub fn ide() -> Package {
        index(
            Package::new("kscript/ide", "0.5.2"),
            include_str!("stand_ins/ide.kscript"),
        )
        .command("ide", "command")
    }
}
