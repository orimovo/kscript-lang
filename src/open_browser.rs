//! `kscript serve --open-browser`: the system's browser at the address that was bound.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
};

static ASKED: AtomicBool = AtomicBool::new(false);

pub(crate) fn ask() {
    ASKED.store(true, Ordering::Relaxed);
}

/// The address to open. An address for every interface is opened on this
/// computer.
fn url(address: SocketAddr) -> String {
    let ip = match address.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(ip) if ip.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
        ip => ip,
    };
    format!("http://{}/", SocketAddr::new(ip, address.port()))
}

/// The program of the system that opens an address, by its full path: a
/// project cannot put its own in the way.
fn opener() -> Option<Command> {
    if cfg!(windows) {
        let root = std::path::PathBuf::from(std::env::var_os("SystemRoot")?);
        let mut command = Command::new(root.join(r"System32\rundll32.exe"));
        command.arg("url.dll,FileProtocolHandler");
        return root.is_absolute().then_some(command);
    }
    let path = match cfg!(target_os = "macos") {
        true => "/usr/bin/open",
        false => "/usr/bin/xdg-open",
    };
    std::path::Path::new(path)
        .is_file()
        .then(|| Command::new(path))
}

/// Opens the browser once, for the first listener after [`ask`].
pub(crate) fn listening(address: SocketAddr) {
    if !ASKED.swap(false, Ordering::Relaxed) {
        return;
    }
    let url = url(address);
    let started = opener().and_then(|mut command| {
        command
            .arg(&url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()
    });
    match started {
        // Collected when it ends, without holding the server.
        Some(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        None => crate::runtime::report(format_args!("Open {url} yourself: no browser was found")),
    }
}

#[test]
fn an_address_for_every_interface_opens_on_this_computer() {
    for (bound, opened) in [
        ("127.0.0.1:8000", "http://127.0.0.1:8000/"),
        ("0.0.0.0:80", "http://127.0.0.1:80/"),
        ("[::1]:8000", "http://[::1]:8000/"),
        ("[::]:8000", "http://[::1]:8000/"),
        ("192.0.2.7:8000", "http://192.0.2.7:8000/"),
    ] {
        assert_eq!(url(bound.parse().unwrap()), opened);
    }
}
