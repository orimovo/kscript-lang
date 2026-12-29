//! The private key of `--tls-key`, also one with a password. The password is a
//! variable of the shell or of a `.env` file, never a word of the command, and
//! no message repeats it. It opens the form that `openssl` writes today: PKCS#8
//! with PBKDF2 and AES-CBC, or 3DES as `openssl req` of OpenSSL 3.0 does.
use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use ring::pbkdf2;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer, pem::PemObject};
use std::{io::Read, num::NonZeroU32, path::Path};

/// The variable that holds the password.
const PASSWORD: &str = "KSCRIPT_TLS_KEY_PASSWORD";
/// Most bytes of a key file. A 16384 bit RSA key has about 13 KiB.
const FILE: u64 = 64 * 1024;
/// Most bytes of a password, as `openssl` takes no more from a file.
const LONGEST: usize = 1024;
/// Most rounds a file may ask for: some seconds of one processor.
const ROUNDS: u32 = 10_000_000;

const UNREADABLE: &str = "--tls-key is not a PEM private key that can be read";
const FORM: &str = "The password form of --tls-key is not read. Write it again with 'openssl pkcs8 -topk8 -v2 aes-256-cbc'";
const NEEDED: &str =
    "--tls-key has a password. Put it in KSCRIPT_TLS_KEY_PASSWORD, in the shell or in .env";
const WRONG: &str = "KSCRIPT_TLS_KEY_PASSWORD does not open --tls-key";
const TOO_LONG: &str = "KSCRIPT_TLS_KEY_PASSWORD is longer than 1024 bytes";

/// `dotenv` reads the `.env` files. It is called only for a key with a password
/// that the shell does not hold.
pub(crate) fn read(path: &Path, dotenv: &dyn Fn()) -> Result<PrivateKeyDer<'static>, String> {
    let mut text = vec![];
    std::fs::File::open(path)
        .and_then(|file| file.take(FILE + 1).read_to_end(&mut text))
        .map_err(|_| UNREADABLE)?;
    if text.len() as u64 > FILE {
        return Err("--tls-key is larger than 64 KiB".into());
    }
    Ok(open(&text, || password(dotenv))?)
}

/// As `http.env` finds a value: the shell first, then `.env`. An empty one is
/// none.
fn password(dotenv: &dyn Fn()) -> Option<Vec<u8>> {
    let shell = std::env::var_os(PASSWORD).filter(|value| !value.is_empty());
    shell.map(|value| value.into_encoded_bytes()).or_else(|| {
        dotenv();
        crate::settings::line(PASSWORD).map(|(value, _)| value.into_bytes())
    })
}

fn open(
    text: &[u8],
    password: impl FnOnce() -> Option<Vec<u8>>,
) -> Result<PrivateKeyDer<'static>, &'static str> {
    // A key without a password, as before.
    if let Ok(key) = PrivateKeyDer::from_pem_slice(text) {
        return Ok(key);
    }
    let text = std::str::from_utf8(text).map_err(|_| UNREADABLE)?;
    // The older form of one algorithm each, which derives its key with MD5.
    if text.contains("Proc-Type: 4,ENCRYPTED") {
        return Err(FORM);
    }
    if !text.contains("-----BEGIN ENCRYPTED PRIVATE KEY-----") {
        return Err(UNREADABLE);
    }
    // Under the other name the same reader takes the base64 apart.
    let plain_name = text.replace(" ENCRYPTED PRIVATE KEY-----", " PRIVATE KEY-----");
    let sealed =
        PrivatePkcs8KeyDer::from_pem_slice(plain_name.as_bytes()).map_err(|_| UNREADABLE)?;
    let sealed = Sealed::read(sealed.secret_pkcs8_der())?;
    let password = password().ok_or(NEEDED)?;
    if password.len() > LONGEST {
        return Err(TOO_LONG);
    }
    let key = sealed.open(&password).ok_or(WRONG)?;
    Ok(PrivateKeyDer::Pkcs8(key.into()))
}

/// What an `EncryptedPrivateKeyInfo` says (RFC 5958 and 8018).
struct Sealed<'a> {
    prf: pbkdf2::Algorithm,
    salt: &'a [u8],
    rounds: NonZeroU32,
    cipher: Cipher,
    iv: &'a [u8],
    data: &'a [u8],
}

#[derive(Clone, Copy)]
enum Cipher {
    Aes128,
    Aes192,
    Aes256,
    TripleDes,
}

impl Cipher {
    /// Bytes of the key and of a block.
    fn sizes(self) -> (usize, usize) {
        match self {
            Self::Aes128 => (16, 16),
            Self::Aes192 => (24, 16),
            Self::Aes256 => (32, 16),
            Self::TripleDes => (24, 8),
        }
    }
}

