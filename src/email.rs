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
