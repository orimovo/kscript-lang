//! `fmt` in kscript.json: how `kscript fmt` lays out the files of a project.
use serde_json::Value;

#[derive(Debug, PartialEq)]
pub(crate) struct Settings {
    pub indent: usize,
    /// 0 wraps nothing.
    pub width: usize,
    /// `None` leaves each file its own line endings.
    pub crlf: Option<bool>,
    /// Files and folders below the project that are left alone.
    pub exclude: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            indent: 4,
            width: 100,
            crlf: None,
            exclude: vec![],
        }
    }
}

/// `None` when the value is not one that is understood.
pub(crate) fn read(value: &Value) -> Option<Settings> {
    let mut all = Settings::default();
    let number = |v: &Value, from: u64, to: u64| {
        v.as_u64()
            .filter(|n| (from..=to).contains(n))
            .map(|n| n as usize)
    };
    for (key, value) in value.as_object()? {
        match key.as_str() {
            "indent" => all.indent = number(value, 1, 8)?,
            "width" => all.width = number(value, 0, 1000)?,
            "lineEndings" => {
                all.crlf = Some(match value.as_str()? {
                    "lf" => false,
                    "crlf" => true,
                    _ => return None,
                })
            }
            "exclude" => {
                all.exclude = value
                    .as_array()?
                    .iter()
                    .map(|v| Some(v.as_str()?.trim_end_matches('/').to_owned()))
                    .collect::<Option<_>>()?
            }
            _ => return None,
        }
    }
    Some(all)
}

impl Settings {
    /// `below` is the path from the folder of kscript.json, with `/`.
    // The language server asks where it can format, and so does kscript-fmt.
    #[cfg_attr(not(all(feature = "lsp", feature = "fmt")), allow(dead_code))]
    pub(crate) fn excludes(&self, below: &str) -> bool {
        self.exclude.iter().any(|entry| {
            below
                .strip_prefix(entry.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
    }
}
