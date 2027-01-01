use super::*;

/// curl's part: the answer depends on the URL, which is the last argument.
const STAND_IN: &str = r#"case " $* " in *" --globoff "*) ;; *) exit 2 ;; esac
for url; do :; done
case $url in
  */there) printf 'HTTP/2 200\r\n\r\nbytes' ;;
  */on) printf 'HTTP/2 302\r\nLocation: https://objects.githubusercontent.com/there\r\n\r\n' ;;
  */away) printf 'HTTP/2 302\r\nlocation: https://example.com/there\r\n\r\n' ;;
  */plain) printf 'HTTP/2 302\r\nlocation: http://github.com/there\r\n\r\n' ;;
  */round) printf 'HTTP/2 302\r\nlocation: https://github.com/round\r\n\r\n' ;;
  */none) printf 'HTTP/2 404\r\n\r\n' ;;
  */endless) printf 'HTTP/2 200\r\n\r\n'; exec /bin/cat /dev/zero ;;
  */offline) exit 6 ;;
  */plain-setting) echo "curl: (5) Unsupported proxy syntax in 'http://me:hunter2'" >&2; exit 5 ;;
  */encoded-setting) echo "curl: (5) Unsupported proxy syntax in 'http://me:hunter2%40127.0.0.1:1'" >&2; exit 5 ;;
esac"#;

fn get(path: &str, limit: u64) -> std::result::Result<Vec<u8>, &'static str> {
    let curl = || {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", STAND_IN, "curl"]);
        Some(shell)
    };
    let url = format!("https://github.com/{path}");
    download(&curl, &url, limit, Duration::from_secs(30), &HOSTS).map_err(|(why, _)| why)
}

/// `get`, with curl's number beside the sentence.
fn failure(path: &str, limit: u64) -> std::result::Result<Vec<u8>, (&'static str, Option<i32>)> {
    let curl = || {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", STAND_IN, "curl"]);
        Some(shell)
    };
    let url = format!("https://github.com/{path}");
    download(&curl, &url, limit, Duration::from_secs(30), &HOSTS)
}

#[test]
fn nothing_that_curl_says_reaches_the_failure() {
    // The stand-in repeats a proxy setting with a password, as curl can.
    for name in ["plain-setting", "encoded-setting"] {
        let (why, exit) = failure(name, 5).unwrap_err();
        assert_eq!(exit, Some(5));
        let shown = failed_download(why, exit);
        assert_eq!(
            shown["message"],
            "The proxy cannot be found (curl error 5: the proxy cannot be found or read)"
        );
        let all = shown.to_string();
        for secret in ["hunter2", "me:"] {
            assert!(!all.contains(secret), "{all}");
        }
    }
    let offline = |code| failed_download("GitHub cannot be reached", code)["message"].clone();
    assert_eq!(
        offline(Some(6)),
        "GitHub cannot be reached (curl error 6: the name was not found)"
    );
    assert_eq!(
        offline(Some(99)),
        "GitHub cannot be reached (curl error 99)"
    );
    assert_eq!(offline(None), "GitHub cannot be reached");
}

#[test]
fn a_file_comes_directly_or_after_being_sent_on_to_an_allowed_host() {
    assert_eq!(get("there", 5).unwrap(), b"bytes");
    assert_eq!(get("on", 5).unwrap(), b"bytes");
}

#[test]
fn what_is_refused() {
    assert_eq!(get("there", 4), Err("The file is larger than it can be"));
    assert_eq!(
        get("endless", 1024),
        Err("The file is larger than it can be")
    );
    let elsewhere = Err("The download was sent to another host");
    assert_eq!(get("away", 5), elsewhere);
    assert_eq!(get("plain", 5), elsewhere);
    assert_eq!(
        get("round", 5),
        Err("The download was sent on too many times")
    );
    assert_eq!(get("none", 5), Err("The file is not published"));
    assert_eq!(
        get("offline", 5),
        Err("GitHub cannot be reached. Is this computer online?")
    );
    assert!(!allowed("https://github.com.example.com/x", &HOSTS));
    assert!(!allowed("https://user@github.com/x", &HOSTS));
    // The API gives the list of releases, and nothing else goes there.
    assert!(!allowed("https://api.github.com/x", &HOSTS));
    assert!(allowed("https://api.github.com/x", &LIST));
    assert!(!allowed("https://github.com/x", &LIST));
}

