//! The library half of `kscript update`: the newest signed release of the
//! libraries, and the newest version of each in the shared store.
use crate::{
    Result,
    catalogue::{self, Catalogue},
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
    newest::fetch(&here.home, installed, Some(here.key), MINIMUM, &newest::get)?;
    let home = Some(here.home.as_path());
    let Some(accepted) = Newest::accepted(home, installed, Some(here.key), MINIMUM)? else {
        return Ok(None);
    };
    let store = Store::at(env::var_os(store::VARIABLE), &here.home)?;
    let version = env!("CARGO_PKG_VERSION");
    let taken = newest::take(&accepted, &store, here.key, version, &newest::get)?;
    Ok(Some(reply(accepted.tag(), taken)))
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
        &newest::get,
    )
}

fn reply(tag: &str, taken: Taken) -> Value {
    match taken {
        Taken::Current => json!({"catalogue": tag, "added": 0}),
        Taken::Unlisted => json!({"catalogue": tag}),
        Taken::Added(added) => json!({"catalogue": tag, "added": added}),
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
        return Some(format!("Libraries were not updated. {message}"));
    }
    let tag = text("catalogue")?;
    if let Some(range) = text("needs") {
        return Some(format!(
            "Libraries were not moved: {tag} was tested with KScript {range}"
        ));
    }
    Some(match libraries["added"].as_u64()? {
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
        // A release without the lists has nothing to say.
        assert_eq!(line(&reply("catalog/12.1", Taken::Unlisted)), None);
        let failed = json!({"error": {"code": "KS_DOWNLOAD", "message": "Offline"}});
        assert_eq!(
            line(&failed).unwrap(),
            "Libraries were not updated. Offline"
        );
    }
}
