# Three leftovers of libraries outside git

30 December 2026. A production build names every library without a path at once. `lib vendor --undo` removes `libraries/` when nothing is left in it. A build with the editor alone has no unused-code warning.

Checks: `cargo test --no-default-features --test it -- production_lines`, `cargo test --features host,ide,fast-build --bin kscript -- vendoring` and `RUSTFLAGS="-D warnings" cargo build --no-default-features --features lsp`.
