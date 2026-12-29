# The production command is under 3,000,000 bytes again

**Change.** The standard library's sort had come back for eight kinds of item, against [the rule](../docs/performance.md#one-copy-of-the-same-code). `check` of a folder, the compiler's sorted name lists and three maps built with `collect` now use `maps::sort`, `maps::arrange` or one insertion at a time. `cli_bytes` goes from 3,005,432 to 2,971,888.

**Behaviour.** Unchanged by design. The stable sorts stay stable. The unstable ones sorted texts and numbers, where equal items do not differ. The maps keep the last value of a repeated key, as before.

| Production command, local builds on `7bae885`, Ubuntu 24.04, Rust 1.95.0, release flags | Before | After |
| --- | ---: | ---: |
| glibc | 3,005,288 | 2,971,824 (−33,464) |
| static musl | 2,956,792 | 2,923,192 (−33,600) |

The ceiling is what the budgets job of CI measured for glibc ([run](https://github.com/orimovo/kscript-lang/actions/runs/52456385931)): 2,971,888 bytes. The same run measured 2,923,256 for musl.

**How to find the next one.** Build with `CARGO_PROFILE_RELEASE_STRIP=none` and `RUSTFLAGS=-Csymbol-mangling-version=v0`, then search `nm -S -C --size-sort` for `slice::sort`. The names say which type and caller each copy belongs to.

**Checks.** `cargo test --features host,lsp --test it` for `lint`, `policy_block`, `error_origins`, `own_methods`, `route_literals`, `resource_routes`, `component_actions`, `error_names`, `typed_errors` and `cli`: 99 passed. Speed was not timed here: the budgets job of CI does that.
