use serde_json::{Value, json};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Path,
    Bool,
    Text,
}
struct Param {
    name: &'static str,
    kind: Kind,
    required: bool,
    group: Option<&'static str>,
}
impl Param {
    const fn flag(name: &'static str) -> Self {
        Self {
            name,
            kind: Kind::Bool,
            required: false,
            group: None,
        }
    }
}
struct Signature {
    name: &'static str,
    params: &'static [Param],
    effects: &'static [&'static str],
}
const CALLS: &[Signature] = &[
    Signature {
        name: "folder->copy",
        effects: &["read:folder", "write:destination"],
        params: &[
            Param {
                name: "to",
                kind: Kind::Path,
                required: true,
                group: None,
            },
            Param::flag("recursive"),
            Param::flag("overwrite"),
        ],
    },
    Signature {
        name: "change",
        effects: &[],
        params: &[
            Param {
                name: "add",
                kind: Kind::Text,
                required: true,
                group: Some("operation"),
            },
            Param {
                name: "remove",
                kind: Kind::Text,
                required: true,
                group: Some("operation"),
            },
            Param::flag("notify"),
        ],
    },
];

pub fn catalog() -> Value {
    let calls:Vec<_>=CALLS.iter().map(|s| {
        let params:Vec<_>=s.params.iter().map(|p| json!({
            "name":p.name, "type":match p.kind {Kind::Path=>"filePath",Kind::Bool=>"bool",Kind::Text=>"string"},
            "required":p.required && p.group.is_none(), "oneOf":p.group, "groupRequired":p.group.is_some() && p.required
        })).collect();
        json!({"name":s.name,"parameters":params,"effects":s.effects})
    }).collect();
    json!({"schemaVersion":1,"dialect":"call-prototype","calls":calls,"nativeTypes":[{"name":"email","fields":crate::email::FIELDS,"subset":"ASCII"}]})
}

#[derive(Debug)]
struct Token<'a> {
    text: &'a str,
    span: Range<usize>,
}
fn error(code: &str, token: &Token, message: &str) -> Value {
    json!({"code":code,"message":message,"start":token.span.start,"end":token.span.end})
}
fn lex(source: &str) -> Result<Vec<Token<'_>>, Value> {
    let mut result = vec![];
    let mut chars = source.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            while chars
                .next_if(|(_, x)| x.is_ascii_alphanumeric() || *x == '_')
                .is_some()
            {}
        } else if c == '-' {
            chars.next_if(|(_, x)| *x == '>');
        } else if c == '"' {
            let mut closed = false;
            while let Some((_, x)) = chars.next() {
                if x == '"' {
                    closed = true;
                    break;
                }
                if x == '\\' {
                    chars.next();
                }
            }
            if !closed {
                return Err(
                    json!({"code":"KS_STRING","message":"Unclosed string","start":start,"end":source.len()}),
                );
            }
        }
        let end = chars.peek().map_or(source.len(), |(pos, _)| *pos);
        result.push(Token {
            text: &source[start..end],
            span: start..end,
        });
    }
    result.push(Token {
        text: "",
        span: source.len()..source.len(),
    });
    Ok(result)
}

struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    i: usize,
}
impl<'a> Parser<'a> {
    fn current(&self) -> &Token<'a> {
        &self.tokens[self.i]
    }
    fn eat(&mut self, text: &str) -> bool {
        if self.current().text == text {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, text: &str) -> Result<(), Value> {
        if self.eat(text) {
            Ok(())
        } else {
            Err(error(
                "KS_EXPECTED",
                self.current(),
                &format!("Expected {text}"),
            ))
        }
    }
    fn signature(&mut self) -> Result<&'static Signature, Value> {
        let mut name = self.current().text.to_string();
        if !name.is_empty() {
            self.i += 1;
        }
        if self.eat("->") {
            name.push_str("->");
            name.push_str(self.current().text);
            if !self.current().text.is_empty() {
                self.i += 1;
            }
        }
        let sig = CALLS
            .iter()
            .find(|s| s.name == name)
            .ok_or_else(|| error("KS_CALL", &self.tokens[0], "Unknown call"))?;
        self.expect("(")?;
        Ok(sig)
    }
}

