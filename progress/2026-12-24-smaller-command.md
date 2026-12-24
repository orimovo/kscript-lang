# The production command is 299,000 bytes smaller on musl and 616,000 on glibc

Unreleased. [Where the bytes were and what each step gave](../docs/performance.md#one-copy-of-the-same-code). The limit of 3,000,000 and its check did not change.

| Production CLI, measured by CI | main `c1fe23cd` | `aa10f754` | Change | Left |
| --- | ---: | ---: | ---: | ---: |
| Linux x86-64 glibc | 2,996,584 | 2,380,264 | −616,320 | 619,736 |
| Linux x86-64 musl | 2,845,088 | 2,546,096 | −298,992 | 453,904 |

| Where the bytes were (musl, `7422d7b5`, 2,825,100 in all) | Bytes |
| --- | ---: |
| Machine code | 2,311,813 |
| – of `kscript` itself | 1,642,581 |
| – of `core`, `alloc`, `std` and `hashbrown`, mostly copies for each type | 555,420 |
| Text and tables | 270,064 |
| Addresses to correct at startup, and what they point to | 240,976 |
| Only on glibc: the reader of debug information and more addresses | about 155,000 |

`kscript test`, its reports, its request to an app and its temporary data were already left out of production. What [project tests](2026-12-24-project-tests.md) added to production is the checks of the locks (`locks.rs`, 73,539 bytes of machine code with its copies of maps and sorts). The shared maps and `json!` took most of the copies out.

| ⚠️ Behaviour changes | Who notices |
| --- | --- |
| A panic in a glibc release build prints no trace, also with debug information | Whoever sets `RUST_BACKTRACE=full`: one line with an address and no name is gone. The message, the place and the exit status are the same |
| Releases for Linux x86-64, musl too, are linked with the LLD of the Rust toolchain | Whoever builds with a toolchain that has none gets the old linker and a larger file |

| What is waiting, each merged on `aa10f754` alone, local builds | musl | glibc |
| --- | ---: | ---: |
| `feat/script-arguments` | merged already | |
| `feat/settings` at `f14cfcac` | +17,216 | +16,232 |
| `feat/binary-data` at `c174bb95` | +7,016 | +6,880 |
| `feat/typed-forms` at `1a3c9705` | +55,352 | +54,416 |
| Together | +79,584 | +77,528 |

All of them fit: about 374,000 bytes stay free on musl and 542,000 on glibc.

| Merge conflicts to expect | What to keep |
| --- | --- |
| `use` lines with `serde_json::{Value, json}` or `std::collections` | `crate::json::json` and `crate::maps` |
| `feat/settings`: `in_order` and `sort_unstable` in `compiler.rs`, `exposure.rs`, `instances.rs` and `suggest.rs` | `maps::sort`, which is 8,700 bytes smaller |
| `feat/typed-forms`: no conflict, but two new `sort_unstable` | `maps::sort` saves about 6,500 bytes there |

| Checks | Result |
| --- | --- |
| Full run on Linux, macOS and Windows at `aa10f754` (run 51635066582) | Passed |
| `src/maps/tests.rs`: 36,000 random steps against the maps of the standard library, ranges, sets, sorting | Passed |
| `src/json/tests.rs`: the same input through both macros | Passed |
| `cargo clippy` with `--all-targets --all-features` | Clean |
| A program that panics in a glibc release build (ARM64): index, thread, `catch_unwind` and stack overflow, each with `RUST_BACKTRACE` unset, `1` and `full` | Equal before and after, except for that line |
| Startup and `check` on a Mac, 21 alternating runs of six cases | 0.96 to 1.01 of the time before |
| A file with 16,875 structs | ⚠️ 0.86 s instead of 0.77 s |

Not done: an independent security review. [SIZE-1](../SCRATCHPAD.md) says what to look at.
