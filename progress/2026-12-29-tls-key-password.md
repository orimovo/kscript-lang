# A TLS key with a password

Parity row 15-080. `kscript serve --tls-key` of the developer CLI reads a key
with a password. The password is `KSCRIPT_TLS_KEY_PASSWORD`, of the shell or of
a `.env` file of the project; there is no flag for it, and no message holds it. A `.env` file or password line
that cannot be read is named.
The rule is in [the security guide](../docs/security.md), the code in
`src/tls_key.rs`.

Read: PKCS#8 with PBKDF2 (SHA-1, 256, 384, 512) and AES-128, 192 or 256 in CBC,
or 3DES, which `openssl req` of OpenSSL 3.0 writes. Refused: the `Proc-Type`
form and scrypt. A key without a password is read as before.

New dependencies of the `ide` feature only: `aes`, `cbc` and `des` (with
`cipher`, `inout`, `block-padding`); `ring` was in the tree. The production CLI
does not have this code. A release build of the developer CLI grew by 30,632
bytes (10,203,000 to 10,233,632, Linux x86-64, features
`ide,host,lsp,docs,fmt,css,testing`).

Check: `cargo test --features ide --test it -- tls_key`. It makes its keys and
password with `openssl` at each run, also holds crafted files to the limits, and
is Unix only.

Not tested: Windows, and keys written by LibreSSL (macOS runs the test).
