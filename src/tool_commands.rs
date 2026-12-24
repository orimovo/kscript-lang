//! Snapshot discovery runs only for explicit command discovery or invocation.
//! The project cannot supply the formatter executable or a download URL.
use super::*;

pub(super) const CHROME: &str = "kscript/chrome";
const PROJECT: &str = ".kscript-tools";

pub(super) fn save(mut snapshot: Value, global: bool) -> Result<()> {
    let id = snapshot["package"].as_str().ok_or_else(manifest_error)?;
    let command = snapshot["command"].as_str().ok_or_else(manifest_error)?;
    let folder = if global {
        tools()?
    } else {
        dir(Path::new("."), PROJECT)?
    };
    let legacy = folder.join(format!("{command}.json"));
    let replace_legacy = global
        && lock_exists(&legacy)?
        && serde_json::from_str::<Value>(&read(&legacy, &mut (4 * 1024 * 1024))?)
            .map_err(|_| manifest_error())?["package"]
            == id;
    let key = if id == IDE || replace_legacy {
        command.to_owned()
    } else {
        format!("{command}+{}", id.replace('/', "+"))
    };
    let path = folder.join(format!("{key}.json"));
    if lock_exists(&path)? {
        let previous: Value = serde_json::from_str(&read(&path, &mut (4 * 1024 * 1024))?)
            .map_err(|_| manifest_error())?;
        if previous["package"] != id || previous["command"] != command {
            return Err(error(
                "KS_COMMAND_CONFLICT",
                "Command registration already exists",
            ));
        }
    }
    snapshot["scope"] = json!(if global { "global" } else { "project" });
    commit_lock(&path, &snapshot.to_string())
}

pub(crate) fn registrations(root: &Path, global: bool, filter: Option<&str>) -> Result<Vec<Value>> {
    let folder = root.join(if global { "tools" } else { PROJECT });
    if !folder.try_exists().map_err(|_| denied())? {
        return Ok(Vec::new());
    }
    regular(root)?;
    if !regular(&folder)?.is_dir() {
        return Err(denied());
    }
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    let mut budget = 16 * 1024 * 1024;
    for (index, item) in fs::read_dir(folder).map_err(|_| denied())?.enumerate() {
        if index >= 1024 {
            return Err(error("KS_MODULE_LIMIT", "Too many registered commands"));
        }
        let path = item.map_err(|_| denied())?.path();
        if path.extension().is_none_or(|s| s != "json") {
            continue;
        }
        let key = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(manifest_error)?;
        // Filter by filename before loading source. Legacy global tools use
        // the bare command name and must also support qualified invocation.
        if let Some(request) = filter {
            if request.contains('/') {
                if let Some((_, owner)) = key.split_once('+')
                    && owner != request.replace('/', "+")
                {
                    continue;
                }
            } else if key.split('+').next() != Some(request) {
                continue;
            }
        }
        let mut info: Value =
            serde_json::from_str(&read(&path, &mut budget)?).map_err(|_| manifest_error())?;
        let drift = || error("KS_LOCK_DRIFT", "Invalid installed command snapshot");
        let id = info["package"]
            .as_str()
            .filter(|s| identity(s))
            .ok_or_else(drift)?;
        let command = info["command"]
            .as_str()
            .filter(|s| valid(s) || *s == "fmt")
            .ok_or_else(drift)?;
        if !(key == format!("{command}+{}", id.replace('/', "+")) || global && key == command)
            || (command == "ide" && id != IDE)
            || (id == IDE && (!global || command != "ide"))
            || (id == CHROME && (!global || command != "chrome"))
            || !seen.insert(id.to_owned())
            || !info["version"].is_string()
            || info["source"]
                .as_str()
                .is_none_or(|s| info["sourceSha256"] != digest(s))
        {
            return Err(drift());
        }
        if filter.is_some_and(|s| s != command && s != id) {
            continue;
        }
        info["scope"] = json!(if global { "global" } else { "project" });
        result.push(info);
    }
    Ok(result)
}

pub(crate) fn available(filter: Option<&str>) -> Result<Vec<Value>> {
    let mut tools = registrations(Path::new("."), false, filter)?;
    for item in registrations(&crate::global_root()?, true, filter)? {
        if !tools.iter().any(|v| v["package"] == item["package"]) {
            tools.push(item);
        }
    }
    if filter.is_none_or(|s| s == "fmt" || s == FMT) && cfg!(feature = "fmt") {
        tools.push(json!({"package":FMT,"command":"fmt","version":TOOL_VERSION,"scope":"global"}));
    }
    crate::modules::sort_values(&mut tools, &mut |a, b| {
        a["package"].as_str().cmp(&b["package"].as_str())
    });
    Ok(tools)
}

pub(super) fn conflict(items: &[Value]) -> Value {
    let names = items
        .iter()
        .filter_map(|v| v["package"].as_str())
        .collect::<Vec<_>>()
        .join(", ");
    error(
        "KS_COMMAND_CONFLICT",
        &format!("Use the full library name: {names}"),
    )
}

pub(crate) fn discovery() -> Vec<Value> {
    available(None)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|tool| {
            let id = tool["package"].as_str()?;
            let root = crate::tool_root().ok()?;
            let selected = if id == FMT {
                check_fmt(&root)
            } else {
                check_tool(&root, id, "KS_COMMAND_OMITTED")
            };
            selected.ok()?;
            Some(json!({"command":tool["command"],"package":id,"scope":tool["scope"]}))
        })
        .collect()
}
