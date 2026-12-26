# Which package has these host calls

| Rule | Detail |
| --- | --- |
| `kscript/test-app`, `kscript/clock` and `kscript/component` | Their host calls belong to the package of that name that the application declares in `kscript.json`, or to the library itself in its own test |
| A project that imports them | Declares them in `kscript.json`, as for any package |

Check: `cargo test --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -- test_app:: clock_env:: component`
