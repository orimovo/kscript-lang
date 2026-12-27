# Compiler and Clippy warnings in every CI build

27 December, branch `fix/build-warnings`.

Items built without their callers now have the caller's `cfg`. One `allow` stays: `system::renew` has `#[cfg_attr(not(feature = "ide"), allow(dead_code))]`, because a built program calls it and is compiled without the CLI's features. Two `fetch_update` calls that end up in built programs are written as `compare_exchange` loops, because a rustc newer than the pinned one calls `fetch_update` deprecated.

Warnings before and after, `cargo clippy` with Rust 1.95.0:

| Build | Before | After |
| --- | ---: | ---: |
| default, all targets (also Windows and macOS targets) | 18 | 0 |
| default release, `--no-default-features` (also musl, macOS) | 10 | 0 |
| `fast-build`, `fmt` | 18 | 0 |
| `parallel-exec,host` | 15 | 0 |
| `host,fast-build`, release | 12 | 0 |
| `stats_alloc`, release | 10 | 0 |
| `ide` | 1 | 0 |
| `host,lsp,mcp,fmt,debug,ide` on Windows and macOS | 1 | 0 |
| `host,mcp,lsp,debug`, as kscript-libraries tests it | 1 | 0 |
| A program from `kscript build --native` on rustc 1.101 | 2 | 0 |
| All features, and `host,lsp,mcp,fmt,debug,ide,fast-build` | 0 | 0 |

`.github/workflows` is not changed. A gate that fails CI on a warning needs `RUSTFLAGS: -D warnings` on every build and test job, on all three systems, since a `cfg` warning shows on one and not another. Clippy with all features, which CI already runs with `-D warnings`, cannot see these: they are only in builds that leave a feature out. A clippy run for the default features and one for each feature set above would cover them. The output of the compiler run by `kscript build --native` would need a check of its own.
