# A visitor who left is no failed request

A served site logged `Request failed ... error=KS_IO at=kscript-http/src/index.kscript:804` when a client closed before its answer was out. It made `tests/file_uploads.py` in kscript-libraries fail now and then on macOS.

- `hostSend`, `hostSendFile` and ranged files now end quietly when the client has closed or reset. A failure of the program itself keeps its line.
- Every other write or close error is still `KS_IO`.
- Not covered: `kscript run --listen`, which answers one request on its own socket.

Check: `cargo test --features host,mcp,fmt,lsp,debug,ide,fast-build --bin kscript a_client_that_left`.
