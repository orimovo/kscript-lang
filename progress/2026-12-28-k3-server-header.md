# K3: headers for one environment

Milestone 0. Row 06-068 of [web](../plans/parity/http-web.md). Rule: [security](../docs/security.md). `environments.NAME.headers` replaces `http.headers` by name. It is in the compiler because it chooses what a program is compiled with. Needs the reviewed `kscript/http` 0.3.0-rc.10 or later.

```sh
cargo test --features host,mcp,lsp,debug,ide,fmt,fast-build,css --bin kscript -- modules
```
