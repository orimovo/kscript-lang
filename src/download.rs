//! Every download of KScript itself: a file of a release, the file that names
//! the newest libraries, and the list of releases. What comes is for the caller
//! to check.
#[cfg(feature = "ide")]
use crate::Result;
use crate::named::{NO_DOWNLOADS, PASSED, certificates};
use std::{
    env,
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Where a download may start or be sent on to.
const HOSTS: [&str; 4] = [
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "raw.githubusercontent.com",
];
const HEADERS: u64 = 64 << 10;

enum Failure {
    /// Another try can help.
    Passing(&'static str),
    Final(&'static str),
}
use Failure::{Final, Passing};

enum Answer {
    Body(Vec<u8>),
    Sent(String),
}

/// The list of releases is asked of GitHub's API and of nothing else.
#[cfg(feature = "ide")]
const LIST: [&str; 1] = ["api.github.com"];

fn allowed(url: &str, hosts: &[&str]) -> bool {
    url.strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(host, _)| hosts.contains(&host))
}

/// The curl of Windows reads neither certificate name, so it is told the file.
fn trust(curl: &mut Command, file: Option<PathBuf>, windows: bool) {
    if let Some(file) = file.filter(|_| windows) {
        curl.arg("--cacert").arg(file);
    }
}

/// One request, without following anywhere. `exit` gets curl's number when it
/// is curl that fails. Nothing that curl says is read: it can repeat settings
/// of the person.
fn once(
    mut curl: Command,
    url: &str,
    limit: u64,
    seconds: u64,
    exit: &mut Option<i32>,
) -> std::result::Result<Answer, Failure> {
    *exit = None;
    let certificates = certificates(|name| env::var_os(name)).map_err(Final)?;
    for name in PASSED {
        if let Some(value) = env::var_os(name) {
            curl.env(name, value);
        }
    }
    // An address is taken as it is: no [] or {} stands for more than one.
    curl.args(["-q", "-s", "--globoff", "--proto", "=https", "-i"])
        .args(["--suppress-connect-headers", "--max-time"])
        .arg(seconds.to_string())
        // A network that says nothing ends a try long before the whole time.
        .args([
            "--connect-timeout",
            "10",
            "--speed-limit",
            "1",
            "--speed-time",
            "30",
        ])
        .args(["--max-filesize", &limit.to_string()]);
    trust(&mut curl, certificates.map(|(_, file)| file), cfg!(windows));
    curl.arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = curl.spawn().map_err(|_| Final("curl cannot be started"))?;
    let mut said = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or(Final("curl gives no output"))?
        .take(HEADERS + limit + 1)
        .read_to_end(&mut said);
    if read.is_err() || said.len() as u64 > HEADERS + limit {
        let _ = child.kill();
        let _ = child.wait();
        return Err(Final(TOO_LARGE));
    }
    let status = child
        .wait()
        .map_err(|_| Passing("The download broke off"))?;
    *exit = status.code().filter(|code| *code != 0);
    match status.code() {
        Some(0) => answer(said, limit),
        Some(5) => Err(Final("The proxy cannot be found")),
        Some(6 | 7) => Err(Passing(
            "GitHub cannot be reached. Is this computer online?",
        )),
        Some(28) => Err(Passing("The download took too long")),
        Some(60) => Err(Final(
            "The certificate is not trusted. SSL_CERT_FILE names another set",
        )),
        Some(63) => Err(Final(TOO_LARGE)),
        _ => Err(Passing("The download broke off")),
    }
}

fn answer(mut said: Vec<u8>, limit: u64) -> std::result::Result<Answer, Failure> {
    loop {
        let end = said
            .windows(4)
            .position(|four| four == b"\r\n\r\n")
            .ok_or(Passing("The download broke off"))?;
        let head = String::from_utf8_lossy(&said[..end]).into_owned();
        said.drain(..end + 4);
        let status = head.split_whitespace().nth(1).unwrap_or("");
        return match status {
            // Another answer follows.
            "100" | "103" => continue,
            "200" if said.len() as u64 <= limit => Ok(Answer::Body(said)),
            "200" => Err(Final(TOO_LARGE)),
            "301" | "302" | "303" | "307" | "308" => head
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.eq_ignore_ascii_case("location"))
                .map(|(_, to)| Answer::Sent(to.trim().to_owned()))
                .ok_or(Final("GitHub sent the download on to nowhere")),
            "404" => Err(Final(NOT_PUBLISHED)),
            "407" => Err(Final("The proxy asks for a password")),
            "429" | "500" | "502" | "503" | "504" => Err(Passing("GitHub does not answer now")),
            _ => Err(Final(REFUSED)),
        };
    }
}

/// Where a redirect from `at` leads. A path alone stays on the same host.
fn onward(at: &str, to: String) -> String {
    let host = at
        .strip_prefix("https://")
        .and_then(|rest| rest.split('/').next());
    match host {
        Some(host) if to.starts_with('/') && !to.starts_with("//") => {
            format!("https://{host}{to}")
        }
        _ => to,
    }
}

/// Three tries within one time limit, and at most five times sent on, only
/// between the hosts that are given.
fn download(
    curl: &dyn Fn() -> Option<Command>,
    url: &str,
    limit: u64,
    allowance: Duration,
    hosts: &[&str],
) -> std::result::Result<Vec<u8>, (&'static str, Option<i32>)> {
    let mut exit = None;
    let until = Instant::now() + allowance;
    let mut failed = "The download took too long";
    'tries: for _ in 0..3 {
        let mut at = url.to_owned();
        for _ in 0..=5 {
            if !allowed(&at, hosts) {
                return Err(("The download was sent to another host", None));
            }
            let left = until.saturating_duration_since(Instant::now()).as_secs();
            if left == 0 {
                break 'tries;
            }
            let program = curl().ok_or(("curl is not there", None))?;
            match once(program, &at, limit, left, &mut exit) {
                Ok(Answer::Body(body)) => return Ok(body),
                Ok(Answer::Sent(to)) => at = onward(&at, to),
                Err(Final(why)) => return Err((why, exit)),
                Err(Passing(why)) => {
                    failed = why;
                    continue 'tries;
                }
            }
        }
        return Err(("The download was sent on too many times", None));
    }
    Err((failed, exit))
}

