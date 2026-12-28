# The editor server without the formatter

`kscript/holes` is only there with the `fmt` feature, so that a build with `lsp` alone compiles again (the libraries desktop jobs build that way).

Checked: `cargo build --features host,fast-build,lsp --bin kscript`, before and after.
