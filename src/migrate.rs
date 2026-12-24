//! `kscript migrate FILE --dry-run`: report the edits that move legacy
//! `interface` records to `struct`. It reads source and never writes, so the
//! report is a reviewable proposal. A second run over migrated source finds
//! no edit.
use super::*;
use crate::json::json;

const REPLACEMENT: &str = "struct";

pub(crate) fn preview(path: &Path, dev: bool) -> Result<Value> {
    let modules = modules::load(path, dev)?;
    let mut files = vec![];
    let mut blocked = vec![];
    let mut prerequisites = vec![];
    for module in &modules {
        let Ok(sites) = syntax::record_sites(&module.source) else {
            continue;
        };
        let legacy: Vec<_> = sites.iter().filter(|s| s.keyword == "interface").collect();
        let file = module.path.to_string_lossy();
        if !module.is_local() {
            // A dependency migrates in its own repository, leaves first.
            if !legacy.is_empty() {
                prerequisites.push(json!({
                    "package": file,
                    "records": legacy.len(),
                    "reason": "dependency: migrate it in its own repository",
                }));
            }
            continue;
        }
        let mut edits = vec![];
        for site in legacy {
            let (line, column) = position(&module.source, site.start);
            if site.own_members == 0 {
                // Only a composition list: it may become a contract later.
                blocked.push(json!({
                    "file": file, "name": site.name, "start": site.start, "end": site.end,
                    "line": line, "column": column,
                    "reason": "empty declaration: review manually",
                }));
            } else {
                edits.push(json!({
                    "start": site.start, "end": site.end, "line": line, "column": column,
                    "name": site.name, "replace": REPLACEMENT,
                }));
            }
        }
        if !edits.is_empty() {
            files.push(json!({
                "file": file,
                "sha256": modules::digest(&module.source),
                "edits": edits,
            }));
        }
    }
    let count: usize = files
        .iter()
        .map(|f| f["edits"].as_array().map_or(0, Vec::len))
        .sum();
    Ok(json!({
        "schemaVersion": 1,
        "dryRun": true,
        "edits": count,
        "files": files,
        "blocked": blocked,
        "prerequisites": prerequisites,
    }))
}

// One-based line and column, counted in characters.
fn position(source: &str, offset: usize) -> (usize, usize) {
    let head = &source[..offset.min(source.len())];
    let line = head.matches('\n').count() + 1;
    let column = head.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, column)
}
