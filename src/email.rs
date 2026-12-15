// ASCII subset of the pinned KScript EmailAddress contract.
pub const FIELDS: [&str; 2] = ["local", "domain"];

pub struct Email {
    local: String,
    domain: String,
}
impl Email {
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        let email = text.trim();
        if !email.is_ascii() {
            return Err("KS_EMAIL_UNICODE_UNSUPPORTED");
        }
        let (local, domain) = email.split_once('@').ok_or("KS_EMAIL")?;
        if email.len() > 254
            || local.is_empty()
            || local.len() > 64
            || local.starts_with('.')
            || local.ends_with('.')
            || local.contains("..")
            || !local
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~.".contains(c))
        {
            return Err("KS_EMAIL");
        }
        let domain = domain.to_ascii_lowercase();
        let (_, top) = domain.rsplit_once('.').ok_or("KS_EMAIL")?;
        for label in domain.split('.') {
            if label.starts_with("xn--") {
                return Err("KS_EMAIL_UNICODE_UNSUPPORTED");
            }
            if label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            {
                return Err("KS_EMAIL");
            }
        }
        if top.len() < 2 || !top.bytes().all(|c| c.is_ascii_alphabetic()) {
            return Err("KS_EMAIL");
        }
        Ok(Self {
            local: local.into(),
            domain,
        })
    }
    pub fn field(&self, field: &str) -> Option<&str> {
        match field {
            "local" => Some(&self.local),
            "domain" => Some(&self.domain),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::frontend::{complete, email_program};
    #[test]
    fn preserve_case_and_normalize_domain() {
        let source = include_str!("../examples/email.kscript");
        for (field, want) in [("local", "Joan.Smith"), ("domain", "example.com")] {
            let input = source.replace("domain", field);
            let prog = email_program(&input).unwrap().unwrap();
            assert_eq!(prog.output(), want);
            let canonical = input.trim_end().replace("\r\n", "\n");
            assert_eq!(prog.format(), canonical);
            let windows = canonical.replace('\n', "\r\n");
            let crlf = email_program(&windows).unwrap().unwrap();
            assert_eq!(crlf.format(), canonical);
            assert_eq!(crlf.output(), want);
            assert_eq!(crlf.explain()["start"], windows.rfind(field).unwrap());
            assert_eq!(
                email_program(&prog.format()).unwrap().unwrap().output(),
                want
            );
        }
    }
    #[test]
    fn field_completion() {
        let source = include_str!("../examples/email.kscript");
        let pos = source.rfind("domain").unwrap();
        let result = complete(source, pos + 1).unwrap();
        assert_eq!(result["items"], serde_json::json!(["domain"]));
        assert_eq!(result["start"], pos);
        assert_eq!(result["end"], pos + 6);
        assert!(complete(source, source.find("Joan").unwrap()).is_none());
    }
    #[test]
    fn reject_bad_email_at_literal() {
        for address in [
            "bad",
            "a@@b.com",
            "a..b@c.net",
            "a@-b.com",
            "a@b.3",
            "a@b",
            "a@b..com",
        ] {
            let src = format!("let x: email = \"{address}\" echo x.local");
            let e = email_program(&src).err().unwrap();
            assert_eq!(e["code"], "KS_EMAIL");
            assert_eq!(e["start"], 15);
            assert_eq!(e["end"], 17 + address.len());
        }
    }
}
