# Test clients that read until the server closes

Keep-alive (parity 06-079) merged while its full CI run was failing in the attack cases and in `service_workers`. Those clients read a reply until the connection ends and sent no `Connection: close`, so each reply held them for the 3 s idle wait. That is past the limits they time.

`Site.get` and `Site.post` in `tests/attacks/attacks.py`, and the requests in `tests/service_workers.rs`, now ask the server to close. Cases that write their own bytes are unchanged, so they still meet kept connections. Server code is unchanged.

Check: `python3 -B tests/attacks/attacks.py target/release/kscript --targets build,vm,native` and `cargo test --test it service_workers`.
