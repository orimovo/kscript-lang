// Preserve the reviewed upstream application's source, manifest and lock.
use crate::{catalogue::Catalogue, starters};
use serde_json::Value;
use std::path::Path;

pub(crate) fn create(root: &Path) -> crate::Result<Value> {
    let libs = Catalogue::load()?;
    let mut files = [
        "web.kscript",
        "kscript.json",
        "kscript.lock",
        "_components/home.kscript",
        "_components/hello-card.kscript",
    ]
    .into_iter()
    .map(|key| Ok((key.to_owned(), libs.file(key)?.into())))
    .collect::<crate::Result<Vec<_>>>()?;
    for name in ["html", "http", "io"] {
        starters::library(&libs, name, &format!("kscript-{name}"), &mut files)?;
    }
    files.extend([
        ("data/name.txt".into(), "KScript".into()),
        (
            "home.test.kscript".into(),
            include_str!("starters/web/checks.test.kscript").into(),
        ),
        (
            "README.md".into(),
            include_str!("starters/web/README.md").into(),
        ),
    ]);
    files.extend(starters::around(&[
        ("check", "kscript check web.kscript --locked"),
        ("test", "kscript test"),
        (
            "serve",
            "kscript run web.kscript --serve --read data --listen 127.0.0.1:8080 --locked",
        ),
    ]));
    let manifest = serde_json::from_str(libs.file("kscript.json")?).unwrap_or(Value::Null);
    files.extend(starters::assistant(&manifest));
    starters::write(root, files, "web.kscript")
}
