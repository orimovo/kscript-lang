//! The download of what the publisher's signature covers: a file from a release
//! or the file that names the newest one. What comes is for the caller to check.
use crate::Result;
use std::{
    env,
    ffi::OsString,
    fs::File,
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
/// What a proxy and its certificates are named by. Nothing else of the
/// environment reaches curl.
const PASSED: [&str; 6] = [
    "https_proxy",
    "HTTPS_PROXY",
    "no_proxy",
    "NO_PROXY",
    "SSL_CERT_FILE",
    "CURL_CA_BUNDLE",
];
const HEADERS: u64 = 64 << 10;

/// The certificate file that the person named, taken in curl's own order. An
/// empty value names none. One that cannot be read stops the download: curl
/// must not fall back to another set.
fn certificates(
    value: impl Fn(&str) -> Option<OsString>,
) -> std::result::Result<Option<PathBuf>, &'static str> {
    let names = [
        (
            "CURL_CA_BUNDLE",
            "CURL_CA_BUNDLE names a file that is missing or cannot be read",
        ),
        (
            "SSL_CERT_FILE",
            "SSL_CERT_FILE names a file that is missing or cannot be read",
        ),
    ];
    for (name, unreadable) in names {
        let Some(file) = value(name).filter(|value| !value.is_empty()) else {
            continue;
        };
        let read = File::open(&file).and_then(|file| file.metadata());
        if !read.is_ok_and(|found| found.is_file()) {
            return Err(unreadable);
        }
        // Windows starts curl in another folder.
        let whole = std::path::absolute(file).map_err(|_| unreadable)?;
        return Ok(Some(whole));
    }
    Ok(None)
}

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

fn allowed(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(host, _)| HOSTS.contains(&host))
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
    // The curl of Windows reads neither name, so it is told the file.
    if cfg!(windows)
        && let Some(file) = certificates
    {
        curl.arg("--cacert").arg(file);
    }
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

/// Three tries within one time limit, and at most five times sent on, only
/// between the hosts that the publisher's files come from.
fn download(
    curl: &dyn Fn() -> Option<Command>,
    url: &str,
    limit: u64,
    allowance: Duration,
) -> std::result::Result<Vec<u8>, (&'static str, Option<i32>)> {
    let mut exit = None;
    let until = Instant::now() + allowance;
    let mut failed = "The download took too long";
    'tries: for _ in 0..3 {
        let mut at = url.to_owned();
        for _ in 0..=5 {
            if !allowed(&at) {
                return Err(("The download was sent to another host", None));
            }
            let left = until.saturating_duration_since(Instant::now()).as_secs();
            if left == 0 {
                break 'tries;
            }
            let program = curl().ok_or(("curl is not there", None))?;
            match once(program, &at, limit, left, &mut exit) {
                Ok(Answer::Body(body)) => return Ok(body),
                Ok(Answer::Sent(to)) => at = to,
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
fn of_the_file(why: &str) -> bool {
    [NOT_PUBLISHED, TOO_LARGE, REFUSED].contains(&why)
}

/// What a failed download tells: KScript's own sentence, and where curl failed
/// its number, with a few words of KScript's own for the usual ones.
fn failed_download(why: &str, exit: Option<i32>) -> serde_json::Value {
    let words = |code| match code {
        5 => ": the proxy cannot be found or read",
        6 => ": the name was not found",
        7 => ": no connection",
        28 => ": it took too long",
        35 => ": no secure connection",
        60 => ": the certificate is not trusted",
        _ => "",
    };
    let message = match exit {
        Some(code) => format!("{why} (curl error {code}{})", words(code)),
        None => why.to_owned(),
    };
    let mut e = crate::diagnostic("KS_DOWNLOAD", &message);
    e["network"] = crate::json::json!(!of_the_file(why));
    e
}

/// At most `limit` bytes of one URL over HTTPS. The time allowed grows with the
/// limit, for a slow line.
pub(crate) fn get(url: &str, limit: u64) -> Result<Vec<u8>> {
    if env::var_os(crate::releases::NO_DOWNLOADS).is_some() {
        return Err(failed_download("KSCRIPT_NO_DOWNLOADS is set", None));
    }
    let allowance = Duration::from_secs(60 + limit / (64 << 10));
    download(&crate::curl::system, url, limit, allowance)
        .map_err(|(why, exit)| failed_download(why, exit))
}

#[cfg(all(test, unix))]
#[path = "download_tests.rs"]
mod tests;
