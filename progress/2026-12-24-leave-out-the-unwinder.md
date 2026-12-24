# Musl release builds leave out the crash-trace reader

- The production CLI is 263,130 bytes smaller: 2,989,606 to 2,726,476 in memory (`x86_64-unknown-linux-musl`, `rust-lld`, `--no-default-features`).
- The standard library linked an unwinder and a reader of debug information to print a trace after a panic. That trace was already empty, since [release builds discard the tables](../docs/performance.md#trimming-the-cli-without-slowing-it).
- `meter` now names those functions and answers "no frames". Compared function by function, 202 are gone and none is KScript's.
- Checked on Linux x64 under emulation with a small program, before and after: index error, panic in a thread, stack overflow and `catch_unwind`, each with `RUST_BACKTRACE` unset, `1` and `full`. Output and exit status were equal.
- Not changed: glibc, macOS and Windows builds, debug builds and tests, which unwind.
