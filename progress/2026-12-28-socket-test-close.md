# Socket test waits on a kept connection

`tests/sockets.rs` `get` read to the end of the reply without `Connection: close`, so each call waited out the 3 s keep-alive. The hostile-client case then had under 1 s to spare and failed once on Windows. It now asks for the close.

Check: `cargo test --features=host,lsp,mcp,fmt,debug,ide,fast-build --test it sockets::` (9 passed, Linux only).
