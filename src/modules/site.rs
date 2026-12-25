//! The public address of an application: `origin` under `http` in the root
//! kscript.json, or under the environment that runs. It decides whose session
//! cookies count, so it is reviewed with the program: the lock lists it, the
//! compiler writes it into the program and no request or variable changes it.
use super::{Module, environment, http_policy};
use crate::{
    json::json,
    vm::{Op, Program},
};
use serde_json::{Map, Value};

const KEY: &str = "origin";
/// What `kscript/auth` asks its service for a new visitor.
const BEGINS: &str = "auth.beginBrowser";

/// Move each origin to where the lock lists what the application allows:
/// `origin` for the project and `origin.staging` for an environment.
pub(super) fn listed(policy: &mut Value, environments: Option<&Value>) -> bool {
    let Some(policy) = policy.as_object_mut() else {
        return false;
    };
    let mut found = Map::new();
    if let Some(own) = policy.remove(KEY) {
        found.insert(KEY.into(), json!([own]));
    }
    for (name, fields) in environments
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        if let Some(own) = fields.get(KEY) {
            found.insert([KEY, ".", name].concat(), json!([own]));
        }
    }
    let right = |list: &Value| origin(&list[0]);
    if !found.values().all(right) || !http_policy(&Value::Object(policy.clone())) {
        return false;
    }
    policy.append(&mut found);
    true
}

/// One https address without a path.
pub(super) fn origin(value: &Value) -> bool {
    value.as_str().is_some_and(super::https_origin)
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
