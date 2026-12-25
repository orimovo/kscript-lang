//! What a page of `kscript serve` gets with it, so that it follows a saved
//! change. Only a page that the developer's own browser opens has this.
use std::fmt::Write;

/// Asks once a second while somebody looks at the page.
const SCRIPT: &str = r#"(()=>{let seen,bar;const ask=async()=>{try{if(!document.hidden){const answer=await fetch("/_kscript/reload",{cache:"no-store"});if(answer.ok){const now=await answer.json();if(seen!==undefined&&now.version!==seen)return location.reload();seen=now.version;if(!now.problem){bar?.remove();bar=undefined}else{if(!bar){bar=document.createElement("div");bar.style.cssText="position:fixed;inset:auto 0 0 0;z-index:2147483647;padding:12px 16px;background:#7f1d1d;color:#fff;font:14px/1.4 ui-monospace,monospace";bar.setAttribute("role","alert");document.body.append(bar)}bar.textContent=now.problem}}}}catch{}setTimeout(ask,1000)};ask()})()"#;

/// The answer with the script, when it is a whole page.
pub fn with_script(reply: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(reply).ok()?;
    let (head, body) = text.split_once("\r\n\r\n")?;
    let length = format!("{}", body.len());
    let mut lines = head.split("\r\n");
    let mut out = format!("{}\r\n", lines.next()?);
    let (mut html, mut whole) = (false, false);
    let script = format!("<script>{SCRIPT}</script>");
    for line in lines {
        let (name, value) = line.split_once(':')?;
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "content-type" => html = value.to_ascii_lowercase().starts_with("text/html"),
            "content-length" => {
                whole = value == length;
                let _ = write!(out, "{name}: {}\r\n", body.len() + script.len());
                continue;
            }
            "content-security-policy" => {
                let _ = write!(out, "{name}: {}\r\n", policy(value));
                continue;
            }
            _ => {}
        }
        let _ = write!(out, "{line}\r\n");
    }
    (html && whole).then(|| format!("{out}\r\n{body}{script}").into_bytes())
}

/// The policy of the page with room for this one script and its question.
fn policy(given: &str) -> String {
    let mut all: Vec<(String, String)> = vec![];
    for rule in given.split(';').map(str::trim).filter(|r| !r.is_empty()) {
        let (name, sources) = rule.split_once(' ').unwrap_or((rule, ""));
        all.push((name.to_ascii_lowercase(), sources.trim().to_owned()));
    }
    let mut allow = |names: [&str; 2], source: &str| {
        let own = names
            .iter()
            .find_map(|name| all.iter().position(|(n, _)| n == name));
        let from = own.or_else(|| all.iter().position(|(n, _)| n == "default-src"));
        // Without a rule everything is allowed.
        let Some(from) = from else { return };
        let held: Vec<_> = all[from].1.split(' ').collect();
        // A digest would take away what 'unsafe-inline' allows.
        let strict = |s: &&str| s.starts_with("'nonce-") || s.starts_with("'sha");
        if held.contains(&source)
            || held.contains(&"'unsafe-inline'")
                && !held.iter().any(strict)
                && names[1] == "script-src"
        {
            return;
        }
        let kept = held.into_iter().filter(|s| *s != "'none'");
        let sources = kept.chain([source]).collect::<Vec<_>>().join(" ");
        match own {
            Some(at) => all[at].1 = sources,
            None => all.push((names[1].to_owned(), sources)),
        }
    };
    allow(["script-src-elem", "script-src"], &digest());
    allow(["connect-src", "connect-src"], "'self'");
    let all = all
        .iter()
        .map(|(name, sources)| format!("{name} {sources}"));
    let all: Vec<_> = all.map(|rule| rule.trim_end().to_owned()).collect();
    all.join("; ")
}

/// The source a policy names this script by.
fn digest() -> String {
    let hex = crate::sha256::digest(SCRIPT.as_bytes());
    let byte = |at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap_or_default();
    let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(byte).collect();
    format!("'sha256-{}'", crate::sockets::base64(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(policy: &str, kind: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Security-Policy: {policy}\r\nContent-Type: {kind}\r\nContent-Length: 5\r\n\r\n<p>é"
        )
    }

    #[test]
    fn a_page_carries_the_script_and_the_right_length() {
        let sent = with_script(reply("default-src 'none'", "text/html; charset=utf-8").as_bytes());
        let sent = String::from_utf8(sent.unwrap()).unwrap();
        let (head, body) = sent.split_once("\r\n\r\n").unwrap();
        assert!(head.contains(&format!("Content-Length: {}", body.len())));
        assert!(body.starts_with("<p>é<script>") && body.ends_with("</script>"));
        assert!(!SCRIPT.contains("</"));
    }

    #[test]
    fn nothing_else_changes() {
        let page = reply("default-src 'none'", "text/html");
        for reply in [
            reply("default-src 'none'", "application/json"),
            page.replace("Length: 5", "Length: 9"),
            "HTTP/1.1 200 OK".into(),
        ] {
            assert!(with_script(reply.as_bytes()).is_none(), "{reply}");
        }
    }

    #[test]
    fn a_policy_grows_by_one_digest_and_its_own_address() {
        let sha = digest();
        for (given, script, connect) in [
            (
                "default-src 'none'",
                format!("script-src {sha}"),
                "connect-src 'self'",
            ),
            (
                "default-src 'self'",
                format!("script-src 'self' {sha}"),
                "default-src 'self'",
            ),
            (
                "script-src 'none'; connect-src https://a.example",
                format!("script-src {sha}"),
                "connect-src https://a.example 'self'",
            ),
            (
                "script-src-elem 'self'; script-src 'none'",
                format!("script-src-elem 'self' {sha}"),
                "script-src 'none'",
            ),
            // A digest beside it would turn it off.
            (
                "script-src 'unsafe-inline'",
                "script-src 'unsafe-inline'".into(),
                "script-src",
            ),
            ("img-src 'self'", "img-src 'self'".into(), "img-src"),
        ] {
            let all = policy(given);
            let rules: Vec<_> = all.split("; ").collect();
            assert!(rules.contains(&script.as_str()), "{all}");
            assert!(rules.iter().any(|rule| rule.starts_with(connect)), "{all}");
        }
        assert_eq!(policy("img-src 'self'"), "img-src 'self'");
    }
}
