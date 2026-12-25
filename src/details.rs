//! The page that `kscript serve` answers a failed request with while a person
//! develops: what failed and the lines of the project around it. Only the
//! developer's own browser gets one: see `Host::meet`. `--locked`, production
//! and a built program never do.
use crate::{codes, failures, runtime::Failed};
use std::{
    fmt::Write,
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// The folder of the program that answers.
static ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Pages from here on, with the lines of files below the folder of `entry`.
pub(crate) fn show(entry: &Path) {
    let entry = entry.canonicalize().unwrap_or_default();
    if let Some(root) = entry.parent() {
        let _ = ROOT.set(root.to_owned());
        let _ = failures::PAGE.set(page);
    }
}

fn page(told: &failures::Told, failed: &Failed) -> String {
    let status = told.status.unwrap_or(500);
    let mut page = format!("{status} {}  {}\n", failed.kind, told.asked);
    if !failed.message.is_empty() {
        let _ = writeln!(page, "{}", failed.message);
    }
    if let Some(entry) = codes::lookup(&failed.kind) {
        let _ = writeln!(page, "{}. {}", entry.title, entry.help);
    }
    if !told.route.is_empty() {
        let _ = writeln!(page, "route {}", told.route);
    }
    let places = failures::places(failed);
    if let Some((at, calls)) = places.split_first() {
        let _ = writeln!(page, "\n{at}\n{}", excerpt(at).unwrap_or_default());
        for call in calls {
            let _ = writeln!(page, "called from {call}");
        }
    }
    page
}

/// The line itself between its neighbours.
fn excerpt(at: &str) -> Option<String> {
    let (file, line) = at.rsplit_once(':')?;
    let line: usize = line.parse().ok()?;
    let root = ROOT.get()?;
    let path = root.join(file).canonicalize().ok()?;
    let own = path.starts_with(root) && path.extension().is_some_and(|end| end == "kscript");
    let text = own.then(|| std::fs::read_to_string(path).ok())??;
    let mut out = String::new();
    let from = line.saturating_sub(2);
    for (index, text) in text.lines().enumerate().skip(from).take(line + 1 - from) {
        let mark = if index + 1 == line { '>' } else { ' ' };
        let _ = writeln!(out, "  {mark} {:>4} | {text}", index + 1);
    }
    Some(out)
}
