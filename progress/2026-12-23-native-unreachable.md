# Native builds leave out unreachable functions

**23 December.** `--native` builds, sessions and `emit-rust` no longer write out functions the entry cannot reach. [`reachable`](../src/prune.rs) is the walk the bundled runtime already used. [`generate`](../src/native.rs) skips the rest.

| Kept the same | How |
| --- | --- |
| `(function N, instruction M)` in a failure | Functions keep their original numbers. `--fast` still renumbers |
| Flags, grants and budgets | Host modules and start-up follow the whole program, unused calls included |
| Closures, block methods, `parallel` helpers | They count as reachable from where they are made |

A program over the 16 MiB generated-source limit only because of unused functions now builds.

[Tests](../tests/native_unreachable.rs): `cargo test --locked --features host,fast-build --test native_unreachable`. Renumbering instead of skipping fails three of the five.