#[test]
fn the_certificate_file_that_is_named_is_taken_or_refused() {
    use std::ffi::OsString;
    let here = OsString::from(file!());
    let gone = OsString::from("no-such-certificates.pem");
    let named = |curl: Option<&OsString>, ssl: Option<&OsString>| {
        certificates(|name| match name {
            "CURL_CA_BUNDLE" => curl.cloned(),
            "SSL_CERT_FILE" => ssl.cloned(),
            _ => None,
        })
    };
    let whole = std::path::absolute(&here).unwrap();
    let none = OsString::new();
    assert_eq!(named(None, None), Ok(None));
    assert_eq!(named(Some(&none), None), Ok(None));
    assert_eq!(
        named(None, Some(&here)),
        Ok(Some(("SSL_CERT_FILE", whole.clone())))
    );
    // As curl has it: the first name decides, also when the second is good.
    assert_eq!(
        named(Some(&here), Some(&gone)),
        Ok(Some(("CURL_CA_BUNDLE", whole)))
    );
    let refused = named(Some(&gone), Some(&here)).unwrap_err();
    assert!(refused.starts_with("CURL_CA_BUNDLE"), "{refused}");
    let folder = OsString::from(".");
    let refused = named(None, Some(&folder)).unwrap_err();
    assert!(refused.starts_with("SSL_CERT_FILE"), "{refused}");
}

#[test]
fn only_the_curl_of_windows_is_told_the_certificate_file() {
    for (windows, words) in [(true, &["--cacert", "/c.pem"][..]), (false, &[])] {
        let mut curl = Command::new("curl");
        trust(&mut curl, Some("/c.pem".into()), windows);
        assert_eq!(curl.get_args().collect::<Vec<_>>(), words);
    }
}

/// Set in the processes that the tests below start, so that each has an
/// environment of its own.
const CHILD: &str = "KSCRIPT_TEST_DOWNLOAD";
const CHILD_TEST: [&str; 3] = ["--exact", "download::tests::child", "--nocapture"];

/// What such a process does: one download, told on standard output.
#[test]
fn child() {
    let Some(what) = env::var_os(CHILD) else {
        return;
    };
    let done = if what == "names" {
        // Says what it was given instead of downloading.
        let curl = || {
            let mut shell = Command::new("/bin/sh");
            let script = r"printf 'HTTP/2 200\r\n\r\n'; exec /usr/bin/env";
            shell.env_clear().args(["-c", script, "curl"]);
            Some(shell)
        };
        let url = "https://github.com/x";
        let allowance = Duration::from_secs(30);
        download(&curl, url, 1 << 20, allowance, &HOSTS).map_err(|(why, _)| why.to_owned())
    } else {
        let file = crate::releases::File {
            tag: "catalog/1.1",
            name: "file",
            hash: "",
            size: 7,
        };
        file.download(30)
    };
    match done {
        Ok(bytes) => println!("got:{}", String::from_utf8_lossy(&bytes)),
        Err(why) => println!("failed:{why}"),
    }
}

#[test]
fn the_six_names_reach_curl_and_no_other_does() {
    let file = env::current_exe().unwrap();
    let mut given = Command::new(&file);
    given.args(CHILD_TEST).env_clear().env(CHILD, "names");
    for name in PASSED {
        given.env(name, &file);
    }
    for name in [
        "ALL_PROXY",
        "http_proxy",
        "SSL_CERT_DIR",
        "CURL_HOME",
        "HOME",
    ] {
        given.env(name, "elsewhere");
    }
    let said = String::from_utf8(given.output().unwrap().stdout).unwrap();
    let (_, given) = said.split_once("got:").expect(&said);
    let mut names: Vec<_> = given
        .lines()
        .filter_map(|line| Some(line.split_once('=')?.0))
        // The shell's own.
        .filter(|name| !["PWD", "OLDPWD", "SHLVL", "_"].contains(name) && !name.starts_with("__CF"))
        .collect();
    names.sort_unstable();
    let mut expected = PASSED;
    expected.sort_unstable();
    assert_eq!(names, expected, "{said}");
}