const SEQUENCE: u8 = 0x30;
const OCTETS: u8 = 0x04;
const NUMBER: u8 = 0x02;
const NAME: u8 = 0x06;

/// Takes the next value, which must have this tag, off the front.
fn take<'a>(from: &mut &'a [u8], tag: u8) -> Option<&'a [u8]> {
    let [found, first, rest @ ..] = *from else {
        return None;
    };
    if *found != tag {
        return None;
    }
    let (length, rest) = match *first {
        short @ 0..=0x7f => (usize::from(short), rest),
        long @ 0x81..=0x83 => {
            let (bytes, rest) = rest.split_at_checked(usize::from(long - 0x80))?;
            let length = bytes.iter().fold(0, |sum, &b| sum << 8 | usize::from(b));
            (length, rest)
        }
        _ => return None,
    };
    let (value, rest) = rest.split_at_checked(length)?;
    *from = rest;
    Some(value)
}

impl<'a> Sealed<'a> {
    fn read(der: &'a [u8]) -> Result<Self, &'static str> {
        let mut all = der;
        let mut info = take(&mut all, SEQUENCE).ok_or(UNREADABLE)?;
        let mut how = take(&mut info, SEQUENCE).ok_or(UNREADABLE)?;
        let data = take(&mut info, OCTETS).ok_or(UNREADABLE)?;
        if !all.is_empty() || !info.is_empty() || data.is_empty() {
            return Err(UNREADABLE);
        }
        // PBES2, with PBKDF2 and a cipher in CBC.
        if take(&mut how, NAME) != Some(b"\x2a\x86\x48\x86\xf7\x0d\x01\x05\x0d") {
            return Err(FORM);
        }
        let mut both = take(&mut how, SEQUENCE).ok_or(UNREADABLE)?;
        let mut derive = take(&mut both, SEQUENCE).ok_or(UNREADABLE)?;
        let mut with_cipher = take(&mut both, SEQUENCE).ok_or(UNREADABLE)?;
        if take(&mut derive, NAME) != Some(b"\x2a\x86\x48\x86\xf7\x0d\x01\x05\x0c") {
            return Err(FORM);
        }
        let mut with = take(&mut derive, SEQUENCE).ok_or(UNREADABLE)?;
        let salt = take(&mut with, OCTETS).ok_or(UNREADABLE)?;
        let rounds = take(&mut with, NUMBER).ok_or(UNREADABLE)?;
        // Positive, and small enough to add up.
        if rounds.len() > 4 || rounds.first().is_none_or(|&b| b >= 0x80) {
            return Err(UNREADABLE);
        }
        let rounds = rounds.iter().fold(0, |sum, &b| sum << 8 | u32::from(b));
        let rounds = NonZeroU32::new(rounds).ok_or(UNREADABLE)?;
        if rounds.get() > ROUNDS {
            return Err("--tls-key asks for more than 10000000 rounds");
        }
        // The length of the key, which the cipher says too.
        let _ = take(&mut with, NUMBER);
        let mut prf = pbkdf2::PBKDF2_HMAC_SHA1;
        if !with.is_empty() {
            let mut said = take(&mut with, SEQUENCE).ok_or(UNREADABLE)?;
            prf = match take(&mut said, NAME).ok_or(UNREADABLE)? {
                b"\x2a\x86\x48\x86\xf7\x0d\x02\x07" => pbkdf2::PBKDF2_HMAC_SHA1,
                b"\x2a\x86\x48\x86\xf7\x0d\x02\x09" => pbkdf2::PBKDF2_HMAC_SHA256,
                b"\x2a\x86\x48\x86\xf7\x0d\x02\x0a" => pbkdf2::PBKDF2_HMAC_SHA384,
                b"\x2a\x86\x48\x86\xf7\x0d\x02\x0b" => pbkdf2::PBKDF2_HMAC_SHA512,
                _ => return Err(FORM),
            };
        }
        let cipher = match take(&mut with_cipher, NAME).ok_or(UNREADABLE)? {
            b"\x60\x86\x48\x01\x65\x03\x04\x01\x02" => Cipher::Aes128,
            b"\x60\x86\x48\x01\x65\x03\x04\x01\x16" => Cipher::Aes192,
            b"\x60\x86\x48\x01\x65\x03\x04\x01\x2a" => Cipher::Aes256,
            b"\x2a\x86\x48\x86\xf7\x0d\x03\x07" => Cipher::TripleDes,
            _ => return Err(FORM),
        };
        let iv = take(&mut with_cipher, OCTETS).ok_or(UNREADABLE)?;
        let (_, block) = cipher.sizes();
        if iv.len() != block || data.len() % block != 0 {
            return Err(UNREADABLE);
        }
        Ok(Self {
            prf,
            salt,
            rounds,
            cipher,
            iv,
            data,
        })
    }

    /// Nothing when the password is not the one, or the data was changed.
    fn open(&self, password: &[u8]) -> Option<Vec<u8>> {
        let mut key = [0; 32];
        let key = &mut key[..self.cipher.sizes().0];
        pbkdf2::derive(self.prf, self.rounds, self.salt, password, key);
        let mut data = self.data.to_vec();
        let plain = match self.cipher {
            Cipher::Aes128 => decrypt::<cbc::Decryptor<aes::Aes128>>(key, self.iv, &mut data),
            Cipher::Aes192 => decrypt::<cbc::Decryptor<aes::Aes192>>(key, self.iv, &mut data),
            Cipher::Aes256 => decrypt::<cbc::Decryptor<aes::Aes256>>(key, self.iv, &mut data),
            Cipher::TripleDes => decrypt::<cbc::Decryptor<des::TdesEde3>>(key, self.iv, &mut data),
        }?;
        // Another password can end in what looks like padding. A key is one
        // sequence and nothing else.
        let mut rest = &data[..plain];
        take(&mut rest, SEQUENCE)?;
        if !rest.is_empty() {
            return None;
        }
        data.truncate(plain);
        Some(data)
    }
}

/// The length of what stands before the padding.
fn decrypt<C: KeyIvInit + BlockDecryptMut>(
    key: &[u8],
    iv: &[u8],
    data: &mut [u8],
) -> Option<usize> {
    let cipher = C::new_from_slices(key, iv).ok()?;
    Some(cipher.decrypt_padded_mut::<Pkcs7>(data).ok()?.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One value: its tag, its length and its bytes.
    fn value(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
        let body = parts.concat();
        let length = u16::try_from(body.len()).unwrap().to_be_bytes();
        [&[tag, 0x82], &length[..], &body].concat()
    }

    fn info(rounds: &[u8], iv: usize, data: usize) -> Vec<u8> {
        let derive = value(
            SEQUENCE,
            &[
                &value(NAME, &[b"\x2a\x86\x48\x86\xf7\x0d\x01\x05\x0c"]),
                &value(
                    SEQUENCE,
                    &[&value(OCTETS, &[&[1; 8]]), &value(NUMBER, &[rounds])],
                ),
            ],
        );
        let cipher = value(
            SEQUENCE,
            &[
                &value(NAME, &[b"\x60\x86\x48\x01\x65\x03\x04\x01\x2a"]),
                &value(OCTETS, &[&vec![2; iv]]),
            ],
        );
        let how = value(
            SEQUENCE,
            &[
                &value(NAME, &[b"\x2a\x86\x48\x86\xf7\x0d\x01\x05\x0d"]),
                &value(SEQUENCE, &[&derive, &cipher]),
            ],
        );
        value(SEQUENCE, &[&how, &value(OCTETS, &[&vec![3; data]])])
    }

    #[test]
    fn a_file_cannot_ask_for_too_much() {
        let read = |rounds: &[u8], iv, data| Sealed::read(&info(rounds, iv, data)).map(drop);
        assert_eq!(read(&[8, 0], 16, 32), Ok(()));
        // 10000000 rounds pass, one more does not.
        assert_eq!(read(&[0, 0x98, 0x96, 0x80], 16, 32), Ok(()));
        let more = read(&[0, 0x98, 0x96, 0x81], 16, 32).unwrap_err();
        assert!(more.contains("rounds"), "{more}");
        for (rounds, iv, data) in [
            (&[0][..], 16, 32),
            (&[0x80], 16, 32),
            (&[1, 0, 0, 0, 0], 16, 32),
            (&[8, 0], 8, 32),
            (&[8, 0], 16, 0),
            (&[8, 0], 16, 31),
        ] {
            assert_eq!(
                read(rounds, iv, data),
                Err(UNREADABLE),
                "{rounds:?} {iv} {data}"
            );
        }
    }

    #[test]
    fn broken_data_is_refused_without_a_password() {
        let whole = info(&[8, 0], 16, 32);
        let asked = || panic!("no password is asked for");
        for end in 0..whole.len() {
            assert!(Sealed::read(&whole[..end]).is_err(), "{end}");
        }
        for text in [
            &b""[..],
            b"not a key",
            b"\xff\xfe",
            b"-----BEGIN ENCRYPTED PRIVATE KEY-----\n!!!\n-----END ENCRYPTED PRIVATE KEY-----\n",
            b"-----BEGIN ENCRYPTED PRIVATE KEY-----\nMAA=\n-----END ENCRYPTED PRIVATE KEY-----\n",
            b"-----BEGIN ENCRYPTED PRIVATE KEY-----\n",
        ] {
            assert_eq!(open(text, asked).unwrap_err(), UNREADABLE);
        }
    }
}
