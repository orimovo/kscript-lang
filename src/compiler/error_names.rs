//! A warning for `throw NotFuond` and `catch NotFuond`. Any capitalised word
//! names an error, so a slip passes the check and answers a visitor with 500.
use super::literals::near_miss;
use super::*;

/// The names that KScript and its web libraries give a meaning.
pub(crate) const KNOWN: &[&str] = &[
    "BadRequest",
    "Conflict",
    "Error",
    "FileExists",
    "FileNotFound",
    "Forbidden",
    "IO",
    "Index",
    "Key",
    "Math",
    "NotFound",
    "Null",
    "Timeout",
    "TooManyRequests",
    "Type",
    "Unauthorized",
    "Unavailable",
    "Validation",
];

/// Whether `part`, which nothing declares or throws, is a name that the
/// language gives, or one slip from such a name, which has its own warning.
pub(crate) fn given(part: &str) -> bool {
    KNOWN.contains(&part)
        || crate::faults::NAMES.contains(&part)
        || KNOWN
            .iter()
            .any(|known| near_miss(part.as_bytes(), known.as_bytes()))
}

impl Compiler<'_, '_> {
    /// Notes each part of `kind` that is no known name and one slip from one.
    /// `within` is the source that names it.
    pub(super) fn error_names(&mut self, kind: &str, within: Span) {
        let modules = self.cx.modules;
        let module = &modules[self.module];
        if self.module != 0 && !module.is_local() {
            return;
        }
        let declared = |name: &str| {
            crate::compiler::declaration(modules, self.module, name).is_some_and(|d| d.error)
        };
        for part in kind.split('|') {
            if KNOWN.contains(&part) || part.contains('.') || declared(part) {
                continue;
            }
            let own = module.stmts.iter().filter_map(|stmt| match &stmt.kind {
                S::Type(decl) if decl.error => Some(decl.name.as_str()),
                _ => None,
            });
            let listed = module.named.keys().map(String::as_str);
            let mut names = own.chain(listed.filter(|name| declared(name)));
            let near = |name: &&str| near_miss(part.as_bytes(), name.as_bytes());
            let known = || KNOWN.iter().copied().find(near);
            let Some(better) = names.find(near).or_else(known) else {
                continue;
            };
            let text = module.source.get(within.0..within.1).unwrap_or_default();
            let start = within.0 + text.find(part).unwrap_or_default();
            let message = format!("No error is named {part}. Did you mean {better}?");
            let mut note = err("KS_ERROR_NAME", (start, start + part.len()), &message);
            note["severity"] = "warning".into();
            note["suggestion"] = json!(better);
            note["fix"] = json!(better);
            note["file"] = json!(module.path.to_string_lossy());
            if !self.cx.notes.contains(&note) {
                self.cx.notes.push(note);
            }
        }
    }
}
