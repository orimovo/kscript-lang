// Read declarations and existing selections. Never call lib_get here. In
// particular, inspection cannot undo a production omission or create a lock.
use super::*;

pub fn lib_list(root: &Path, global: bool) -> Result<Value> {
    let app = Rc::new(Package::load(root.to_owned(), None, PathBuf::new())?);
    let omit = app.selection(false)?;
    let mut graph = Graph::new(&app, omit, true, None);
    let mut items = vec![];
    for (id, dep) in &app.dependencies {
        let omitted = graph.omitted(id, dep);
        let version = if dep.path.is_none() {
            json!(dep.tool_version)
        } else if omitted {
            dep.pin
                .as_ref()
                .map_or(Value::Null, |p| p["version"].clone())
        } else {
            let library = graph.library(&app, id)?;
            library
                .manifest
                .as_ref()
                .map_or(Value::Null, |m| m["version"].clone())
        };
        items.push(
            json!({"package":id,"version":version,"labels":dep.labels,"path":dep.path,
            "status":if omitted {"omitted"} else {"selected"}}),
        );
    }
    if global {
        let dir = root.join("tools");
        if dir.try_exists().map_err(|_| denied())? {
            if !regular(&dir)?.is_dir() {
                return Err(denied());
            }
            let mut budget = 16 * 1024 * 1024;
            for entry in fs::read_dir(dir).map_err(|_| denied())? {
                let path = entry.map_err(|_| denied())?.path();
                if path.extension().is_none_or(|s| s != "json") {
                    continue;
                }
                let command = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .filter(|s| identifier_part(s))
                    .ok_or_else(manifest_error)?;
                let text = read(&path, &mut budget)?;
                let info: Value = serde_json::from_str(&text).map_err(|_| manifest_error())?;
                if info["command"] != command
                    || !info["package"].is_string()
                    || !info["version"].is_string()
                    || info["source"]
                        .as_str()
                        .is_none_or(|s| info["sourceSha256"] != digest(s))
                {
                    return Err(error("KS_LOCK_DRIFT", "Invalid installed command snapshot"));
                }
                items.push(json!({"package":info["package"],"version":info["version"],"command":command,"status":"installed"}));
            }
        }
    }
    items.sort_by(|a, b| {
        a["package"]
            .as_str()
            .cmp(&b["package"].as_str())
            .then(a["command"].as_str().cmp(&b["command"].as_str()))
    });
    Ok(json!({"scope":if global {"Global"} else {"Project"},"libraries":items}))
}
