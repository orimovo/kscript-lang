# Two long route tests after the merge

| Test | Cause | Fix |
| --- | --- | --- |
| `docs_drift` examples | The `->timeout` example needs routes 0.6.0-rc.25; the pinned catalogue holds 0.6.0-rc.22 | `NEWER_SPELLING`: that example waits for rc.25, the other routes examples are still checked |
| `long_routes` 503 on a slow runner | The test asked for the long place right after the answer; the worker gives it back a little later | The test asks again for up to 5 s while it hears 503 |

No change to the host or compiler.

```sh
cargo test --locked --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -- long_routes:: docs_drift:: docs::
```

39 passed on macOS arm64, with `KSCRIPT_CATALOG` naming a catalogue built from `catalog/755.1`.
