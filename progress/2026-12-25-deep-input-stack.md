# Deep input on Windows ends with an error again

`shell::odd_input_is_an_error_and_no_end` overflowed the main thread on Windows in [the optimised run](https://github.com/orimovo/kscript-lang/actions/runs/51761188646). Only an unoptimised `kscript` did.

## Cause

The parser and the checker recurse and stop at 48 levels. Windows gives the main thread 1 MiB, Linux and macOS 8 MiB. Rust 1.95 ([#365](https://github.com/orimovo/kscript-lang/pull/365)) makes these frames about a tenth larger. No source change did: `cedb6298` needs the same as `main` when both use 1.95.

Smallest main stack for `kscript shell`, unoptimised, macOS arm64, 5000 levels of input:

| Nested | Rust 1.91.1 (`cedb6298`) | Rust 1.95 (`cedb6298` and `main`) |
| --- | ---: | ---: |
| lists | 992 KB | 1,088 KB |
| blocks | 1,744 KB | 1,872 KB |
| functions | 2,240 KB | 2,416 KB |

So blocks and functions overflowed on Windows before, and no test had them. At 46 levels, the deepest accepted, a constructor needs 2,448 KB. The optimised command needs at most 336 KB.

## Repair

[build.rs](../build.rs) reserves 8 MiB for the main thread of each Windows binary. It is a number in the file header: no code and no memory.

| Not chosen | Why |
| --- | --- |
| A lower depth limit | It would refuse programs that the released command runs |
| Smaller frames | The parser and the checker would need less than half, and the next compiler release can undo it |
| Work on a thread with a large stack | A window on macOS belongs to the main thread |

## Checks

| Check | Result |
| --- | --- |
| `cargo test --test it deep_input` with `RUSTFLAGS="-Clink-arg=-Wl,-stack_size,0x100000"` (1 MiB, as on Windows) | Failed: `thread 'main' has overflowed its stack` |
| The same without the flag (8 MiB) | Passed |
| `shell::odd_input` with `--features host,ide` | Passed |
| The build script with a Windows target | Prints `/STACK:8388608` (msvc) and `-Wl,--stack,8388608` (gnu) |
| Windows itself | Not run here: `compatibility.yml` on the branch |
