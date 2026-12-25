//! What whoever runs a service reads about its requests: a line for each answer
//! of 500 or more, with names from the program only. The message and the
//! address are for the developer at this computer, never for a log.
use crate::{
    refinement::Rule,
    runtime::{Failed, report, shown},
    words::{TRACE, written},
};
use std::{
    fmt::Write as _,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// How many callers a line names.
const CALLS: usize = 8;

/// The lines of the program that answers now, and whether it has a line for
/// every request.
static LINES: Mutex<(String, bool)> = Mutex::new((String::new(), false));

fn lines() -> MutexGuard<'static, (String, bool)> {
    LINES.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn watch(rules: &[Rule]) {
    if let Some(rule) = rules.iter().find(|rule| rule.base == TRACE) {
        *lines() = (rule.name.to_string(), rule.one_of);
    }
}

/// `file:line` where it failed, and then of each caller.
pub fn places(failed: &Failed) -> Vec<String> {
    let lines = lines();
    let all = failed.places.iter().take(4 * CALLS);
    let mut found: Vec<_> = all
        // A log reads the same on every system.
        .filter_map(|place| Some(written(&lines.0, *place)?.0.replace('\\', "/")))
        .collect();
    found.dedup();
    found.truncate(CALLS + 1);
    found
}

/// One request and its answer. Without a status nobody got one.
#[derive(Clone, Copy)]
pub struct Told<'a> {
    /// Method and address, without what follows a question mark.
    pub asked: &'a str,
    pub route: &'a str,
    pub status: Option<u16>,
    pub took: Duration,
    pub near: bool,
}

impl Told<'_> {
    /// Writes its line, if it gets one.
    pub fn tell(&self, failed: Option<&Failed>) {
        let bad = failed.is_some() || self.status.is_some_and(|status| status >= 500);
        let ms = self.took.as_millis();
        if !bad && self.near {
            let status = self.status.unwrap_or_default();
            return report(format_args!("{} {status} {ms} ms", shown(self.asked, 300)));
        }
        if !bad && !lines().1 {
            return;
        }
        let mut line = String::from(if bad {
            "Request failed"
        } else {
            "Request answered"
        });
        let (method, path) = self.asked.split_once(' ').unwrap_or_default();
        let mut add = |name: &str, value: &str| {
            if !value.is_empty() {
                let _ = write!(line, " {name}={value}");
            }
        };
        add("method", &shown(method, 16));
        add("route", &shown(self.route, 200));
        add(
            "status",
            &self.status.map_or(String::new(), |s| s.to_string()),
        );
        if let Some(failed) = failed {
            add("error", &failed.kind);
            if let Some((at, calls)) = places(failed).split_first() {
                add("at", at);
                add("calls", &calls.join(","));
            }
        }
        add("ms", &ms.to_string());
        if self.near {
            add("path", &shown(path, 300));
            add("message", failed.map_or("", |failed| &failed.message));
        }
        report(format_args!("{line}"));
    }
}

/// What the developer's own browser shows for a failure. Only `kscript serve`
/// sets it, so a built program has no such page.
#[allow(dead_code)]
pub static PAGE: std::sync::OnceLock<fn(&Told, &Failed) -> String> = std::sync::OnceLock::new();
