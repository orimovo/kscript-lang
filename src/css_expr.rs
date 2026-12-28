//! The expression of a `{$...}` slot: arithmetic on numbers with units, a
//! comparison and `a ? b : c`. It only makes text, which the stylesheet then
//! checks like any other value for the place where it goes.

const DEPTH_LIMIT: usize = 16;
const LENGTH_LIMIT: usize = 256;

#[derive(Debug, PartialEq)]
enum Token<'a> {
    Name(&'a str),
    Word(&'a str),
    Sign(&'a str),
}

/// Why an expression is refused.
pub enum Fault {
    Form,
    Missing(String),
    Message(&'static str),
}

fn path(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.')
}

fn tokens(text: &str) -> Result<Vec<Token<'_>>, Fault> {
    let s = text.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        let run = |from: usize, keep: fn(u8) -> bool| {
            from + s[from..].iter().take_while(|&&c| keep(c)).count()
        };
        let end = match c {
            b' ' => i + 1,
            b'$' => {
                let end = run(i + 1, path);
                let name = &text[i + 1..end];
                if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                    || name.ends_with('.')
                {
                    return Err(Fault::Form);
                }
                found.push(Token::Name(name));
                end
            }
            b'"' | b'\'' => {
                let end = run(i + 1, |c| {
                    c.is_ascii_alphanumeric() || matches!(c, b' ' | b'-')
                });
                if s.get(end) != Some(&c) {
                    return Err(Fault::Form);
                }
                found.push(Token::Word(&text[i..=end]));
                end + 1
            }
            b'(' | b')' | b'?' | b':' | b'*' | b'/' => {
                found.push(Token::Sign(&text[i..=i]));
                i + 1
            }
            b'=' | b'!' if s.get(i + 1) == Some(&b'=') => {
                found.push(Token::Sign(&text[i..i + 2]));
                i + 2
            }
            // A sign stands alone; before a digit or a letter it is part of a word.
            b'+' | b'-' if s.get(i + 1).is_none_or(|&c| c == b' ') => {
                found.push(Token::Sign(&text[i..=i]));
                i + 1
            }
            c if c.is_ascii_alphanumeric() || matches!(c, b'#' | b'.' | b'-' | b'+' | b'_') => {
                let end = run(i + 1, |c| path(c) || c == b'%');
                found.push(Token::Word(&text[i..end]));
                end
            }
            _ => return Err(Fault::Form),
        };
        i = end;
    }
    Ok(found)
}

/// A number and its unit.
fn measure(value: &str) -> Option<(f64, &str)> {
    let digits = value
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(value.len());
    let (number, unit) = value.split_at(digits);
    let known = unit == "%" || unit.bytes().all(|c| c.is_ascii_alphabetic());
    let number: f64 = number.parse().ok()?;
    (known && number.is_finite()).then_some((number, unit))
}

fn written(number: f64, unit: &str) -> Result<String, Fault> {
    if !number.is_finite() || number.abs() > 1e12 {
        return Err(Fault::Message("The result is too large"));
    }
    let text = format!("{number:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    let text = if text == "-0" { "0" } else { text };
    Ok(format!("{text}{unit}"))
}

fn arithmetic(left: &str, sign: &str, right: &str) -> Result<String, Fault> {
    let (Some((a, first)), Some((b, second))) = (measure(left), measure(right)) else {
        return Err(Fault::Message("Only numbers can be calculated with"));
    };
    let unit = match sign {
        "+" | "-" if first == second => first,
        "*" if first.is_empty() => second,
        "*" if second.is_empty() => first,
        "/" if b == 0.0 => return Err(Fault::Message("A number cannot be divided by zero")),
        "/" if first == second => "",
        "/" if second.is_empty() => first,
        _ => return Err(Fault::Message("These units cannot be calculated with")),
    };
    let number = match sign {
        "+" => a + b,
        "-" => a - b,
        "*" => a * b,
        _ => a / b,
    };
    written(number, unit)
}

struct Reader<'a, 'b> {
    tokens: Vec<Token<'a>>,
    at: usize,
    value: &'b dyn Fn(&str) -> Option<String>,
}

impl Reader<'_, '_> {
    fn sign(&mut self, wanted: &[&'static str]) -> Option<&'static str> {
        let Some(Token::Sign(found)) = self.tokens.get(self.at) else {
            return None;
        };
        let sign = wanted.iter().find(|sign| *sign == found).copied()?;
        self.at += 1;
        Some(sign)
    }

    /// Both arms are read; only the chosen one needs its values.
    fn choice(&mut self, depth: usize, live: bool) -> Result<String, Fault> {
        if depth > DEPTH_LIMIT {
            return Err(Fault::Message("The expression is nested too deeply"));
        }
        let condition = self.compared(depth, live)?;
        if self.sign(&["?"]).is_none() {
            return Ok(condition);
        }
        let yes = match condition.as_str() {
            "true" => true,
            "false" => false,
            _ if !live => false,
            _ => return Err(Fault::Message("A condition is true or false")),
        };
        let first = self.choice(depth + 1, live && yes)?;
        if self.sign(&[":"]).is_none() {
            return Err(Fault::Form);
        }
        let second = self.choice(depth + 1, live && !yes)?;
        Ok(if yes { first } else { second })
    }

    fn compared(&mut self, depth: usize, live: bool) -> Result<String, Fault> {
        let left = self.sum(depth, live)?;
        let Some(sign) = self.sign(&["==", "!="]) else {
            return Ok(left);
        };
        let right = self.sum(depth, live)?;
        Ok(((left == right) == (sign == "==")).to_string())
    }

    fn sum(&mut self, depth: usize, live: bool) -> Result<String, Fault> {
        let mut left = self.product(depth, live)?;
        while let Some(sign) = self.sign(&["+", "-"]) {
            let right = self.product(depth, live)?;
            if live {
                left = arithmetic(&left, sign, &right)?;
            }
        }
        Ok(left)
    }

    fn product(&mut self, depth: usize, live: bool) -> Result<String, Fault> {
        let mut left = self.atom(depth, live)?;
        while let Some(sign) = self.sign(&["*", "/"]) {
            let right = self.atom(depth, live)?;
            if live {
                left = arithmetic(&left, sign, &right)?;
            }
        }
        Ok(left)
    }

    fn atom(&mut self, depth: usize, live: bool) -> Result<String, Fault> {
        if self.sign(&["("]).is_some() {
            let inner = self.choice(depth + 1, live)?;
            return match self.sign(&[")"]) {
                Some(_) => Ok(inner),
                None => Err(Fault::Form),
            };
        }
        let found = match self.tokens.get(self.at) {
            Some(Token::Word(word)) => (*word).to_owned(),
            Some(Token::Name(name)) => match (self.value)(name) {
                Some(value) => value,
                None if !live => String::new(),
                None => return Err(Fault::Missing((*name).to_owned())),
            },
            _ => return Err(Fault::Form),
        };
        self.at += 1;
        Ok(found)
    }
}

/// Whether the text has the form of an expression. Nothing is calculated.
pub fn parses(text: &str) -> Result<(), Fault> {
    let mut reader = Reader {
        tokens: tokens(text)?,
        at: 0,
        value: &|_| None,
    };
    reader.choice(0, false)?;
    match reader.at == reader.tokens.len() {
        true => Ok(()),
        false => Err(Fault::Form),
    }
}

/// The text of `$...` between the braces of a slot. `value` gives a name of
/// `--var`.
pub fn evaluate(text: &str, value: &dyn Fn(&str) -> Option<String>) -> Result<String, Fault> {
    if text.len() > LENGTH_LIMIT {
        return Err(Fault::Message("The expression is too long"));
    }
    let mut reader = Reader {
        tokens: tokens(text)?,
        at: 0,
        value,
    };
    let found = reader.choice(0, true)?;
    match reader.at == reader.tokens.len() {
        true => Ok(found),
        false => Err(Fault::Form),
    }
}
