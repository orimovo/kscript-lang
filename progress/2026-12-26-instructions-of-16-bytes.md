# An instruction is 16 bytes

The libraries' `cost` check failed: the starter app's own memory went from 448 to 496 KiB (limit 492.8).

## Cause

- Measured on x64 runners, one commit at a time. Neither long routes (#454) nor the date types (#451) added it.
- Most of it came with a library catalogue raise (724.2, #398: 428 to 464 KiB, heap), then 755.1 (to 480 KiB).
- The starter holds 4,938 instructions for as long as it runs. Each was 32 bytes: 158,016 bytes, its largest block.

## Change

- `Op` holds two or more numbers as `u32`, which is what a built image already stores. It is 16 bytes, and a build fails if it grows.
- No change to the image format, to a limit or to the baseline.

## Checks

- `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- `cargo test --features host,ide,fast-build --bin kscript`
- `cargo test --features host,ide --test it`, the native, loop, parallel, add-on, own method, built file, closure, exception, record and fast build tests
- x64 memory: see the pull request