const NOT_PUBLISHED: &str = "The file is not published";
const TOO_LARGE: &str = "The file is larger than it can be";
const REFUSED: &str = "GitHub refused the download";

/// Whether the failure is of this one file, so that another may still come.
#[cfg(feature = "ide")]
fn of_the_file(why: &str) -> bool {
    [NOT_PUBLISHED, TOO_LARGE, REFUSED].contains(&why)
}

/// KScript's own sentence, and where curl failed its number, with a few words
/// of KScript's own for the usual ones.
fn sentence(why: &str, exit: Option<i32>) -> String {
    let words = |code| match code {
        5 => ": the proxy cannot be found or read",
        6 => ": the name was not found",
        7 => ": no connection",
        28 => ": it took too long",
        35 => ": no secure connection",
        60 => ": the certificate is not trusted",
        _ => "",
    };
    match exit {
        Some(code) => format!("{why} (curl error {code}{})", words(code)),
        None => why.to_owned(),
    }
}

fn fetched(
    url: &str,
    limit: u64,
    allowance: Duration,
    hosts: &[&str],
) -> std::result::Result<Vec<u8>, (&'static str, Option<i32>)> {
    // A program that a test started downloads only when the run allows it.
    if env::var_os(NO_DOWNLOADS).is_some() {
        return Err((text!("KSCRIPT_NO_DOWNLOADS is set"), None));
    }
    download(&crate::curl::system, url, limit, allowance, hosts)
}

/// At most `limit` bytes of one URL over HTTPS within `seconds`, all tries
/// together. A failure is told in one sentence.
pub(crate) fn within(
    url: &str,
    limit: usize,
    seconds: u32,
) -> std::result::Result<Vec<u8>, String> {
    let allowance = Duration::from_secs(seconds.into());
    fetched(url, limit as u64, allowance, &HOSTS).map_err(|(why, exit)| sentence(why, exit))
}

/// The list of releases, as `within` gets a file.
#[cfg(feature = "ide")]
pub(crate) fn list(url: &str, limit: usize, seconds: u32) -> std::result::Result<Vec<u8>, String> {
    let allowance = Duration::from_secs(seconds.into());
    fetched(url, limit as u64, allowance, &LIST).map_err(|(why, exit)| sentence(why, exit))
}

/// A file for the signed libraries. The time allowed grows with the limit, for
/// a slow line.
#[cfg(feature = "ide")]
pub(crate) fn get(url: &str, limit: u64) -> Result<Vec<u8>> {
    let allowance = Duration::from_secs(60 + limit / (64 << 10));
    fetched(url, limit, allowance, &HOSTS).map_err(|(why, exit)| failed_download(why, exit))
}

#[cfg(feature = "ide")]
fn failed_download(why: &str, exit: Option<i32>) -> serde_json::Value {
    let mut e = crate::diagnostic("KS_DOWNLOAD", &sentence(why, exit));
    e["network"] = crate::json::json!(!of_the_file(why));
    e
}

#[cfg(all(test, unix, feature = "ide"))]
#[path = "download_tests.rs"]
mod tests;
