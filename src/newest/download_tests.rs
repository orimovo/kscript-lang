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
    download(&curl, &url, limit, Duration::from_secs(30)).map_err(|(why, _)| why)
}

/// `get`, with curl's number beside the sentence.
fn failure(path: &str, limit: u64) -> std::result::Result<Vec<u8>, (&'static str, Option<i32>)> {
    let curl = || {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", STAND_IN, "curl"]);
        Some(shell)
    };
    let url = format!("https://github.com/{path}");
    download(&curl, &url, limit, Duration::from_secs(30))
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
    assert!(!allowed("https://github.com.example.com/x"));
    assert!(!allowed("https://user@github.com/x"));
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
    assert_eq!(named(None, Some(&here)), Ok(Some(whole.clone())));
    // As curl has it: the first name decides, also when the second is good.
    assert_eq!(named(Some(&here), Some(&gone)), Ok(Some(whole)));
    let refused = named(Some(&gone), Some(&here)).unwrap_err();
    assert!(refused.starts_with("CURL_CA_BUNDLE"), "{refused}");
    let folder = OsString::from(".");
    let refused = named(None, Some(&folder)).unwrap_err();
    assert!(refused.starts_with("SSL_CERT_FILE"), "{refused}");
}
