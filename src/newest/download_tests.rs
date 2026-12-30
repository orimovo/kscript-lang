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

#[test]
fn a_failure_of_curl_is_told_in_its_words_but_not_with_settings() {
    let said = |code, text: &str| said_by_curl(Some(code), text.as_bytes());
    assert_eq!(
        said(6, "curl: (6) Could not resolve host: github.com\n"),
        "curl: (6) Could not resolve host: github.com"
    );
    for text in [
        "curl: (7) Unsupported proxy syntax in 'http://me:hunter2'",
        "curl: (7) Unsupported Proxy syntax in 'http://me:hunter2%40127.0.0.1:1'",
        "curl: (7) http://me:hunter2@host refused",
    ] {
        assert_eq!(said(7, text), "curl: (7)");
    }
    assert_eq!(said(5, "curl: (5) anything"), "curl: (5)");
    assert_eq!(said(6, ""), "curl: (6)");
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
