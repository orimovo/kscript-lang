# A release option for native builds

**23 December.** `kscript build FILE --out PATH --native --release` optimizes the final executable across the whole program. The default is unchanged. Sessions and `--fast` refuse it with `KS_USAGE`.

[Measured](../docs/performance.md#native-release-builds): 19.0% smaller, 18.5% longer to build, less build RAM. The minimal x64 musl CLI grows by 384 bytes to 2,920,064.

[Tests](../tests/native_release.rs): `cargo test --locked --test native_release`. Not measured: Windows and macOS build cost.
