# An app refusal test no longer depends on what is released

| | |
| --- | --- |
| Fault | `own_program::an_app_is_refused_with_the_reason` expected no release for the current version. With 0.17.0 published it fetched the runtime and ended in `KS_WINDOW` |
| Change | That one case builds with `KSCRIPT_ENV=prod`, which fetches nothing |
| Check | `cargo test --features host,lsp,mcp,fmt,debug,ide,fast-build --test it own_program::an_app_is_` passes on macOS arm64 at version 0.17.0 |
| Still open | The release trial does not yet run the tests at a published version |
