//! `kscript serve --tls-key` with a key that has a password. `openssl` of the
//! system makes a certificate, keys and passwords anew for every run.
#![cfg(all(feature = "ide", unix))]
use std::{fs, path::Path, process::Command};

fn openssl(folder: &Path, words: &str) -> Vec<u8> {
    let out = Command::new("openssl")
        .current_dir(folder)
        .args(words.split(' '))
        .output()
        .expect("openssl");
    let why = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "openssl {words}: {why}");
    out.stdout
}

/// What `serve` says of this key, with the password in the shell when given. The
/// entry answers no request, so it ends by itself. No output holds a password.
fn serve(folder: &Path, key: &str, password: Option<&str>, secret: &str) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kscript"));
    command
        .current_dir(folder)
        .args(["serve", "main.kscript", "--port", "0"])
        .args(["--tls-cert", "cert.pem", "--tls-key", key])
        .env_remove("KSCRIPT_ENV")
        .env_remove("KSCRIPT_TLS_KEY_PASSWORD")
        .envs(password.map(|p| ("KSCRIPT_TLS_KEY_PASSWORD", p)));
    let out = command.output().unwrap();
    let all = [out.stdout, out.stderr].concat();
    let all = String::from_utf8_lossy(&all).into_owned();
    assert!(!all.contains(secret), "{all}");
    all
}

#[test]
fn a_key_with_a_password_serves() {
    let folder = std::env::temp_dir().join(format!("ks-tls-key-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir(&folder).unwrap();
    let random = openssl(&folder, "rand -hex 16");
    let password = String::from_utf8(random).unwrap().trim().to_owned();
    let secret = password.as_str();
    fs::write(folder.join("main.kscript"), "echo 1").unwrap();
    openssl(
        &folder,
        "req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=localhost -keyout plain.pem -out cert.pem",
    );
    let serving = |said: String| assert!(said.contains("Serving https://"), "{said}");
    let refused = |said: String, why: &str| {
        assert!(said.contains(why) && !said.contains("Serving"), "{said}");
    };

    // Without a password, as before, also when one is set.
    serving(serve(&folder, "plain.pem", None, secret));
    serving(serve(&folder, "plain.pem", Some(secret), secret));

    // The ciphers that `openssl` writes. LibreSSL derives with SHA-1.
    for cipher in ["aes-128-cbc", "aes-192-cbc", "aes-256-cbc", "des3"] {
        let words = format!(
            "pkcs8 -topk8 -in plain.pem -v2 {cipher} -passout pass:{secret} -out sealed.pem"
        );
        openssl(&folder, &words);
        serving(serve(&folder, "sealed.pem", Some(secret), secret));
    }
    refused(serve(&folder, "sealed.pem", None, secret), "has a password");
    refused(
        serve(&folder, "sealed.pem", Some(""), secret),
        "has a password",
    );
    let long = "x".repeat(1025);
    refused(
        serve(&folder, "sealed.pem", Some(&long), secret),
        "longer than 1024",
    );
    for _ in 0..8 {
        refused(
            serve(&folder, "sealed.pem", Some("wrong"), secret),
            "does not open",
        );
    }

    // A `.env` file of the project, and the shell before it.
    let line = format!("KSCRIPT_TLS_KEY_PASSWORD={secret}\n");
    fs::write(folder.join(".env"), line).unwrap();
    serving(serve(&folder, "sealed.pem", None, secret));
    refused(
        serve(&folder, "sealed.pem", Some("wrong"), secret),
        "does not open",
    );
    fs::remove_file(folder.join(".env")).unwrap();

    // The older form, and files that are no key.
    openssl(
        &folder,
        &format!("rsa -in plain.pem -aes256 -traditional -passout pass:{secret} -out old.pem"),
    );
    refused(
        serve(&folder, "old.pem", Some(secret), secret),
        "openssl pkcs8 -topk8",
    );
    fs::write(folder.join("large.pem"), vec![b'a'; 65 * 1024]).unwrap();
    refused(
        serve(&folder, "large.pem", None, secret),
        "larger than 64 KiB",
    );
    let sealed = fs::read_to_string(folder.join("sealed.pem")).unwrap();
    fs::write(folder.join("half.pem"), &sealed[..sealed.len() / 2]).unwrap();
    refused(
        serve(&folder, "half.pem", Some(secret), secret),
        "not a PEM private key",
    );
    refused(
        serve(&folder, "none.pem", None, secret),
        "not a PEM private key",
    );
    fs::remove_dir_all(&folder).unwrap();
}
