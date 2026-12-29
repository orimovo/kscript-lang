//! `kscript serve --tls-key` with a key that has a password. `openssl` of the
//! system makes a certificate, keys and passwords anew for every run.
#![cfg(all(feature = "ide", unix))]
use std::{fs, path::Path, process::Command};

/// Runs `openssl`. A password of its words is `env:PASSWORD`, given among the
/// variables, so no word and no failure here holds it.
fn openssl(folder: &Path, words: &str, variables: &[(&str, &str)]) -> Vec<u8> {
    let out = Command::new("openssl")
        .current_dir(folder)
        .args(words.split(' '))
        .envs(variables.iter().copied())
        .output()
        .expect("openssl");
    // Only which command: never what it printed.
    let command = words.split(' ').next().unwrap_or_default();
    assert!(out.status.success(), "openssl {command} failed");
    out.stdout
}

/// One value of DER: its tag, its length and its bytes.
fn value(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    let length = u16::try_from(body.len()).unwrap().to_be_bytes();
    [&[tag, 0x82], &length[..], &body].concat()
}

/// A key file of this form with nothing real in it: `start` bytes where the
/// cipher starts from, and `data` bytes to decrypt.
fn crafted(rounds: &[u8], start: usize, data: usize) -> Vec<u8> {
    const SEQUENCE: u8 = 0x30;
    const OCTETS: u8 = 0x04;
    const NAME: u8 = 0x06;
    let pbkdf2 = value(NAME, &[b"\x2a\x86\x48\x86\xf7\x0d\x01\x05\x0c"]);
    let salt = value(OCTETS, &[&[1; 8]]);
    let with = value(SEQUENCE, &[&salt, &value(0x02, &[rounds])]);
    let derive = value(SEQUENCE, &[&pbkdf2, &with]);
    let aes = value(NAME, &[b"\x60\x86\x48\x01\x65\x03\x04\x01\x2a"]);
    let cipher = value(SEQUENCE, &[&aes, &value(OCTETS, &[&vec![2; start]])]);
    let pbes2 = value(NAME, &[b"\x2a\x86\x48\x86\xf7\x0d\x01\x05\x0d"]);
    let both = value(SEQUENCE, &[&derive, &cipher]);
    let how = value(SEQUENCE, &[&pbes2, &both]);
    value(SEQUENCE, &[&how, &value(OCTETS, &[&vec![3; data]])])
}

/// Writes these bytes as `crafted.pem`.
fn pem(folder: &Path, der: &[u8]) {
    fs::write(folder.join("crafted.der"), der).unwrap();
    let text = String::from_utf8(openssl(folder, "base64 -in crafted.der", &[])).unwrap();
    let file = format!(
        "-----BEGIN ENCRYPTED PRIVATE KEY-----\n{text}-----END ENCRYPTED PRIVATE KEY-----\n"
    );
    fs::write(folder.join("crafted.pem"), file).unwrap();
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
    assert!(!all.contains(secret), "an output holds the password");
    all
}

#[test]
fn a_key_with_a_password_serves() {
    let folder = std::env::temp_dir().join(format!("ks-tls-key-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir(&folder).unwrap();
    let random = openssl(&folder, "rand -hex 16", &[]);
    let password = String::from_utf8(random).unwrap().trim().to_owned();
    let secret = password.as_str();
    fs::write(folder.join("main.kscript"), "echo 1").unwrap();
    // Some LibreSSL installations default to a v1 certificate, which the server rejects.
    fs::write(
        folder.join("req.cnf"),
        "[req]\ndistinguished_name = dn\nx509_extensions = extensions\n[dn]\n[extensions]\nsubjectAltName = DNS:localhost\n",
    )
    .unwrap();
    openssl(
        &folder,
        "req -config req.cnf -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=localhost -keyout plain.pem -out cert.pem",
        &[],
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
            "pkcs8 -topk8 -in plain.pem -v2 {cipher} -passout env:PASSWORD -out sealed.pem"
        );
        openssl(&folder, &words, &[("PASSWORD", secret)]);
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
    // A line or a file that cannot be read is named, not "put it in .env".
    let line = format!("A=1\nKSCRIPT_TLS_KEY_PASSWORD=\"{secret}\n");
    fs::write(folder.join(".env"), line).unwrap();
    refused(
        serve(&folder, "sealed.pem", None, secret),
        "Line 2 of .env gives KSCRIPT_TLS_KEY_PASSWORD a value that cannot be read",
    );
    fs::write(folder.join(".env"), [0xff, 0xfe]).unwrap();
    refused(
        serve(&folder, "sealed.pem", None, secret),
        ".env must be a plain UTF-8 file",
    );
    fs::remove_file(folder.join(".env")).unwrap();

    // The older form, and files that are no key.
    // OpenSSL 1.x and LibreSSL already write the older form and reject -traditional.
    let version = openssl(&folder, "version", &[]);
    let rsa = if version.starts_with(b"OpenSSL 1.") || version.starts_with(b"LibreSSL ") {
        "rsa"
    } else {
        "rsa -traditional"
    };
    openssl(
        &folder,
        &format!("{rsa} -in plain.pem -aes256 -passout env:PASSWORD -out old.pem"),
        &[("PASSWORD", secret)],
    );
    let old = fs::read_to_string(folder.join("old.pem")).unwrap();
    assert!(old.starts_with("-----BEGIN RSA PRIVATE KEY-----"));
    assert!(old.contains("Proc-Type: 4,ENCRYPTED"));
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

    // What a file asks for, held to the limits before a password is read.
    // 10000000 rounds pass, one more does not.
    for (rounds, start, data, why) in [
        (&[8, 0][..], 16, 32, "has a password"),
        (&[0, 0x98, 0x96, 0x80], 16, 32, "has a password"),
        (&[0, 0x98, 0x96, 0x81], 16, 32, "more than 10000000 rounds"),
        (&[0], 16, 32, "not a PEM private key"),
        (&[0x80], 16, 32, "not a PEM private key"),
        (&[1, 0, 0, 0, 0], 16, 32, "not a PEM private key"),
        (&[8, 0], 8, 32, "not a PEM private key"),
        (&[8, 0], 16, 0, "not a PEM private key"),
        (&[8, 0], 16, 31, "not a PEM private key"),
    ] {
        pem(&folder, &crafted(rounds, start, data));
        refused(serve(&folder, "crafted.pem", None, secret), why);
    }
    // Cut short anywhere in its structure.
    let whole = crafted(&[8, 0], 16, 32);
    for end in [0, 1, 3, 4, 8, 20, 40, 60, whole.len() - 1] {
        pem(&folder, &whole[..end]);
        let said = serve(&folder, "crafted.pem", None, secret);
        refused(said, "not a PEM private key");
    }
    fs::remove_dir_all(&folder).unwrap();
}
