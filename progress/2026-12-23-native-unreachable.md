# Native builds leave out unreachable functions

**23 December.** `--native` builds, sessions and `emit-rust` no longer write out functions the entry cannot reach, or the host modules only those use. [`reachable`](../src/prune.rs) is the walk the bundled runtime already used.

| Kept the same | How |
| --- | --- |
| `(function N, instruction M)` in a failure | Functions keep their original numbers. `--fast` still renumbers |
| Flags, grants and budgets | Start-up and the modules that read `--connect`, `--exec` and `--service` follow the whole program, unused calls included |
| Closures, block methods, `parallel` helpers | They count as reachable from where they are made |

Issues application, x64 musl: 48 → 26 functions, −27,136 bytes, or −22,432 with link-time optimization. The minimal x64 musl CLI grows by 1,280 bytes to 2,920,960. A program over the 16 MiB generated-source limit only because of unused functions now builds.

[Tests](../tests/native_unreachable.rs): `cargo test --locked --features host,fast-build --test native_unreachable`. Renumbering instead of skipping fails three of the five.
