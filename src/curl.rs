//! The curl of the system, by its full path, with nothing of the caller's
//! environment but what it cannot work without.
use std::process::Command;

/// The one curl that is used where the system is not Windows.
#[cfg(unix)]
pub(crate) const UNIX: &str = "/usr/bin/curl";

/// None on a Windows that does not say where it is.
pub(crate) fn system() -> Option<Command> {
    #[cfg(unix)]
    {
        let mut curl = Command::new(UNIX);
        curl.env_clear();
        Some(curl)
    }
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .filter(|dir| dir.is_absolute())?;
        let mut curl = Command::new(root.join(r"System32\curl.exe"));
        // Windows cannot use the network without it. It is the folder that
        // curl itself is taken from, so it names nothing else.
        curl.current_dir(&root).env_clear().env("SystemRoot", &root);
        Some(curl)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    /// A real request through the real curl, so that what Windows needs of the
    /// environment is not taken away unseen. The host is a name, which curl has
    /// to look up.
    #[test]
    fn the_curl_of_the_system_makes_a_request() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut peer, _) = server.accept().unwrap();
            let _ = peer.read(&mut [0; 4096]);
            let _ = peer.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello");
        });
        let done = super::system()
            .unwrap()
            .args(["-q", "-sS", "--noproxy", "*", "--max-time", "20"])
            .arg(format!("http://localhost:{port}/"))
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&done.stdout),
            "hello",
            "{:?} {}",
            done.status,
            String::from_utf8_lossy(&done.stderr)
        );
    }
}
