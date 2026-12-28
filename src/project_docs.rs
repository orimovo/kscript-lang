//! `kscript docs --project`: the routes, functions and types of this project
//! with the comments above them, as one page. The text of the files is read;
//! nothing is compiled or run.
use std::{fs, path::Path};

const FILES: usize = 512;
const FILE: u64 = 256 * 1024;

fn sources(folder: &Path, below: &str, found: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut names: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            Some((
                entry.file_name().into_string().ok()?,
                entry.file_type().ok()?,
            ))
        })
        .collect();
    crate::maps::arrange(&mut names, &mut |a, b| a.0.cmp(&b.0));
    for (name, kind) in names {
        if found.len() >= FILES || name.starts_with('.') || name == "libraries" || name == "target"
        {
            continue;
        }
        // A link is neither, so none leads out of the project.
        if kind.is_dir() && below.len() < 256 {
            sources(&folder.join(&name), &format!("{below}{name}/"), found);
        } else if kind.is_file() && name.ends_with(".kscript") && !name.ends_with(".test.kscript") {
            found.push(format!("{below}{name}"));
        }
    }
}

/// The line that opens a declaration, without its body.
fn declared(line: &str) -> Option<&str> {
    const OPENS: [&str; 6] = [
        "fn ",
        "struct ",
        "enum ",
        "model ",
        "modifier ",
        "interface ",
    ];
    let rest = line.strip_prefix("export ").unwrap_or(line);
    OPENS.iter().any(|word| rest.starts_with(word)).then(|| {
        let end = rest.find(" {").or_else(|| rest.find(" => "));
        rest[..end.unwrap_or(rest.len())].trim_end_matches('(')
    })
}

/// Writes the page to `.kscript/docs/project.md`. A project that was cloned
/// can hold a link there, or on the way, to a file of the person's own, so
/// none is followed: the text goes to a new file that takes the name.
pub(crate) fn write(root: &Path) -> crate::Result<()> {
    let failed = || {
        crate::diagnostic(
            "KS_DOCS_EXPORT",
            "Cannot write .kscript/docs/project.md. It and its folders must not be links",
        )
    };
    let page = markdown(root);
    let mut folder = root.to_owned();
    for part in [".kscript", "docs"] {
        folder.push(part);
        match fs::create_dir(&folder) {
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => return Err(failed()),
            _ => {}
        }
        if !crate::modules::regular(&folder).is_ok_and(|meta| meta.is_dir()) {
            return Err(failed());
        }
    }
    let file = folder.join("project.md");
    if file.symlink_metadata().is_ok()
        && !crate::modules::regular(&file).is_ok_and(|meta| meta.is_file())
    {
        return Err(failed());
    }
    let new = folder.join(format!(".project-{}", std::process::id()));
    let written = fs::File::create_new(&new)
        .and_then(|mut to| std::io::Write::write_all(&mut to, page.as_bytes()))
        .and_then(|()| fs::rename(&new, &file));
    written.map_err(|_| {
        let _ = fs::remove_file(&new);
        failed()
    })
}

pub(crate) fn markdown(root: &Path) -> String {
    let mut files = vec![];
    sources(root, "", &mut files);
    let (mut routes, mut parts) = (String::new(), String::new());
    for file in files {
        let path = root.join(&file);
        if !fs::metadata(&path).is_ok_and(|meta| meta.len() <= FILE) {
            continue;
        }
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        let (mut comment, mut part) = (String::new(), String::new());
        for line in text.lines() {
            let inner = line.trim();
            if let Some(note) = inner.strip_prefix("//") {
                comment.push_str(note.trim_start_matches('/').trim());
                comment.push(' ');
                continue;
            }
            for method in ["get", "post", "put", "patch", "delete"] {
                let call = inner
                    .strip_prefix(method)
                    .and_then(|r| r.strip_prefix("(\""));
                if let Some(at) = call.and_then(|rest| rest.split_once('"')) {
                    routes.push_str(&format!(
                        "- `{} {}` in {file}\n",
                        method.to_uppercase(),
                        at.0
                    ));
                }
            }
            // Only what stands at the left margin belongs to the file.
            if let Some(found) = (inner == line.trim_end())
                .then(|| declared(inner))
                .flatten()
            {
                part.push_str(&format!("- `{found}`"));
                if !comment.is_empty() {
                    part.push_str(&format!(": {}", comment.trim_end()));
                }
                part.push('\n');
            }
            comment.clear();
        }
        if !part.is_empty() {
            parts.push_str(&format!("\n## {file}\n\n{part}"));
        }
    }
    if !routes.is_empty() {
        routes = format!("\n## Routes\n\n{routes}");
    }
    format!("# This project\n{routes}{parts}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_project_lists_its_routes_and_declarations() {
        let root = std::env::temp_dir().join(format!("ks-project-docs-{}", std::process::id()));
        std::fs::create_dir_all(root.join("routes")).unwrap();
        std::fs::write(
            root.join("routes/web.kscript"),
            "// The home page.\nfn home(): string => \"hi\"\nroutes {\n    get(\"/\", home)\n}\n",
        )
        .unwrap();
        let text = super::markdown(&root);
        std::fs::remove_dir_all(&root).unwrap();
        assert!(text.contains("- `GET /` in routes/web.kscript"), "{text}");
        assert!(
            text.contains("- `fn home(): string`: The home page."),
            "{text}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_at_the_page_or_on_the_way_is_not_followed() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("ks-project-link-{}", std::process::id()));
        std::fs::create_dir_all(root.join("project/.kscript/docs")).unwrap();
        std::fs::create_dir_all(root.join("home")).unwrap();
        std::fs::write(root.join("home/profile"), "mine").unwrap();
        let project = root.join("project");
        symlink(
            root.join("home/profile"),
            project.join(".kscript/docs/project.md"),
        )
        .unwrap();
        assert!(super::write(&project).is_err());
        std::fs::remove_dir_all(project.join(".kscript")).unwrap();
        symlink(root.join("home"), project.join(".kscript")).unwrap();
        assert!(super::write(&project).is_err());
        assert_eq!(
            std::fs::read_to_string(root.join("home/profile")).unwrap(),
            "mine"
        );
        assert!(!root.join("home/docs").exists());
        std::fs::remove_file(project.join(".kscript")).unwrap();
        assert!(super::write(&project).is_ok());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
