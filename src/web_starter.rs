// Offline starter from the reviewed library snapshot. No project lookup,
// package installation hooks, source rewriting or shell execution.
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path};

pub(crate) fn create(root: &Path) -> crate::Result<Value> {
    macro_rules! snapshot {
        ($($path:literal),+ $(,)?) => {
            [$(($path, include_bytes!(concat!("../libraries/", $path)).as_slice())),+]
        }
    }
    let files = snapshot!(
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
    );
    let fail = |_| json!({"code":"KS_CREATE","message":"Use a fresh application directory."});
    fs::create_dir(root).map_err(fail)?;
    for (name, data) in files
        .into_iter()
        .chain([("data/name.txt", b"KScript".as_slice())])
    {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).map_err(fail)?;
        fs::File::create_new(path)
            .and_then(|mut file| file.write_all(data))
            .map_err(fail)?;
    }
    Ok(json!({"directory":root,"entry":"web.kscript"}))
}
