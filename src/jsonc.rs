//! kscript.json may hold `//` and `/* */` comments and a comma after the last
//! entry. Each becomes a space, so that every place in the text stays.

pub(crate) fn plain(text: String) -> String {
    let mut bytes = text.into_bytes();
    let mut at = 0;
    // Where the last comma is that only space and comments follow.
    let mut comma = None;
    let mut before = 0;
    while at < bytes.len() {
        match (bytes[at], bytes.get(at + 1)) {
            (b'"', _) => {
                at += 1;
                while at < bytes.len() && bytes[at] != b'"' {
                    at += 1 + usize::from(bytes[at] == b'\\');
                }
                (before, comma) = (b'"', None);
            }
            (b'/', Some(b'/')) => {
                while at < bytes.len() && bytes[at] != b'\n' {
                    bytes[at] = b' ';
                    at += 1;
                }
                continue;
            }
            (b'/', Some(b'*')) => {
                let closed = bytes[at + 2..].windows(2).position(|w| w == b"*/");
                // One that never ends is left, for the JSON reader to refuse.
                if let Some(length) = closed {
                    for byte in &mut bytes[at..at + length + 4] {
                        if *byte != b'\n' {
                            *byte = b' ';
                        }
                    }
                    at += length + 4;
                    continue;
                }
                // Looking for its end from every later place took very long.
                break;
            }
            (b',', _) => {
                // `[,]` and `,,` stay wrong.
                comma = (!matches!(before, b'[' | b'{' | b',')).then_some(at);
                before = b',';
            }
            (byte @ (b'}' | b']'), _) => {
                if let Some(comma) = comma.take() {
                    bytes[comma] = b' ';
                }
                before = byte;
            }
            (byte, _) if !byte.is_ascii_whitespace() => (before, comma) = (byte, None),
            _ => {}
        }
        at += 1;
    }
    String::from_utf8(bytes).unwrap_or_default()
}

/// Whether writing over this text would lose a comment or a comma of its own.
pub(crate) fn commented(text: &str) -> bool {
    plain(text.to_owned()) != text
}

#[cfg(test)]
mod tests {
    #[test]
    fn comments_and_last_commas_become_space() {
        let plain = |text: &str| super::plain(text.to_owned());
        let text = "{ // é\n  \"a\": [1, /* two\n */ ],\n  \"b\": \"//x, ]\",\n}";
        let value: serde_json::Value = serde_json::from_str(&plain(text)).unwrap();
        assert_eq!(value, serde_json::json!({"a":[1],"b":"//x, ]"}));
        assert_eq!(plain(text).lines().count(), text.lines().count());
        assert!(super::commented(text) && !super::commented("{\"a\": \"/*\"}"));
        for wrong in ["[,]", "{,}", "[1,,]", "{\"a\":1 /* "] {
            assert!(serde_json::from_str::<serde_json::Value>(&plain(wrong)).is_err());
        }
    }
}
