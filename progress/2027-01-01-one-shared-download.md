# The download is a module of its own

2027-01-01. First half of the plan for one shared way to download.

`src/newest/download.rs` and its tests moved to `src/download.rs` and `src/download_tests.rs`.
Both files are unchanged: the same six environment names, host list, redirects, retries, limits
and reasons. Its callers name `download::get`. `src/releases.rs` and `src/update.sh` are unchanged.

Checked: `cargo clippy --all-targets --features ide` and `cargo test --features ide,host --bin kscript download::` (4 passed).

Correction: `kscript update` already used a certificate file that the person names, for the
library lists, the bundle and the services. Open then was only the tool itself, through
`releases.rs` and `update.sh`. The second half is in
`2027-01-01-own-downloads-take-proxy.md`.