struct Arg {
    param: &'static Param,
    span: Range<usize>,
    value: String,
}
impl Arg {
    fn excludes(&self, other: &Param) -> bool {
        self.param.name == other.name || (other.group.is_some() && self.param.group == other.group)
    }
}
pub struct Call {
    sig: &'static Signature,
    args: Vec<Arg>,
}
impl Call {
    pub fn format(&self) -> String {
        let args: Vec<_> = self
            .args
            .iter()
            .map(|a| match a.value.as_str() {
                "true" => a.param.name.to_owned(),
                "false" => format!("not {}", a.param.name),
                _ => format!("{}: {}", a.param.name, a.value),
            })
            .collect();
        format!("{}({})", self.sig.name, args.join(", "))
    }
    pub fn explain(&self) -> Value {
        let args:Vec<_>=self.args.iter().map(|a|json!({"name":a.param.name,"source":a.value,"start":a.span.start,"end":a.span.end})).collect();
        json!({"call":self.sig.name,"arguments":args,"effects":self.sig.effects,"formatted":self.format()})
    }
    fn argument(&mut self, p: &mut Parser) -> Result<(), Value> {
        let negated = p.eat("not");
        let label = p.current();
        let param = self
            .sig
            .params
            .iter()
            .find(|x| x.name == label.text)
            .ok_or_else(|| error("KS_LABEL", label, "Expected a declared argument label"))?;
        if let Some(old) = self.args.iter().find(|a| a.excludes(param)) {
            let code = if old.param.name == param.name {
                "KS_DUPLICATE"
            } else {
                "KS_GROUP_CONFLICT"
            };
            let mut e = error(code, label, "Conflicting arguments");
            e["related"] = json!({"start":old.span.start,"end":old.span.end});
            return Err(e);
        }
        let span = label.span.clone();
        p.i += 1;
        let value = if !negated && p.eat(":") {
            let token = p.current();
            let text = token.text;
            let valid = match param.kind {
                Kind::Bool => matches!(text, "true" | "false"),
                Kind::Path => {
                    text == "destination"
                        || serde_json::from_str::<String>(text)
                            .is_ok_and(|s| !s.is_empty() && !s.contains('\0'))
                }
                Kind::Text => serde_json::from_str::<String>(text).is_ok(),
            };
            if !valid {
                return Err(error(
                    "KS_TYPE",
                    token,
                    "Invalid argument value for this parameter",
                ));
            }
            p.i += 1;
            text.to_owned()
        } else if param.kind == Kind::Bool {
            (!negated).to_string()
        } else {
            return Err(error(
                "KS_VALUE",
                p.current(),
                "This argument needs a value",
            ));
        };
        self.args.push(Arg { param, span, value });
        Ok(())
    }
}

pub fn parse(source: &str) -> Result<Call, Value> {
    let mut p = Parser {
        tokens: lex(source)?,
        i: 0,
    };
    let mut call = Call {
        sig: p.signature()?,
        args: vec![],
    };
    if p.current().text != ")" {
        loop {
            call.argument(&mut p)?;
            if !p.eat(",") {
                break;
            }
        }
    }
    let end = p.current();
    if end.text == ")" {
        for param in call.sig.params {
            if param.required && !call.args.iter().any(|a| a.excludes(param)) {
                let what = param.group.unwrap_or(param.name);
                return Err(error("KS_MISSING", end, &format!("Missing {what}")));
            }
        }
    }
    p.expect(")")?;
    if !p.current().text.is_empty() {
        return Err(error(
            "KS_TRAILING",
            p.current(),
            "Unexpected trailing input",
        ));
    }
    Ok(call)
}

