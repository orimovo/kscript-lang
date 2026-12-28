//! The `http` object of the root kscript.json: what the reviewed HTTP adapter
//! may send beyond its strict defaults, who may read an answer from another
//! site and how large a body may be. The adapter reads it as lines of text.
use crate::json::json;
use crate::maps::BTreeSet;
use serde_json::Value;

/// A key with something wrong: its JSON pointer and what to do about it.
pub(super) type Wrong = (String, String);

const KB: u64 = 1024;
const MB: u64 = 1024 * KB;
/// The largest body in memory: a value holds 1 MiB, and a request is its head
/// as well.
const BODY: u64 = 896 * KB;
const UPLOAD: u64 = 1024 * MB;

/// Headers that only the server writes, each with what to use instead.
const OWN: [(&str, &str); 23] = [
    ("access-control-", "Use corsOrigins"),
    ("connection", SERVER),
    ("keep-alive", SERVER),
    ("proxy-connection", SERVER),
    ("te", SERVER),
    ("trailer", SERVER),
    ("transfer-encoding", SERVER),
    ("upgrade", SERVER),
    ("content-length", SERVER),
    ("date", SERVER),
    ("allow", SERVER),
    ("x-content-type-options", "It is always nosniff"),
    ("cross-origin-resource-policy", "Use corsOrigins"),
    (
        "x-frame-options",
        "Use frame-ancestors in Content-Security-Policy",
    ),
    ("content-type", ANSWER),
    ("content-encoding", ANSWER),
    ("content-disposition", ANSWER),
    ("content-range", ANSWER),
    ("accept-ranges", ANSWER),
    ("etag", ANSWER),
    ("location", "Return a redirect"),
    ("refresh", "Return a redirect"),
    ("set-cookie", "Use addCookie for one answer"),
];
const SERVER: &str = "The server writes it";
const ANSWER: &str = "It describes one answer, not every one";

/// What the adapter gets, with a list of texts for every key.
pub(super) fn policy(policy: &Value) -> Result<Value, Wrong> {
    let at = |key: &str| format!("/http/{key}");
    let Some(fields) = policy.as_object() else {
        return Err(("/http".into(), "Give an object".into()));
    };
    let mut found = json!({});
    for (key, value) in fields {
        let wrong = |help: &str| (at(key), help.to_owned());
        let lines = match key.as_str() {
            "headers" => headers(value)?,
            "corsCredentials" => match value.as_bool() {
                Some(true) => vec!["true".into()],
                Some(false) => continue,
                None => return Err(wrong("Give true or false")),
            },
            // A file of the project, read into the program when it is compiled.
            "errorPage" => match value.as_str() {
                Some(path) if page_path(path) => vec![path.into()],
                _ => {
                    return Err(wrong(
                        "Give a file of the project, such as \"errors/500.html\"",
                    ));
                }
            },
            "log" if value == "requests" => vec!["requests".into()],
            "log" => return Err(wrong("Give \"requests\" for a line for every request")),
            "bodyLimit" | "formLimit" | "uploadLimit" => {
                let (most, help) = if key == "formLimit" {
                    (BODY, "Give a size from 1KB to 896KB, such as \"64KB\"")
                } else if key == "bodyLimit" {
                    (
                        BODY,
                        "Give a size from 1KB to 896KB. More than that comes as a file of a form, up to uploadLimit",
                    )
                } else {
                    (UPLOAD, "Give a size from 1KB to 1024MB, such as \"20MB\"")
                };
                let size = value.as_str().and_then(size);
                let size = size.filter(|size| (KB..=most).contains(size));
                vec![size.ok_or_else(|| wrong(help))?.to_string()]
            }
            _ => list(key, value)?,
        };
        found[key.as_str()] = json!(lines);
    }
    let any = |key: &str| found.get(key).is_some();
    if any("corsCredentials") && found["corsOrigins"][0] == "*" {
        return Err((
            at("corsOrigins"),
            "List the origins that may send cookies, or remove corsCredentials".into(),
        ));
    }
    for key in ["corsHeaders", "corsPaths", "corsCredentials"] {
        if any(key) && !any("corsOrigins") {
            return Err((at(key), "It needs corsOrigins".into()));
        }
    }
    Ok(found)
}

/// A plain relative path of an `.html` file below the project.
fn page_path(path: &str) -> bool {
    path.ends_with(".html")
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
}

