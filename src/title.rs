//! `text->title()`: a capital at the start of each word, the rest small.

/// Marks that stand on the letter before them, in the scripts with capitals.
/// Each pair is a first and a last character.
const MARKS: [(char, char); 8] = [
    ('\u{300}', '\u{36f}'),
    ('\u{483}', '\u{489}'),
    ('\u{1ab0}', '\u{1aff}'),
    ('\u{1dc0}', '\u{1dff}'),
    ('\u{20d0}', '\u{20ff}'),
    ('\u{2cef}', '\u{2cf1}'),
    ('\u{fe20}', '\u{fe2f}'),
    ('\u{1e944}', '\u{1e94a}'),
];

fn inside(c: char) -> bool {
    c.is_alphanumeric()
        || MARKS
            .iter()
            .any(|&(first, last)| (first..=last).contains(&c))
}

pub fn title(text: &str) -> String {
    let small = text.to_lowercase();
    let mut out = String::with_capacity(small.len());
    let mut word = false;
    let mut rest = small.chars();
    while let Some(c) = rest.next() {
        let was = word;
        word = inside(c)
            || was
                && matches!(c, '\'' | '’')
                && rest.clone().next().is_some_and(char::is_alphanumeric);
        out.push(if word && !was { capital(c) } else { c });
    }
    out
}

/// One character for one: `ß` has no single capital and stays.
fn capital(c: char) -> char {
    match c {
        // Two letters in one character, of which only the first is a capital.
        'ǆ' => 'ǅ',
        'ǉ' => 'ǈ',
        'ǌ' => 'ǋ',
        'ǳ' => 'ǲ',
        // Georgian has capitals for whole words only.
        '\u{10d0}'..='\u{10ff}' => c,
        _ => {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(one), None) => one,
                _ => c,
            }
        }
    }
}