pub struct EmailProgram {
    name: String,
    field: String,
    address: crate::email::Email,
    literal: String,
    span: Range<usize>,
}
impl EmailProgram {
    pub fn output(&self) -> &str {
        self.address
            .field(&self.field)
            .expect("field checked during binding")
    }
    pub fn format(&self) -> String {
        format!(
            "let {}: email = {}\necho {}.{}",
            self.name, self.literal, self.name, self.field
        )
    }
    pub fn explain(&self) -> Value {
        json!({"type":"email","field":self.field,"resultType":"string","start":self.span.start,"end":self.span.end,"effects":[]})
    }
}

fn declaration(p: &mut Parser) -> Result<(String, crate::email::Email, String), Value> {
    p.expect("let")?;
    let name = p.current().text.to_string();
    if !name.starts_with(|c: char| c.is_ascii_lowercase())
        || matches!(name.as_str(), "let" | "echo" | "not" | "true" | "false")
    {
        return Err(error("KS_NAME", p.current(), "Expected a binding name"));
    }
    p.i += 1;
    p.expect(":")?;
    p.expect("email")?;
    p.expect("=")?;
    let value = p.current();
    let raw = serde_json::from_str::<String>(value.text)
        .map_err(|_| error("KS_TYPE", value, "Expected a quoted email value"))?;
    let address = crate::email::Email::parse(&raw).map_err(|code| {
        error(
            code,
            value,
            if code == "KS_EMAIL" {
                "Invalid email address"
            } else {
                "Internationalised email is not supported in this prototype"
            },
        )
    })?;
    let literal = value.text.to_owned();
    p.i += 1;
    p.expect("echo")?;
    p.expect(&name)?;
    p.expect(".")?;
    Ok((name, address, literal))
}

pub fn email_program(source: &str) -> Result<Option<EmailProgram>, Value> {
    if !source.trim_start().starts_with("let") {
        return Ok(None);
    }
    let mut p = Parser {
        tokens: lex(source)?,
        i: 0,
    };
    let (name, address, literal) = declaration(&mut p)?;
    let field = p.current();
    if address.field(field.text).is_none() {
        return Err(error("KS_FIELD", field, "Expected an email property"));
    }
    if !p.tokens[p.i + 1].text.is_empty() {
        return Err(error(
            "KS_TRAILING",
            &p.tokens[p.i + 1],
            "Unexpected trailing input",
        ));
    }
    Ok(Some(EmailProgram {
        name,
        address,
        literal,
        field: field.text.into(),
        span: field.span.clone(),
    }))
}

// Complete a property or argument label. Never guess inside a value or invalid expression.
pub fn complete(source: &str, caret: usize) -> Option<Value> {
    let prefix = source.get(..caret)?;
    let mut p = Parser {
        tokens: lex(prefix).ok()?,
        i: 0,
    };
    if p.current().text == "let" {
        declaration(&mut p).ok()?;
        let field = p.current();
        if p.i + 2 < p.tokens.len() || field.span.end != caret {
            return None;
        }
        let end = caret
            + source[caret..]
                .bytes()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
                .count();
        let items: Vec<_> = crate::email::FIELDS
            .into_iter()
            .filter(|f| f.starts_with(field.text))
            .collect();
        return Some(json!({"start":field.span.start,"end":end,"items":items}));
    }
    let mut call = Call {
        sig: p.signature().ok()?,
        args: vec![],
    };
    while p.tokens[p.i..].iter().any(|t| t.text == ",") {
        call.argument(&mut p).ok()?;
        p.expect(",").ok()?;
    }
    let negated = p.eat("not");
    let label = p.current();
    if p.i + 2 < p.tokens.len() || label.span.end != caret {
        return None;
    }
    let end = caret
        + source[caret..]
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
            .count();
    let items: Vec<_> = call
        .sig
        .params
        .iter()
        .filter(|x| {
            (!negated || x.kind == Kind::Bool)
                && x.name.starts_with(label.text)
                && !call.args.iter().any(|a| a.excludes(x))
        })
        .map(|x| {
            if x.kind == Kind::Bool || source[end..].trim_start().starts_with(':') {
                x.name.to_owned()
            } else {
                format!("{}: ", x.name)
            }
        })
        .collect();
    Some(json!({"start":label.span.start,"end":end,"items":items}))
}