fn list(key: &str, value: &Value) -> Result<Vec<String>, Wrong> {
    let valid: fn(&str) -> bool = match key {
        "contentSecurityPolicy"
        | "cacheControl"
        | "referrerPolicy"
        | "openerPolicy"
        | "permissionsPolicy" => header_text,
        "cookieDomains" => domain_name,
        "redirectOrigins" => https_origin,
        "sessionSameSite" => same_site,
        "sessionCookie" => cookie_name,
        "corsOrigins" => |value| value == "*" || origin(value),
        "corsHeaders" => token,
        "corsPaths" => path,
        _ => return Err((format!("/http/{key}"), String::new())),
    };
    // One answer only, so a manifest can never hold both.
    let limit = if matches!(key, "sessionSameSite" | "sessionCookie") {
        1
    } else {
        16
    };
    let items = value.as_array().filter(|l| (1..=limit).contains(&l.len()));
    let Some(items) = items else {
        let help = format!("Give a list of 1 to {limit}");
        return Err((format!("/http/{key}"), help));
    };
    let mut seen = BTreeSet::new();
    for (i, item) in items.iter().enumerate() {
        let text = item.as_str().unwrap_or("\n");
        let at = format!("/http/{key}/{i}");
        if !valid(text) {
            return Err((at, advice(key, text)));
        }
        if !seen.insert(text) {
            return Err((at, "It is here twice".into()));
        }
        if text == "*" && items.len() > 1 {
            return Err((at, "Leave \"*\" out, or give nothing else".into()));
        }
    }
    Ok(items
        .iter()
        .filter_map(Value::as_str)
        .map(String::from)
        .collect())
}

/// The `headers` of each environment, as `headers.staging`, checked by the
/// rules of `http.headers`.
pub(super) fn environment_headers(
    environments: Option<&Value>,
) -> Result<serde_json::Map<String, Value>, Wrong> {
    let mut found = serde_json::Map::new();
    let all = environments.and_then(Value::as_object);
    for (name, fields) in all.into_iter().flatten() {
        let Some(own) = fields.get("headers") else {
            continue;
        };
        let lines = headers(own).map_err(|(key, help)| {
            let name = super::manifest::escaped(name);
            (
                key.replacen("/http", &format!("/environments/{name}"), 1),
                help,
            )
        })?;
        found.insert(format!("headers.{name}"), json!(lines));
    }
    Ok(found)
}

fn headers(value: &Value) -> Result<Vec<String>, Wrong> {
    let all = value.as_object();
    let Some(all) = all.filter(|all| (1..=32).contains(&all.len())) else {
        let help = "Give 1 to 32 headers, each with its value";
        return Err(("/http/headers".into(), help.into()));
    };
    let mut seen = BTreeSet::new();
    let mut lines = vec![];
    for (name, value) in all {
        let wrong = |help: &str| {
            let at = format!("/http/headers/{}", super::manifest::escaped(name));
            (at, help.to_owned())
        };
        let lower = name.to_ascii_lowercase();
        if !token(name) {
            return Err(wrong("A name has letters, digits and hyphens"));
        }
        let own = OWN.iter().find(|(own, _)| match own.ends_with('-') {
            true => lower.starts_with(own),
            false => lower == *own,
        });
        if let Some((_, help)) = own {
            return Err(wrong(help));
        }
        let Some(value) = value.as_str().filter(|value| header_text(value)) else {
            return Err(wrong("Give a text of visible ASCII, up to 4096 characters"));
        };
        if !seen.insert(lower) {
            return Err(wrong("Two names differ only in case"));
        }
        lines.push(format!("{name}: {value}"));
    }
    Ok(lines)
}

