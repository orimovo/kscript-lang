# The production command is 280,000 bytes smaller on musl and 476,000 on glibc

Unreleased. [Where the bytes were and what each step gave](../docs/performance.md#one-copy-of-the-same-code). The limit of 3,000,000 and its check did not change.

| Production CLI, measured by CI | main `1c3323ea` | `0ebb4e21` | Change | Left |
| --- | ---: | ---: | ---: | ---: |
| Linux x86-64 glibc | 2,997,480 | 2,521,368 | −476,112 | 478,632 |
| Linux x86-64 musl | 2,845,088 | 2,565,488 | −279,600 | 434,512 |
| Linux ARM64 glibc, as released | 2,626,600 | 2,231,040 | −395,560 | 768,960 |

The developer command for Linux x86-64 went from 17,718,360 bytes at `c1fe23cd` to 16,944,736 at `239081cc`.

| Where the bytes were (musl, `7422d7b5`, 2,825,100 in all) | Bytes |
| --- | ---: |
| Machine code | 2,311,813 |
| – of `kscript` itself | 1,642,581 |
| – of `core`, `alloc`, `std` and `hashbrown`, mostly copies for each type | 555,420 |
| Text and tables | 270,064 |
| Addresses to correct at startup, and what they point to | 240,976 |
| Only on glibc: the reader of debug information and more addresses | about 155,000 |

`kscript test`, its reports, its request to an app and its temporary data were already left out of production. What [project tests](2026-12-24-project-tests.md) added to production is 73,539 bytes of machine code, mostly the checks of the locks and more copies of maps and sorts. The functions of `locks.rs` went from 57,129 to 44,714 bytes with the shared maps and `json!`.

| ⚠️ Behaviour changes | Who notices |
| --- | --- |
| A panic in a glibc release build prints no trace, also with debug information | Whoever sets `RUST_BACKTRACE=full`: one line with an address and no name is gone. The message, the place and the exit status are the same |
| Releases for Linux x86-64, musl too, are linked with the LLD of the Rust toolchain | Whoever builds with a toolchain that has none gets the old linker and a larger file |

| What is waiting, each merged on `b718339f` alone, local builds | musl | glibc |
| --- | ---: | ---: |
| `feat/script-arguments` | merged already | |
| `feat/settings` at `cb2c31e3` | +17,216 | +17,264 |
| `feat/binary-data` at `c174bb95` | +7,016 | +6,992 |
| `feat/typed-forms` at `6f779de3` | +50,176 | +50,176 |
| Together | +74,408 | +74,432 |

All of them fit: about 360,000 bytes stay free on musl and 404,000 on glibc.

| Merge conflicts to expect | What to keep |
| --- | --- |
| `use` lines with `serde_json::{Value, json}` or `std::collections` | `crate::json::json` and `crate::maps` |
| `feat/settings`: `in_order` and `sort_unstable` in `compiler.rs`, `exposure.rs`, `instances.rs` and `suggest.rs` | `maps::sort`, which is 8,700 bytes smaller |
| `feat/typed-forms`: no conflict, but two new `sort_unstable` | `maps::sort` saves about 6,500 bytes there |

| Checks | Result |
| --- | --- |
| Full run on Linux, macOS and Windows at `239081cc` (run 51637084231) | Passed. The runs after the review are below |
| `src/maps/tests.rs`: 36,000 random steps against the maps of the standard library, ranges, sets, sorting | Passed |
| `src/json/tests.rs`: the same input through both macros | Passed |
| `cargo clippy` with `--all-targets --all-features` | Clean |
| A program that panics in a glibc release build (ARM64): index, thread, `catch_unwind` and stack overflow, each with `RUST_BACKTRACE` unset, `1` and `full` | Equal before and after, except for that line |
| Startup and `check` on a Mac, 21 alternating runs of six cases | 0.96 to 1.01 of the time before |

## Independent review

24 December, by somebody who did not write the change. Compared: the commit it started from (`df41b018`) and the change with the fixes (`0afa2b12`).

| Found | Outcome |
| --- | --- |
| ⚠️ A `kscript.lock` of 4 MB with its names in falling order kept `kscript check` busy for minutes. Before the trim it was refused in 0.1 s. The editor reads locks with the same code | Fixed. `a_lock_with_very_many_names_in_falling_order_is_refused_at_once` |
| 60,000 texts in one `oneOf` rule took 30 times as long, declared errors 4.6 times, imported names 1.5 times, structs 1.2 times | Fixed, [times](../docs/performance.md#one-copy-of-the-same-code). `many_names_in_falling_order_take_no_longer_than_rising_ones` |
| No test made a release command abort on x86-64 | `tests/installer/debian12.sh` does it for both profiles, with glibc, musl and on ARM64 |
| Security: search times that a package can choose, checks that moved behind a feature, comparisons of function addresses, bytes of locks and diagnostics | Nothing lost. Hash maps take a random seed for each process |

The fixes cost 19,392 bytes on musl.

Full run at `0ebb4e21` (run 51650797276), Branch tests (run 51650787344) and the library tests with this branch (run 51650802199): passed.

| Same exit status, output and files, except `emit-rust`, which prints one changed line of `meter` | Runs |
| --- | ---: |
| Production command on a Mac, 22,321 programs, 12,000 of them damaged on purpose | 357,136 |
| Developer command on a Mac | 48,222 |
| Production command for x86-64 musl, emulated | 34,864 |
| Projects with packages, rights and locks, changed at random: `lock`, `tree`, `why`, `check`, `run`, `lib` | 11,144 |
| Nesting, long names and value limits | 3,453 |
| Every library and example of `kscript-libraries` at `d421df3` | 2,852 |
| `make`, `build`, `docs`, `help`, `explain`, the formatter | 1,108 |
| Language server: 800 sessions | 385,536 questions |
| Full disk, closed output, little memory, small stack, with every `RUST_BACKTRACE`, on x86-64 musl and ARM64 glibc. Only the trace line named above is gone | 768 |
| Built programs on a Mac and on ARM64 glibc | The same bytes as before |
