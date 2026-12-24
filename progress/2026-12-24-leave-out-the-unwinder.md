# Musl release builds leave out the crash-trace reader

- The production CLI is 260,688 bytes smaller in CI: 2,995,088 to 2,734,400. A local build went from 2,992,152 to 2,728,968 (`x86_64-unknown-linux-musl`, `rust-lld`, `--no-default-features`).
- The standard library linked an unwinder and a reader of debug information to print a trace after a panic. That trace was already empty, since [release builds discard the tables](../docs/performance.md#trimming-the-cli-without-slowing-it).
- `meter` now names those functions and answers "no frames". Compared function by function, 205 names are gone and none is KScript's.
- Checked on Linux x64 under emulation with a small program, before and after: index error, panic in a thread, stack overflow and `catch_unwind`, each with `RUST_BACKTRACE` unset, `1` and `full`. Output and exit status were equal.
- An independent review repeated this on Linux arm64 without emulation, with GNU ld and `rust-lld`, and with fat, thin and no LTO. It also built real programs from a CLI with a panic put in. A `--fast` server ends with status 134 at the first request that panics, before and after. A `--native` server loses one worker for each, before and after.
- With one function missing from the list the link fails, but only names functions that are in it. [The guide](../docs/performance.md#trimming-the-cli-without-slowing-it) has the command that finds the missing one.
- Rust 1.91.1, 1.95.0 and 1.100.1 name the same functions for x86-64 and ARM64 in their sources. Only 1.91.1 was built.
- Not changed: glibc, macOS and Windows builds, debug builds, tests and `--native` programs.