/// What this `Content-Security-Policy` does to the client of live components,
/// a script of the site that sends requests to the site. Each of the two gets 0
/// when the policy allows it, 1 when it may not and 2 when it does not.
pub(super) fn blocks_live(policies: &str) -> u8 {
    const MAY: u8 = 1;
    const STOPS: u8 = 2;
    let (mut script, mut connect) = (0, 0);
    // Each policy of a list holds.
    for policy in policies.split(',') {
        let words = |rule: &str| -> Vec<String> {
            let words = rule.split_ascii_whitespace();
            words.map(str::to_ascii_lowercase).collect()
        };
        let rules: Vec<_> = policy.split(';').map(words).collect();
        // The first rule of a name counts.
        let of = |name: &str| {
            let rule = rules
                .iter()
                .find(|r| r.first().is_some_and(|f| f == name))?;
            Some(&rule[1..])
        };
        let has = |all: &[String], word: &str| all.iter().any(|one| one == word);
        let level = |sources: Option<&[String]>| match sources {
            None => 0,
            Some(all) if has(all, "'self'") || has(all, "*") => 0,
            // A quoted word names no address, so it lets nothing of a site in.
            Some(all) if all.iter().all(|one| one.starts_with('\'')) => STOPS,
            // An address can be the site's own.
            Some(_) => MAY,
        };
        let scripts = of("script-src-elem")
            .or_else(|| of("script-src"))
            .or_else(|| of("default-src"));
        // It takes `'self'` away, and the client has no nonce and no hash.
        let dynamic = scripts.is_some_and(|all| has(all, "'strict-dynamic'"));
        script = script.max(if dynamic { STOPS } else { level(scripts) });
        connect = connect.max(level(of("connect-src").or_else(|| of("default-src"))));
        if of("sandbox")
            .is_some_and(|all| !(has(all, "allow-scripts") && has(all, "allow-same-origin")))
        {
            (script, connect) = (STOPS, STOPS);
        }
        // The client reads an answer as HTML, which some browsers then refuse.
        if of("require-trusted-types-for").is_some() {
            script = script.max(MAY);
        }
    }
    (script * crate::system::SCRIPT) | (connect * crate::system::CONNECT)
}

fn advice(key: &str, value: &str) -> String {
    let fixed = value.trim().to_ascii_lowercase();
    let near = match key {
        "corsOrigins" | "redirectOrigins" => {
            let (scheme, rest) = fixed.split_once("://").unwrap_or(("https", &fixed));
            let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
            let host = host.strip_suffix(if scheme == "http" { ":80" } else { ":443" });
            let host = host.unwrap_or(rest.split(['/', '?', '#']).next().unwrap_or_default());
            let here = format!("{scheme}://{host}");
            let secure = format!("https://{host}");
            let ok = |text: &String| key == "corsOrigins" && origin(text) || https_origin(text);
            [here, secure].into_iter().find(ok)
        }
        "corsPaths" => Some(format!("/{}", fixed.trim_matches('/'))).filter(|text| path(text)),
        "sessionCookie" => {
            let name = fixed.strip_prefix("__host-").unwrap_or(&fixed);
            Some(name.to_owned()).filter(|name| cookie_name(name))
        }
        _ => None,
    };
    match (near, key) {
        (Some(near), _) => format!("Write \"{near}\""),
        (_, "corsOrigins") => {
            "Give the scheme and host, such as \"https://app.example.com\"".into()
        }
        (_, "corsPaths") => "Give the start of a path, such as \"/api\"".into(),
        (_, "corsHeaders") => "Give the name of a header".into(),
        _ => String::new(),
    }
}

/// `900KB` or `4MB`, in powers of two as `--memory` takes them.
fn size(text: &str) -> Option<u64> {
    let (number, unit) = match text.strip_suffix("KB") {
        Some(number) => (number, KB),
        None => (text.strip_suffix("MB")?, MB),
    };
    let count: u64 = number.parse().ok()?;
    (count.to_string() == number).then_some(())?;
    count.checked_mul(unit)
}

// What follows `__Host-` in the name of the sign-in cookie. The names of the
// other cookies that libraries keep are taken.
fn cookie_name(value: &str) -> bool {
    (1..=32).contains(&value.len())
        && value.starts_with(|c: char| c.is_ascii_lowercase())
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !matches!(value, "guest" | "visit")
        && !value.starts_with("oidc")
}

// The sign-in cookies' SameSite. `None` and other spellings are never accepted.
fn same_site(value: &str) -> bool {
    matches!(value, "Lax" | "Strict")
}

