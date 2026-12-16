// Offline starter from the reviewed library snapshot. No project lookup,
// package installation hooks, source rewriting or shell execution.
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path};

pub(crate) fn create(root: &Path) -> crate::Result<Value> {
    let libs = crate::catalogue::Catalogue::load()?;
    let mut files = [
        "web.kscript",
        "kscript.json",
        "kscript.lock",
        "_components/home.kscript",
        "_components/hello-card.kscript",
        "kscript-html/kscript.json",
        "kscript-html/src/index.kscript",
        "kscript-http/kscript.json",
        "kscript-http/src/index.kscript",
        "kscript-io/kscript.json",
        "kscript-io/src/index.kscript",
    ]
    .into_iter()
    .map(|key| Ok((key.to_owned(), libs.file(key)?.as_bytes())))
    .collect::<crate::Result<Vec<_>>>()?;
    let fail = |_| json!({"code":"KS_CREATE","message":"Use a fresh application directory."});
    for package in ["kscript-html", "kscript-http", "kscript-io"] {
        let manifest: Value = serde_json::from_str(libs.file(&format!("{package}/kscript.json"))?)
            .map_err(|_| json!({"code":"KS_CATALOG","message":"Invalid starter manifest"}))?;
        for part in crate::modules::part_names(&manifest)? {
            let key = format!("{package}/{part}");
            let data = libs.file(&key)?;
            files.push((key, data.as_bytes()));
        }
    }
    fs::create_dir(root).map_err(fail)?;
    for (name, data) in files
        .into_iter()
        .chain([("data/name.txt".to_owned(), b"KScript".as_slice())])
    {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).map_err(fail)?;
        fs::File::create_new(path)
            .and_then(|mut file| file.write_all(data))
            .map_err(fail)?;
    }
    Ok(json!({"directory":root,"entry":"web.kscript"}))
}
