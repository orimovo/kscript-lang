//! The library half of `kscript update`: the newest signed release of the
//! libraries, and the newest version of each in the shared store.
use crate::{
    Result,
    catalogue::{self, Catalogue},
    download,
    json::json,
    newest::{self, Newest, Taken},
    rights::MINIMUM,
    store::{self, Store},
};
use serde_json::Value;
use std::{env, path::PathBuf};

/// Where this installation keeps what `update` reads and writes. None in a
/// build from source, which has no publisher key and fetches no libraries.
struct Here {
    home: PathBuf,
    installed: Option<PathBuf>,
    key: &'static str,
}

fn here() -> Result<Option<Here>> {
    let Some(key) = catalogue::PUBLISHER else {
        return Ok(None);
    };
    let installed = Catalogue::place()
        .ok()
        .and_then(|path| path.parent().map(PathBuf::from));
    Ok(Some(Here {
        home: crate::global_root()?,
        installed,
        key,
    }))
}

/// Takes the newest release and fills the store. None without a publisher key.
pub(super) fn update() -> Result<Option<Value>> {
    let Some(here) = here()? else {
        return Ok(None);
    };
    let installed = here.installed.as_deref();
    newest::fetch(
        &here.home,
        installed,
        Some(here.key),
        MINIMUM,
        &download::get,
    )?;
    let home = Some(here.home.as_path());
    let Some(accepted) = Newest::accepted(home, installed, Some(here.key), MINIMUM)? else {
        return Ok(None);
    };
    let store = Store::at(env::var_os(store::VARIABLE), &here.home)?;
    let version = env!("CARGO_PKG_VERSION");
    let taken = newest::take(&accepted, &store, here.key, version, &download::get)?;
    let mut said = reply(accepted.tag(), taken);
    // The lists are in place already: they never wait for the program.
    let installed_services =
        installed.map(|folder| folder.join(format!("kscript-services{}", env::consts::EXE_SUFFIX)));
    if installed_services.is_some_and(|path| path.is_file())
        && accepted.fetched(installed)
        && accepted.tested_with(version)?
    {
        match accepted.add_program(&crate::local_service::asset(), &download::get) {
            Ok(added) => said["services"] = json!(added),
            Err(error) => said["error"] = error,
        }
    }
    Ok(Some(said))
}

/// The release that `update` would take, when it is newer than what is here.
/// Nothing is written.
pub(super) fn offered() -> Result<Option<String>> {
    let Some(here) = here()? else {
        return Ok(None);
    };
    newest::offered(
        &here.home,
        here.installed.as_deref(),
        here.key,
        MINIMUM,
        &download::get,
    )
}

fn reply(tag: &str, taken: Taken) -> Value {
    match taken {
        Taken::Current => json!({"catalogue": tag, "added": 0}),
        Taken::Unlisted => json!({"catalogue": tag}),
        Taken::Added(added) => json!({"catalogue": tag, "added": added}),
        Taken::Missing(added, missing) => {
            json!({"catalogue": tag, "added": added, "missing": missing})
        }
        Taken::Needs(range) => json!({"catalogue": tag, "needs": range}),
    }
}

/// The one line that a person reads about the libraries.
pub(super) fn line(libraries: &Value) -> Option<String> {
    let text = |key: &str| {
        libraries[key]
            .as_str()
            .map(|value| crate::terminal::clean(value).to_string())
    };
    if let Some(message) = libraries["error"]["message"].as_str() {
        let message = crate::terminal::clean(message);
        // With a release named, the lists and libraries arrived.
        return Some(match libraries["catalogue"].as_str() {
            Some(_) => format!("kscript-services was not downloaded. {message}"),
            None => format!("Libraries were not updated. {message}"),
        });
    }
    let tag = text("catalogue")?;
    if let Some(range) = text("needs") {
        return Some(format!(
            "Libraries were not moved: {tag} was tested with KScript {range}"
        ));
    }
    let missing: Vec<_> = libraries["missing"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|name| crate::terminal::clean(name).to_string())
        .collect();
    if !missing.is_empty() {
        let shown = missing
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let more = match missing.len() {
            0..=5 => String::new(),
            count => format!(" and {} more", count - 5),
        };
        return Some(format!(
            "{tag} does not hold these newest versions: {shown}{more}"
        ));
    }
    Some(match libraries["added"].as_u64()? {
        0 if libraries["services"] == true => {
            format!("Libraries are current, with a new kscript-services ({tag})")
        }
        0 => format!("Libraries are current ({tag})"),
        added => {
            format!("Library versions added from {tag}: {added}. In a project: kscript lib update")
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_says_what_became_of_the_libraries() {
        let said = |taken| line(&reply("catalog/12.1", taken)).unwrap();
        assert_eq!(said(Taken::Current), "Libraries are current (catalog/12.1)");
        assert_eq!(
            said(Taken::Added(3)),
            "Library versions added from catalog/12.1: 3. In a project: kscript lib update"
        );
        assert_eq!(
            said(Taken::Needs(">=0.23.0".into())),
            "Libraries were not moved: catalog/12.1 was tested with KScript >=0.23.0"
        );
        assert_eq!(
            said(Taken::Missing(2, vec!["kscript/demo 1.10.0".into()])),
            "catalog/12.1 does not hold these newest versions: kscript/demo 1.10.0"
        );
        // A release without the lists has nothing to say.
        assert_eq!(line(&reply("catalog/12.1", Taken::Unlisted)), None);
        let services = json!({"catalogue": "catalog/12.1", "added": 0, "services": true});
        assert_eq!(
            line(&services).unwrap(),
            "Libraries are current, with a new kscript-services (catalog/12.1)"
        );
        let half =
            json!({"catalogue": "catalog/12.1", "added": 0, "error": {"message": "Offline"}});
        assert_eq!(
            line(&half).unwrap(),
            "kscript-services was not downloaded. Offline"
        );
        let failed = json!({"error": {"code": "KS_DOWNLOAD", "message": "Offline"}});
        assert_eq!(
            line(&failed).unwrap(),
            "Libraries were not updated. Offline"
        );
    }
}