fn token(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

// `/` or `/api/v1`. A request path is compared as it is sent.
fn path(value: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"/-._~".contains(&b);
    value.len() <= 256
        && value.bytes().all(plain)
        && value.strip_prefix('/').is_some_and(|rest| {
            let mut parts = rest.split('/');
            rest.is_empty() || parts.all(|part| !matches!(part, "" | "." | ".."))
        })
}

// Printable ASCII only, so a value can never end a header or a policy line.
fn header_text(value: &str) -> bool {
    (1..=4096).contains(&value.len())
        && value.bytes().all(|b| (b' '..=b'~').contains(&b))
        && value.trim() == value
}

// A lowercase DNS name with at least two labels. No IP address, wildcard,
// leading dot or trailing dot.
fn domain_name(value: &str) -> bool {
    value.len() <= 253
        && value.contains('.')
        && value.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        && value
            .rsplit('.')
            .next()
            .is_some_and(|last| last.bytes().any(|b| b.is_ascii_lowercase()))
}

// `https://host` or `https://host:port` in canonical form. No path, query,
// user information or default port.
pub(super) fn https_origin(value: &str) -> bool {
    let Some(authority) = value.strip_prefix("https://") else {
        return false;
    };
    match authority.split_once(':') {
        None => domain_name(authority),
        Some((host, number)) => domain_name(host) && port(number, 443),
    }
}

fn port(value: &str, usual: u16) -> bool {
    let number = value.parse::<u16>();
    number.is_ok_and(|p| p != 0 && p != usual && p.to_string() == value)
}

/// Whether this origin is a page on the same computer, which counts only while
/// developing.
fn local(value: &str) -> bool {
    let (rest, usual) = match value.strip_prefix("http://") {
        Some(rest) => (rest, 80),
        None => match value.strip_prefix("https://") {
            Some(rest) => (rest, 443),
            None => return false,
        },
    };
    ["localhost", "127.0.0.1", "[::1]"].iter().any(|host| {
        rest.strip_prefix(host).is_some_and(|end| {
            end.is_empty() || end.strip_prefix(':').is_some_and(|p| port(p, usual))
        })
    })
}

fn origin(value: &str) -> bool {
    https_origin(value) || local(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(text: &str) -> Wrong {
        policy(&serde_json::from_str(text).unwrap()).expect_err(text)
    }

    #[test]
    fn a_policy_stops_live_components_may_or_does_not() {
        use crate::system::{CONNECT, SCRIPT};
        let own = "script-src 'self'; connect-src 'self'";
        for (policy, script, connect) in [
            ("default-src 'self'", 0, 0),
            ("frame-ancestors 'none'", 0, 0),
            ("default-src *", 0, 0),
            (
                "DEFAULT-SRC 'none'; Script-Src 'SELF'; connect-src 'self'",
                0,
                0,
            ),
            (
                "default-src 'none'; script-src-elem 'self'; connect-src 'self'",
                0,
                0,
            ),
            ("default-src 'none'", 2, 2),
            ("default-src 'none'; script-src 'self'", 0, 2),
            ("default-src 'self'; script-src 'unsafe-inline'", 2, 0),
            ("default-src 'self'; script-src-elem 'none'", 2, 0),
            ("default-src 'self'; script-src 'nonce-abc'", 2, 0),
            ("script-src 'self' 'strict-dynamic'", 2, 0),
            ("connect-src", 0, 2),
            // The first rule of a name counts.
            ("script-src 'none'; script-src 'self'", 2, 0),
            ("script-src self", 1, 0),
            ("default-src https:", 1, 1),
            ("connect-src https://api.example.com", 0, 1),
            ("require-trusted-types-for 'script'", 1, 0),
            ("sandbox allow-scripts", 2, 2),
            ("sandbox allow-scripts allow-same-origin", 0, 0),
            // Each policy of a list holds.
            (own, 0, 0),
            ("default-src 'self', default-src 'none'", 2, 2),
        ] {
            let expected = (script * SCRIPT) | (connect * CONNECT);
            assert_eq!(blocks_live(policy), expected, "{policy}");
        }
    }

    #[test]
    fn a_policy_becomes_lists_of_text() {
        let text = r#"{"headers":{"X-Served-By":"books"},"corsOrigins":["https://app.example.com","http://localhost:5173","http://[::1]"],
            "corsHeaders":["X-Trace"],"corsPaths":["/api","/"],"corsCredentials":true,"bodyLimit":"512KB","uploadLimit":"1KB"}"#;
        let found = policy(&serde_json::from_str(text).unwrap()).unwrap();
        assert_eq!(found["headers"][0], "X-Served-By: books");
        assert_eq!(found["corsCredentials"][0], "true");
        assert_eq!(found["bodyLimit"][0], "524288");
        assert_eq!(found["uploadLimit"][0], "1024");
        let off = json!({"corsCredentials": false, "corsOrigins": ["*"]});
        assert_eq!(policy(&off).unwrap(), json!({"corsOrigins": ["*"]}));
    }

    #[test]
    fn what_is_not_safe_is_refused_at_its_key() {
        for (text, key) in [
            (r#"{"headers":[]}"#, "headers"),
            (r#"{"headers":{}}"#, "headers"),
            (r#"{"headers":{"X-A":""}}"#, "headers/X-A"),
            (r#"{"headers":{"X-A":1}}"#, "headers/X-A"),
            (r#"{"headers":{"X-A":"a\r\nX-B: 1"}}"#, "headers/X-A"),
            (r#"{"headers":{"X A":"1"}}"#, "headers/X A"),
            (r#"{"headers":{"X-A:b":"1"}}"#, "headers/X-A:b"),
            (r#"{"headers":{"X-A":"1","x-a":"2"}}"#, "headers/x-a"),
            (r#"{"headers":{"Set-Cookie":"a=1"}}"#, "headers/Set-Cookie"),
            (
                r#"{"headers":{"Access-Control-Max-Age":"1"}}"#,
                "headers/Access-Control-Max-Age",
            ),
            (
                r#"{"headers":{"Refresh":"0; url=https://evil.test"}}"#,
                "headers/Refresh",
            ),
            (r#"{"corsOrigins":[]}"#, "corsOrigins"),
            (r#"{"corsOrigins":"*"}"#, "corsOrigins"),
            (r#"{"corsOrigins":["null"]}"#, "corsOrigins/0"),
            (r#"{"corsOrigins":["*","https://a.test"]}"#, "corsOrigins/0"),
            (
                r#"{"corsOrigins":["https://a.test","https://*.a.test"]}"#,
                "corsOrigins/1",
            ),
            (r#"{"corsOrigins":["https://a@b.test"]}"#, "corsOrigins/0"),
            (
                r#"{"corsOrigins":["http://localhost.evil.test"]}"#,
                "corsOrigins/0",
            ),
            (
                r#"{"corsOrigins":["http://localhost:80"]}"#,
                "corsOrigins/0",
            ),
            (
                r#"{"corsOrigins":["*"],"corsCredentials":true}"#,
                "corsOrigins",
            ),
            (r#"{"corsCredentials":true}"#, "corsCredentials"),
            (r#"{"corsPaths":["/api"]}"#, "corsPaths"),
            (
                r#"{"corsOrigins":["*"],"corsPaths":["api"]}"#,
                "corsPaths/0",
            ),
            (
                r#"{"corsOrigins":["*"],"corsPaths":["/a/../b"]}"#,
                "corsPaths/0",
            ),
            (
                r#"{"corsOrigins":["*"],"corsHeaders":["X A"]}"#,
                "corsHeaders/0",
            ),
            (r#"{"bodyLimit":4}"#, "bodyLimit"),
            (r#"{"bodyLimit":"897KB"}"#, "bodyLimit"),
            (r#"{"bodyLimit":"04KB"}"#, "bodyLimit"),
            (r#"{"bodyLimit":"1000"}"#, "bodyLimit"),
            (r#"{"uploadLimit":"1025MB"}"#, "uploadLimit"),
        ] {
            assert_eq!(refused(text).0, format!("/http/{key}"), "{text}");
        }
    }

    #[test]
    fn an_origin_that_is_nearly_right_is_corrected() {
        for (given, fixed) in [
            ("https://App.example.com", "https://app.example.com"),
            ("https://app.example.com/", "https://app.example.com"),
            (
                "https://app.example.com/shop?x=1",
                "https://app.example.com",
            ),
            ("https://app.example.com:443", "https://app.example.com"),
            ("http://app.example.com", "https://app.example.com"),
            ("app.example.com", "https://app.example.com"),
            ("http://localhost:80/", "http://localhost"),
        ] {
            let text = json!({"corsOrigins": [given]});
            let (_, help) = policy(&text).unwrap_err();
            assert!(help.contains(&format!("\"{fixed}\"")), "{given}: {help}");
        }
    }
}
