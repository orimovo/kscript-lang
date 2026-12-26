//! Which tests a run takes: the marks above a test and what `--filter` means.

/// What the source says of one test function.
#[derive(Default)]
pub(super) struct Mark {
    pub name: String,
    /// The `///` lines above it, its sentence in a report.
    pub about: Option<String>,
    pub only: bool,
    /// The function that gives the rows of an `@cases` test.
    pub cases: Option<String>,
}

pub(super) fn is_test(name: &str) -> bool {
    name.strip_prefix("test")
        .is_some_and(|s| s.starts_with(char::is_uppercase) || s.starts_with('_'))
}

/// The marks of the test functions of a file. A file that does not parse has
/// none: running it says why.
pub(super) fn marks(source: &str) -> Vec<Mark> {
    crate::doc::index(source)
        .into_iter()
        .filter(|entry| entry.kind == "fn" && is_test(&entry.name))
        .map(|entry| {
            // Only `///` is a sentence. A plain `//` is a note to the reader.
            let about: Vec<&str> = entry
                .lines
                .iter()
                .filter(|(at, _)| source.get(..*at).is_some_and(|s| s.ends_with("///")))
                .map(|(_, text)| text.trim())
                .filter(|text| !text.is_empty())
                .collect();
            let attr = |name: &str| entry.attrs.iter().find(|a| a.name == name);
            Mark {
                about: (!about.is_empty()).then(|| about.join(" ")),
                only: attr("only").is_some(),
                cases: attr("cases")
                    .and_then(|a| a.args.first())
                    .map(|a| a.1.clone()),
                name: entry.name,
            }
        })
        .collect()
}

/// `--filter`: the test of that name, or, when no test has it, every test with
/// the text in its name or sentence.
#[derive(Clone, Copy, Default)]
pub(super) struct Filter<'a> {
    pub text: Option<&'a str>,
    pub exact: bool,
}

impl Filter<'_> {
    /// Whether the text is the whole name of a test with these marks: a
    /// function, or one row of an `@cases` function.
    pub(super) fn names(text: &str, name: &str, cases: bool) -> bool {
        text == name
            || cases
                && text
                    .strip_prefix(name)
                    .is_some_and(|rest| rest.starts_with('[') && rest.ends_with(']'))
    }

    pub(super) fn takes(&self, name: &str, about: Option<&str>) -> bool {
        match self.text {
            None => true,
            // All rows of a named table.
            Some(text) if self.exact => {
                name == text
                    || name
                        .strip_prefix(text)
                        .is_some_and(|rest| rest.starts_with('['))
            }
            Some(text) => name.contains(text) || about.is_some_and(|about| about.contains(text)),
        }
    }
}
