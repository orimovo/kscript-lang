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
        #[cfg(any(feature = "host", feature = "lsp"))]
        let stored = dep.stored.as_ref().map(|stored| stored.version.clone());
        #[cfg(not(any(feature = "host", feature = "lsp")))]
        let stored: Option<String> = None;
        let version = if let Some(version) = &stored {
            json!(version)
        } else if dep.path.is_none() {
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
        #[cfg_attr(not(any(feature = "host", feature = "lsp")), allow(unused_mut))]
        let mut item = json!({"package":id,"version":version,"labels":dep.labels,"path":dep.path,
            "status":if omitted {"omitted"} else {"selected"}});
        // Where the code of a first-party library is.
        if stored.is_some() {
            item["where"] = json!("downloaded");
        } else if id.starts_with("kscript/") && dep.path.is_some() {
            item["where"] = json!("project");
            #[cfg(feature = "ide")]
            if let (Some(path), Some(pin)) = (&dep.path, &dep.pin) {
                item["changed"] = json!(!commands::as_pinned(&app.root.join(path), pin));
            }
        }
        #[cfg(any(feature = "host", feature = "lsp"))]
        if id.starts_with("kscript/")
            && let Some(version) = item["version"].as_str().map(str::to_owned)
            && let Some(newest) = crate::listed::newest_of(id)
            && newest != version
        {
            item["newest"] = json!(newest);
        }
        #[cfg(any(feature = "host", feature = "lsp"))]
        if id.starts_with("kscript/") && !omitted && crate::listed::published()?.is_some() {
            said_of(&app, id, &mut item)?;
        }
        items.push(item);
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

/// What the publisher's lists say of one library of the project: the rights
/// that they give its line, or why it must not run. A library that does not
/// load for another reason is listed without either.
#[cfg(any(feature = "host", feature = "lsp"))]
fn said_of(app: &Rc<Package>, id: &str, item: &mut Value) -> Result<()> {
    let mut graph = Graph::new(app, app.selection(false)?, true, None);
    let library = graph.library(app, id);
    let entry = library.and_then(|library| {
        let at = graph.visit(&library, library.entry.clone(), 1)?;
        Ok(graph.modules[at].manifest.clone())
    });
    match entry {
        Ok(manifest) => {
            if let Some(listed) = manifest.as_deref().and_then(|m| m.get("listedRights")) {
                item["listedRights"] = listed.clone();
            }
        }
        Err(e) if e["code"] == "KS_LIBRARY_WITHDRAWN" => {
            item["withdrawn"] = e["reason"].clone();
        }
        Err(_) => {}
    }
    Ok(())
}