/// A file of a release, with the real curl and hosts that stand in. It follows
/// an allowed redirect, never one to plain HTTP or to another host, and asks
/// nothing where downloads are off or the certificate file cannot be read.
#[test]
fn a_release_file_stays_on_https_and_the_listed_hosts() {
    let folder = env::temp_dir().join(format!("kscript-release-get-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("file"), "archive").unwrap();
    let exe = env::current_exe().unwrap();
    let command: Vec<_> = [exe.to_str().unwrap()]
        .into_iter()
        .chain(CHILD_TEST)
        .collect();
    let run = |to: &str, downgrade: bool, more: (&str, &str)| -> serde_json::Value {
        let mut vars = serde_json::json!({CHILD: "file"});
        vars[more.0] = more.1.into();
        let mut plan = serde_json::json!({"command":command, "folder":folder, "env":vars,
            "downgrade":downgrade});
        if !to.is_empty() {
            plan["to"] = to.into();
        }
        let output = Command::new("python3")
            .args([
                "-B",
                concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/releases.py"),
            ])
            .arg(plan.to_string())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let told = |seen: &serde_json::Value, words: &str| {
        assert!(seen["output"].as_str().unwrap().contains(words), "{seen}");
        assert_eq!(seen["http"], serde_json::json!([]), "{seen}");
    };
    let asked = |seen: &serde_json::Value| seen["https"].as_array().unwrap().len();
    let allowed = "release-assets.githubusercontent.com";
    let none = ("KSCRIPT_TEST_NONE", "");

    let direct = run(allowed, false, none);
    told(&direct, "got:archive");
    assert_eq!(asked(&direct), 2, "{direct}");
    told(
        &run(allowed, true, none),
        "failed:The download was sent to another host",
    );
    let elsewhere = run("", false, none);
    told(&elsewhere, "failed:The download was sent to another host");
    assert_eq!(asked(&elsewhere), 1, "{elsewhere}");
    for (more, words) in [
        ((NO_DOWNLOADS, "1"), "failed:KSCRIPT_NO_DOWNLOADS is set"),
        (
            ("CURL_CA_BUNDLE", "/no/such/file"),
            "failed:CURL_CA_BUNDLE names a file",
        ),
    ] {
        let stopped = run(allowed, false, more);
        told(&stopped, words);
        assert_eq!(asked(&stopped), 0, "{stopped}");
    }
    std::fs::remove_dir_all(folder).unwrap();
}

/// A renamed repository answers with a redirect to another path of the same
/// host: for files, for the lines of the installer and for the list of releases.
#[test]
fn a_redirect_to_another_path_of_the_same_host_is_followed() {
    const MOVED: &str = r#"for url; do :; done
case $url in
  */new) printf 'HTTP/2 200\r\n\r\nbytes' ;;
  */whole) host=${url#https://}; printf 'HTTP/2 301\r\nLocation: https://%s/new\r\n\r\n' "${host%%/*}" ;;
  */path) printf 'HTTP/2 301\r\nLocation: /repositories/1/new\r\n\r\n' ;;
  */other) printf 'HTTP/2 301\r\nLocation: //example.com/new\r\n\r\n' ;;
esac"#;
    let curl = || {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", MOVED, "curl"]);
        Some(shell)
    };
    let get = |url: String, hosts: &[&str]| {
        let done = download(&curl, &url, 5, Duration::from_secs(30), hosts);
        done.map_err(|(why, _)| why)
    };
    for (host, hosts) in [
        ("github.com", &HOSTS[..]),
        ("raw.githubusercontent.com", &HOSTS[..]),
        ("api.github.com", &LIST[..]),
    ] {
        for old in ["whole", "path"] {
            let url = format!("https://{host}/repos/o/n/{old}");
            assert_eq!(get(url, hosts).unwrap(), b"bytes", "{host} {old}");
        }
        let url = format!("https://{host}/other");
        assert_eq!(
            get(url, hosts),
            Err("The download was sent to another host")
        );
    }
}
