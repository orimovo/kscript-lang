# serve --with-docs leaves the program its own words

`serve --with-docs` took `--docs-port N` out of the whole argument list, also after `--`. It now looks only before `--`, and `--` is not a port.

Check: `cargo test --features host,ide,docs --bin kscript docs_flags`.