impl Call {
    pub fn lower(&self) -> Result<crate::backend::Copy, Value> {
        let value = |name| {
            self.args
                .iter()
                .find(|a| a.param.name == name)
                .map(|a| a.value.as_str())
        };
        if self.sig.name != "folder->copy"
            || value("to") != Some("destination")
            || value("overwrite") == Some("true")
        {
            return Err(
                json!({"code":"KS_UNSUPPORTED","message":"Only copy to the destination grant without overwrite is executable"}),
            );
        }
        Ok(crate::backend::Copy {
            recursive: value("recursive") == Some("true"),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for (input, want) in [
            (
                "folder -> copy ( to : destination ,recursive:true, overwrite:false )",
                "folder->copy(to: destination, recursive, not overwrite)",
            ),
            (
                r#"folder->copy(to:"/d,ir")"#,
                r#"folder->copy(to: "/d,ir")"#,
            ),
            (
                r#"change(remove:"a",not notify)"#,
                r#"change(remove: "a", not notify)"#,
            ),
        ] {
            let output = parse(input).unwrap().format();
            assert_eq!(output, want);
            assert_eq!(parse(&output).unwrap().format(), output);
        }
    }
    #[test]
    fn conflicts_show_both_locations() {
        let source = r#"change(add: "é", remove: "b")"#;
        let e = parse(source).err().unwrap();
        assert_eq!(e["code"], "KS_GROUP_CONFLICT");
        assert_eq!(e["start"], source.find("remove").unwrap());
        assert_eq!(e["end"], source.find("remove").unwrap() + 6);
        assert_eq!(e["related"]["start"], 7);
    }
    #[test]
    fn reject_invalid_calls() {
        for (source, code) in [
            ("change()", "KS_MISSING"),
            ("folder->copy(recursive)", "KS_MISSING"),
            (
                "folder->copy(to: destination, recursive, not recursive)",
                "KS_DUPLICATE",
            ),
            ("folder->copy(to: true)", "KS_TYPE"),
            ("folder->copy(to: /dir)", "KS_TYPE"),
            ("folder->copy(unknown)", "KS_LABEL"),
            ("folder->copy(to: \"", "KS_STRING"),
            ("folder->copy(to: destination) junk", "KS_TRAILING"),
        ] {
            assert_eq!(parse(source).err().unwrap()["code"], code, "{source}")
        }
    }
    #[test]
    fn suggestions() {
        let src = "folder->copy(to: destination, recurs)";
        let at = src.find("recurs").unwrap();
        assert_eq!(
            complete(src, at + 2).unwrap(),
            json!({"start":at,"end":at+6,"items":["recursive"]})
        );
        for (src, items) in [
            ("change(", json!(["add: ", "remove: ", "notify"])),
            ("change(add: \"plan\", ", json!(["notify"])),
            ("folder->copy(not ", json!(["recursive", "overwrite"])),
            (
                "folder->copy(to: destination, recursive, ",
                json!(["overwrite"]),
            ),
        ] {
            assert_eq!(complete(src, src.len()).unwrap()["items"], items)
        }
        for src in [
            "// change(",
            "change(add: \"a, ",
            "change(add: ",
            "change(add: \"a\")",
        ] {
            assert!(complete(src, src.len()).is_none_or(|v| v["items"] == json!([])));
        }
    }
    #[test]
    fn every_partial_input_is_safe() {
        for source in [
            include_str!("../examples/copy.kscript"),
            r#"change(add: "é", not notify)"#,
        ] {
            for offset in 0..=source.len() {
                let _ = complete(source, offset);
                if let Some(prefix) = source.get(..offset) {
                    let _ = parse(prefix);
                }
            }
        }
    }
}
