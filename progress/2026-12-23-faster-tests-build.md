# Faster test builds and test runs

| Change | Why |
|---|---|
| All `tests/*.rs` are modules of one binary, `it` (`tests/main.rs`) | 126 binaries were recompiled and relinked after any change under `src` |
| `build.rs` compiles the embedded runtime templates in parallel | It took 16s of a 40s rebuild |
| `tools/check.py` | A test file left out of `tests/main.rs`, a gated `mod` line, a filtered full run or a filter naming no module now fails |

Run one file's tests with `cargo test --test it copy::`.

⚠️ `compatibility.yml` now runs its tests with nextest, as CI does. Under plain `cargo test` the timed tests compete with every other test: one full run failed `parallel_reads::host::a_failure_or_a_deadline_does_not_wait_for_reads_in_flight` (1621 of 1622 passed), which then passed alone three times. It also failed under load on unchanged `main`.

## Measured

Apple Silicon, 15 cores, Rust 1.91.1, all features, `CARGO_PROFILE_DEV_DEBUG=0`. Wall time. Other sessions shared the machine.

| | Before (`2fc9e524`) | After |
|---|---|---|
| Clean test build | 31.6s | 18.2s |
| Rebuild after one line in `src/values.rs` (3 runs) | 21.8 to 23.1s | 9.9 to 10.6s |
| `cargo nextest run` (1 run) | 227s | 134s |
| Clean release, minimal | 30.1s | 29.8s |
| Clean release, all features | 63.8s | 59.6s |

- Test lists match by module and name: 1622 all features, 936 default, 341 parallel-exec, 9 formatter.
- The seven embedded templates were byte-identical to the serial build (debug, macOS).

## CI

Frontend step time, mean of the successful shards. Before: `main` at `2c87ce2f`. After: this change's first PR run. One run each.

| Runner | Whole job | Default tests | Catalogue tests | All-features tests |
|---|---|---|---|---|
| ubuntu-24.04 | 280s to 217s | 99s to 86s | 66s to 38s | 69s to 53s |
| windows-2022 | 413s to 273s | 174s to 117s | 67s to 42s | 103s to 66s |
| macos-15 | 350s to 236s | 144s to 106s | 56s to 39s | 98s to 67s |

Release build jobs did not clearly change.

## Tried and left out

| Option | Result |
|---|---|
| `opt-level = 1` for the dev profile | Clean build CPU 70s to 236s, test run no faster |
| `debug = "line-tables-only"` | About 2s off a clean build, nothing off rebuilds |

## Local macOS tip

macOS checks each newly built program on first launch, one at a time: 20 at once took 1.83s, then 0.02s. Tests that build applications pay this. Adding your terminal under System Settings, Privacy & Security, Developer Tools should remove it (not measured).
