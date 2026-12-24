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
    #[cfg(feature = "ide")]
    for info in commands::registrations(root, global, None)? {
        items.push(json!({"package":info["package"],"version":info["version"],"command":info["command"],"status":"installed"}));
    }
    sort_values(&mut items, &mut |a, b| {
        a["package"]
            .as_str()
            .cmp(&b["package"].as_str())
            .then(a["command"].as_str().cmp(&b["command"].as_str()))
    });
    Ok(json!({"scope":if global {"Global"} else {"Project"},"libraries":items}))
}
