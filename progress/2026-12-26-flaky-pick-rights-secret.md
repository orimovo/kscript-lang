# The pin check in `pick_rights` no longer matches a temporary path

Tests only. `tests/pick_rights.rs` refused any output with `1234`, the value of the private pin. The temporary folder is named after the process id (`ks-program-12346-0`), so a test failed for some ids.

The pin is now `pin!1234`, and the check looks for that whole value. A temporary path has no `!`.

Check: `cargo test --locked --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -- pick_rights::`.
