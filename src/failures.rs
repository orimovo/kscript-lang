//! What whoever runs a service reads about its requests: a line for each answer
//! of 500 or more, with names from the program only. The message and the
//! address are for the developer at this computer, never for a log.
use crate::{
    refinement::Rule,
    runtime::{Failed, report, shown},
    words::{LOGGED, PLAIN_HTTP},
};
use std::{
    borrow::Cow,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// The methods that HTTP names. A visitor can send any word.
const METHODS: [&str; 7] = ["GET", "POST", "HEAD", "PUT", "PATCH", "DELETE", "OPTIONS"];

/// Where the instructions of the program that answers now were written, and
/// whether it has a line for every request.
static LINES: Mutex<(Cow<'static, str>, bool)> = Mutex::new((Cow::Borrowed(""), false));

fn lines() -> MutexGuard<'static, (Cow<'static, str>, bool)> {
    LINES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A built program lends its table, which would else be in memory twice.
pub fn watch(places: impl Into<Cow<'static, str>>, rules: &[Rule]) {
    let every = rules.iter().any(|rule| rule.base == LOGGED);
    let plain = rules.iter().find(|rule| rule.base == PLAIN_HTTP);
    crate::service::allow_plain(plain.map(|rule| rule.name.to_string()));
    *lines() = (places.into(), every);
}

/// `file:line` where it failed, and then of each caller.
pub fn places(failed: &Failed) -> Vec<String> {
    crate::log::places(&failed.places, &lines().0)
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
        let (method, path) = self.asked.split_once(' ').unwrap_or_default();
        let found = failed.map(places).unwrap_or_default();
        let shortened = |text: &str, most| match self.near {
            true => shown(text, most),
            false => String::new(),
        };
        crate::log::request(&crate::log::Request {
            failed: bad,
            method: METHODS
                .into_iter()
                .find(|m| *m == method)
                .unwrap_or_default(),
            route: &shown(self.route, 200),
            status: self.status,
            error: failed.map_or("", |failed| &failed.kind),
            places: &found,
            ms: Some(ms as u64),
            path: &shortened(path, 300),
            said: &shortened(failed.map_or("", |failed| &failed.message), 1000),
        });
    }
}

/// What the developer's own browser shows for a failure. Only `kscript serve`
/// sets it, so a built program has no such page.
#[allow(dead_code)]
pub static PAGE: std::sync::OnceLock<fn(&Told, &Failed) -> String> = std::sync::OnceLock::new();
