//! The public address of an application: `origin` under `http` in the root
//! kscript.json, or under the environment that runs. It decides whose session
//! cookies count, so it is reviewed with the program: the lock lists it, the
//! compiler writes it into the program and no request or variable changes it.
use super::{Module, environment};
use crate::{
    json::json,
    vm::{Op, Program},
};
use serde_json::{Map, Value};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

const KEY: &str = "origin";
/// What `kscript/auth` asks its service for a new visitor.
const BEGINS: &str = "auth.beginBrowser";

/// Takes each origin out of the policy, as the lock lists what the application
/// allows: `origin` for the project and `origin.staging` for an environment.
/// The error is the key of one that is no https address.
pub(super) fn taken(
    policy: &mut Value,
    environments: Option<&Value>,
) -> Result<Map<String, Value>, String> {
    let mut found = Map::new();
    let mut keep = |key: String, own: &Value, at: String| {
        if !origin(own) {
            return Err(at);
        }
        found.insert(key, json!([own]));
        Ok(())
    };
    if let Some(own) = policy.as_object_mut().and_then(|p| p.remove(KEY)) {
        keep(KEY.into(), &own, ["/http/", KEY].concat())?;
    }
    for (name, fields) in environments
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        if let Some(own) = fields.get(KEY) {
            let name_in = super::manifest::escaped(name);
            let at = ["/environments/", &name_in, "/", KEY].concat();
            keep([KEY, ".", name].concat(), own, at)?;
        }
    }
    Ok(found)
}

/// One https address without a path.
pub(super) fn origin(value: &Value) -> bool {
    value.as_str().is_some_and(super::http::https_origin)
}

/// Whether the lines of `hostPolicy` leave this key out.
pub(super) fn owns(key: &str) -> bool {
    key.split('.').next() == Some(KEY)
}

/// What `hostOrigin()` is in this program: its address, an empty text when only
/// a person at this computer has one, and null for a program without any.
pub(crate) fn chosen(root: &Module) -> Option<&str> {
    let policy = &root.manifest.as_deref()?["httpPolicy"];
    let of = |key: &str| policy[key][0].as_str();
    let name = environment::current();
    name.and_then(|name| of(&[KEY, ".", &name].concat()))
        .or_else(|| of(KEY))
}

/// Whether `http://localhost` can be the address too. Only a program that runs
/// from its source, in one of two environments with a fixed name. Nothing in
/// kscript.json and no variable can say yes for a built program.
pub(crate) fn local() -> bool {
    environment::running() && environment::current().is_some_and(|n| n == "dev" || n == "local")
}

/// Whether a program starts browser sessions and has no address for them, so
/// that every sign-in page fails. Said once at the start, before a visitor
/// finds out: a made-up cookie must never be able to fill a log.
pub(crate) fn missing(modules: &[Module], program: &Program) -> bool {
    let begins = |op: &Op| matches!(op, Op::String(s) if *program.strings[*s] == *BEGINS);
    // An older adapter takes the address from the program itself.
    let asks = |m: &Module| {
        let name = m.manifest.as_ref().map(|m| &m["name"]);
        name.is_some_and(|name| name == "kscript/http") && m.source.contains("hostOrigin")
    };
    chosen(&modules[0]).is_none()
        && !local()
        && modules.iter().any(asks)
        && program.strings.iter().any(|s| **s == *BEGINS)
        && (program.reachable().iter())
            .zip(&program.bodies)
            .any(|(kept, body)| *kept && body.ops.iter().any(begins))
}

/// What `make app` puts behind the `deploy --lock` of the files it writes.
/// Nobody has had the chance to name the address of that site yet. It leaves
/// out this early word only: a build and a deployment still refuse.
pub(crate) const NEW_PROJECT: &str = "--new-project";

/// Set by `kscript build` for production.
static REQUIRED: AtomicBool = AtomicBool::new(false);

/// From here on a program that `missing` names is not built.
pub(crate) fn require() {
    REQUIRED.store(true, Relaxed);
}

/// Refuses what would only fail once a visitor finds it.
pub(crate) fn check(modules: &[Module], program: &Program) -> super::Result<()> {
    if REQUIRED.load(Relaxed) && missing(modules, program) {
        let name = environment::current();
        return Err(refusal(name.as_deref(), text!("then kscript lock")));
    }
    Ok(())
}

/// Said by `kscript build` for production and by `kscript deploy`, with the
/// environment that has no address, where one is named. `after` ends the
/// commands that follow the change of kscript.json.
pub(crate) fn refusal(environment: Option<&str>, after: &str) -> Value {
    let lacks = match environment {
        Some(name) => format!("the environment {name} has no address, so"),
        None => "without http.origin".to_owned(),
    };
    let message =
        format!("Sign-in needs the address of the site: {lacks} every page of this program fails");
    let mut e = crate::diagnostic("KS_ORIGIN", &message);
    let own = match environment {
        Some(name) => format!("\"environments\".\"{name}\""),
        None => "the environment that runs".to_owned(),
    };
    e["help"] = json!(format!(
        "Add \"origin\": \"https://shop.example\", with your address, to kscript.json: under \"http\" for every environment, or under {own} for that one. Then run kscript lib get, {after}. Sign-in cannot be tried in a container on this computer, because a built program takes only an https address: try sign-in with kscript serve --service local, and the image with a real address"
    ));
    if let Some(name) = environment {
        e["environment"] = json!(name);
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    use environment::Mode;

    #[test]
    fn only_a_run_from_source_in_two_environments_is_local() {
        for mode in [Mode::Check, Mode::Run, Mode::Build, Mode::Test] {
            for name in [
                "dev",
                "local",
                "ci",
                "prod",
                "production",
                "Local",
                "none",
                "test",
            ] {
                environment::pretend(mode, name);
                let expected = mode == Mode::Run && matches!(name, "dev" | "local");
                assert_eq!(local(), expected, "{name}");
            }
        }
    }

    #[test]
    fn the_refusal_names_the_way_to_try_sign_in_and_the_image() {
        let e = refusal(Some("srv"), "then kscript lock");
        assert_eq!(e["environment"], "srv");
        assert!(
            e["message"].as_str().unwrap().contains("environment srv"),
            "{e}"
        );
        let help = e["help"].as_str().unwrap();
        for way in [
            "under \"http\"",
            "under \"environments\".\"srv\"",
            "sign-in with kscript serve --service local",
            "the image with a real address",
        ] {
            assert!(help.contains(way), "{help}");
        }
    }

    #[test]
    fn an_origin_is_one_https_address() {
        for good in ["https://shop.example", "https://a.b-c.example:8443"] {
            assert!(origin(&json!(good)), "{good}");
        }
        for bad in [
            json!("http://shop.example"),
            json!("http://localhost:8000"),
            json!("https://localhost"),
            json!("https://shop.example/"),
            json!("https://shop.example/shop"),
            json!("https://shop.example?a"),
            json!("https://a@shop.example"),
            json!("https://*.shop.example"),
            json!("https://Shop.example"),
            json!("https://shop.example."),
            json!("https://shop.example:443"),
            json!("https://10.0.0.1"),
            json!("https://a.example https://b.example"),
            json!("https://a.example\nlocal\t1"),
            json!("shop.example"),
            json!(""),
            json!(null),
            json!(["https://shop.example"]),
        ] {
            assert!(!origin(&bad), "{bad}");
        }
    }
}
