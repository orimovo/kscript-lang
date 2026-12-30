//! The download of what the publisher's signature covers: a file from a release
//! or the file that names the newest one. What comes is for the caller to check.
use crate::Result;
use std::{
    env,
    io::Read,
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

/// What curl itself says of a failure, for the message. It can repeat settings
/// of the person, so a line about a proxy or with an `@` is left out, and its
/// number stands for it.
fn said_by_curl(code: Option<i32>, stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let line = text.lines().next().unwrap_or_default().trim();
    let line: String = line.chars().filter(|c| !c.is_control()).take(200).collect();
    let told = !line.is_empty()
        && code != Some(5)
        && !line.contains('@')
        && !line.to_ascii_lowercase().contains("proxy");
    match code {
        Some(code) if !told => format!("curl: ({code})"),
        _ => line,
    }
}

/// One request, without following anywhere. `detail` gets curl's own words
/// when it is curl that fails.
fn once(
    mut curl: Command,
    url: &str,
    limit: u64,
    seconds: u64,
    detail: &mut String,
) -> std::result::Result<Answer, Failure> {
    detail.clear();
    for name in PASSED {
        if let Some(value) = env::var_os(name) {
            curl.env(name, value);
        }
    }
    // An address is taken as it is: no [] or {} stands for more than one.
    curl.args(["-q", "-sS", "--globoff", "--proto", "=https", "-i"])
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
        .args(["--max-filesize", &limit.to_string()])
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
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
    // One short line, which waits in the pipe until all else is read.
    let mut stderr = Vec::new();
    if let Some(pipe) = child.stderr.take() {
        let _ = pipe.take(4096).read_to_end(&mut stderr);
    }
    let status = child
        .wait()
        .map_err(|_| Passing("The download broke off"))?;
    if status.code() != Some(0) {
        *detail = said_by_curl(status.code(), &stderr);
    }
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
) -> std::result::Result<Vec<u8>, (&'static str, String)> {
    let mut detail = String::new();
    let until = Instant::now() + allowance;
    let mut failed = "The download took too long";
    'tries: for _ in 0..3 {
        let mut at = url.to_owned();
        for _ in 0..=5 {
            if !allowed(&at) {
                return Err(("The download was sent to another host", String::new()));
            }
            let left = until.saturating_duration_since(Instant::now()).as_secs();
            if left == 0 {
                break 'tries;
            }
            let program = curl().ok_or(("curl is not there", String::new()))?;
            match once(program, &at, limit, left, &mut detail) {
                Ok(Answer::Body(body)) => return Ok(body),
                Ok(Answer::Sent(to)) => at = to,
                Err(Final(why)) => return Err((why, detail)),
                Err(Passing(why)) => {
                    failed = why;
                    continue 'tries;
                }
            }
        }
        return Err(("The download was sent on too many times", String::new()));
    }
    Err((failed, detail))
}

const NOT_PUBLISHED: &str = "The file is not published";
const TOO_LARGE: &str = "The file is larger than it can be";
const REFUSED: &str = "GitHub refused the download";

/// Whether the failure is of this one file, so that another may still come.
fn of_the_file(why: &str) -> bool {
    [NOT_PUBLISHED, TOO_LARGE, REFUSED].contains(&why)
}

/// At most `limit` bytes of one URL over HTTPS. The time allowed grows with the
/// limit, for a slow line.
pub(crate) fn get(url: &str, limit: u64) -> Result<Vec<u8>> {
    let failure = |why: &str| {
        let mut e = crate::diagnostic("KS_DOWNLOAD", why);
        e["network"] = crate::json::json!(!of_the_file(why));
        e
    };
    if env::var_os(crate::releases::NO_DOWNLOADS).is_some() {
        return Err(failure("KSCRIPT_NO_DOWNLOADS is set"));
    }
    let allowance = Duration::from_secs(60 + limit / (64 << 10));
    download(&crate::curl::system, url, limit, allowance).map_err(|(why, detail)| {
        let mut e = failure(why);
        if !detail.is_empty() {
            e["message"] = crate::json::json!(format!("{why} ({detail})"));
        }
        e
    })
}

#[cfg(all(test, unix))]
#[path = "download_tests.rs"]
mod tests;
