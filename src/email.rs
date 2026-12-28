// The pinned KScript EmailAddress contract: an ASCII local part, and a domain
// that may be written in any language. It is kept in its `xn--` form, so two
// domains that look alike never print alike.

pub struct Email {
    local: String,
    domain: String,
}
impl Email {
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        let email = text.trim();
        let (local, domain) = email.split_once('@').ok_or("KS_EMAIL")?;
        if !local.is_ascii() {
            return Err("KS_EMAIL_UNICODE_UNSUPPORTED");
        }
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
        let domain = ascii_domain(domain)?;
        if local.len() + domain.len() + 1 > 254 {
            return Err("KS_EMAIL");
        }
        let (_, top) = domain.rsplit_once('.').ok_or("KS_EMAIL")?;
        for label in domain.split('.') {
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
        let letters = top.bytes().all(|c| c.is_ascii_alphabetic());
        if top.len() < 2 || !(letters || top.starts_with("xn--")) {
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

/// The domain in lower case, each label that is not ASCII as `xn--` and its
/// Punycode. A label of letters from two alphabets that look alike is refused,
/// as are letters that only look like the usual ones.
fn ascii_domain(domain: &str) -> Result<String, &'static str> {
    if domain.is_ascii() {
        return Ok(domain.to_ascii_lowercase());
    }
    let mut out = String::new();
    for (i, label) in domain.to_lowercase().split('.').enumerate() {
        if i > 0 {
            out.push('.');
        }
        if label.is_ascii() {
            out.push_str(label);
            continue;
        }
        let mut alphabets = 0_u8;
        for c in label.chars() {
            alphabets |= match c {
                'a'..='z' | '\u{c0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}' => 1,
                '\u{370}'..='\u{3ff}' | '\u{1f00}'..='\u{1fff}' => 2,
                '\u{400}'..='\u{52f}' => 4,
                _ => 0,
            };
            // Signs, full width, mathematical and other stand-ins for letters.
            let stand_in = matches!(c, '\u{2000}'..='\u{2bff}' | '\u{ff00}'..='\u{ffef}' | '\u{1d400}'..='\u{1d7ff}');
            if stand_in || !(c.is_alphanumeric() || c == '-') {
                return Err("KS_EMAIL");
            }
        }
        // More than one bit is more than one alphabet.
        if alphabets.count_ones() > 1 || label.len() > 252 {
            return Err("KS_EMAIL");
        }
        out.push_str("xn--");
        punycode(label, &mut out)?;
    }
    Ok(out)
}

/// RFC 3492.
fn punycode(label: &str, out: &mut String) -> Result<(), &'static str> {
    const DIGITS: &[u8; 36] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let code: Vec<u32> = label.chars().map(u32::from).collect();
    let basic = code.iter().filter(|&&c| c < 128).count();
    out.extend(label.chars().filter(char::is_ascii));
    if basic > 0 {
        out.push('-');
    }
    let (mut next, mut delta, mut bias, mut done) = (128_u32, 0_u32, 72_u32, basic);
    while done < code.len() {
        let lowest = code.iter().copied().filter(|&c| c >= next).min();
        let lowest = lowest.ok_or("KS_EMAIL")?;
        delta = (lowest - next)
            .checked_mul(done as u32 + 1)
            .and_then(|add| delta.checked_add(add))
            .ok_or("KS_EMAIL")?;
        next = lowest;
        for &c in &code {
            if c < next {
                delta = delta.checked_add(1).ok_or("KS_EMAIL")?;
            }
            if c != next {
                continue;
            }
            let (mut rest, mut k) = (delta, 36_u32);
            loop {
                let least = k.saturating_sub(bias).clamp(1, 26);
                if rest < least {
                    break;
                }
                let digit = least + (rest - least) % (36 - least);
                out.push(DIGITS[digit as usize] as char);
                rest = (rest - least) / (36 - least);
                k += 36;
            }
            out.push(DIGITS[rest as usize] as char);
            let mut scaled = delta / if done == basic { 700 } else { 2 };
            scaled += scaled / (done as u32 + 1);
            let mut steps = 0;
            while scaled > (35 * 26) / 2 {
                scaled /= 35;
                steps += 36;
            }
            bias = steps + 36 * scaled / (scaled + 38);
            delta = 0;
            done += 1;
        }
        delta += 1;
        next += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Email;

    fn domain(email: &str) -> Result<String, &'static str> {
        Email::parse(email).map(|e| e.domain)
    }

    #[test]
    fn a_domain_in_any_language_is_kept_in_its_ascii_form() {
        for (written, kept) in [
            ("a@b\u{fc}cher.example", "xn--bcher-kva.example"),
            ("a@M\u{fc}nchen.DE", "xn--mnchen-3ya.de"),
            (
                "a@\u{43f}\u{440}\u{438}\u{43c}\u{435}\u{440}.\u{440}\u{444}",
                "xn--e1afmkfd.xn--p1ai",
            ),
            ("a@xn--bcher-kva.example", "xn--bcher-kva.example"),
            ("a@\u{65e5}\u{672c}.jp", "xn--wgv71a.jp"),
        ] {
            assert_eq!(domain(written).as_deref(), Ok(kept), "{written}");
        }
        // Cyrillic a among Latin letters, a full width letter and a sign.
        for written in [
            "a@p\u{430}ypal.com",
            "a@\u{ff41}pple.com",
            "a@b\u{2014}c.com",
            "a@e\u{301}.com",
        ] {
            assert_eq!(domain(written), Err("KS_EMAIL"), "{written}");
        }
        assert_eq!(
            domain("\u{fc}@example.com"),
            Err("KS_EMAIL_UNICODE_UNSUPPORTED")
        );
    }
}
