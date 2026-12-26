# Which package has the host calls of a test

| Rule | Detail |
| --- | --- |
| `kscript/test-app` and `kscript/clock` | Their host calls belong to the package of that name that the application declares in `kscript.json`, or to the library itself in its own test |
| A project that imports them through `kscript lib add` | Nothing to do: `lib add` declares what a library needs |

Check: `cargo test --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -- test_app:: clock_env::`
