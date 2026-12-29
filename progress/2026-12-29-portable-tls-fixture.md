**29 December · Portable TLS fixture.** [macOS CI](https://github.com/orimovo/kscript-lang/actions/runs/52488768892/job/162381669525) stopped at `openssl rsa`. Reproduced with LibreSSL 3.3.6 once an explicit localhost extension gave the fixture a v3 certificate. LibreSSL writes the old encrypted RSA form by default and rejects `-traditional`. The test now checks the PEM header and encryption marker before verifying that the CLI refuses the file. All other acceptance and rejection cases remain.

Passed on macOS with OpenSSL 4.1.1 and LibreSSL 3.3.6 respectively.

```sh
cargo test --locked --features host,ide --test it -- tls_key::
PATH="$HOME/.cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin" cargo test --locked --features host,ide --test it -- tls_key::
```

`rustfmt --edition 2024 --check tests/tls_key.rs` passed. Hosted checks pending.
