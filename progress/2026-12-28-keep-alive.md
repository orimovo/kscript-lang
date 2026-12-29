# Keep-alive in the server (06-079)

`kscript serve` and built programs take further requests from one connection. The rules and limits are in [connections that stay open](../docs/processes.md#connections-that-stay-open).

Checked: `cargo test --test it sockets::` with the `host` and `ide` features (two new cases: what is reused and what closes, and the HTTPS front), clippy with and without features, and the full suite on Linux.

Not checked: Windows and macOS beyond CI, load with many waiting connections (`tools/soak.py`), and a real proxy that reuses connections to the server.
