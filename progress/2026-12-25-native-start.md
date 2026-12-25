# The start of a program built with `--native`

The nightly `growth` job was red since 24 December: `--native` programs took 24% more instructions to start than the baseline, and 10% is allowed. It is green again without a change to the baseline, a limit or the list of what is measured.

## Cause

| When | What | Start of the starter, Linux arm64 |
| --- | --- | ---: |
| `5f36371f`, 24 December, morning | already just over the limit on x64 (583,043 of 580,119) | 404,326 |
| `c1fe23cd` to `1682e93a` | small steps of many features | 423,149 to 429,092 |
| `962c530d` (349) | | 448,120 |
| `a3d81ae2` (346) | the library catalogue went from 560.1 to 576.1, and `kscript/http` has more types and functions | 497,421 |

The compiler of `a3d81ae2` with the old catalogue takes 447,843, so the last step is the catalogue alone. Three counts of one program differ by up to 9%, so only the last step is certain from one line.

Two things in the program grew with every type and every function of a library, used or not:

| Work at each start | Why | Now |
| --- | --- | --- |
| Building the type rules: a `String` for each field, each type and each name, and a map for each struct | The generated code made them with `to_owned` | They are data of the program. The start builds one list with a fixed entry for each rule |
| One relocation for each place that can panic: 4,377 of 6,199 | Rust writes down file, line and column of each `push`, index and addition in the generated code | These go through three small functions of the runtime, so a whole program has one place for each. 2,391 relocations are left |

## Figures

GitHub, Ubuntu 24.04 x64, `competition.yml`, job `growth`:

| | Baseline | Main `a3d81ae2`, run 51711252534 | Rules as data, run 51731747199 | Both, run 51735828158 | Limit |
| --- | ---: | ---: | ---: | ---: | ---: |
| Starter, start | 527,381 | 654,314 (+24.1%) | 592,262 (+12.3%) | 575,539 (+9.1%) | 580,119 |
| Issues, start | 522,158 | 641,224 (+22.8%) | 589,120 (+12.8%) | 571,834 (+9.5%) | 574,373 |
| Starter, bytes | 2,471,688 | 2,361,680 | 2,435,704 | 2,362,144 | 2,718,856 |
| Starter, own memory KiB | 344 | 348 | 336 | 308 | |

The second and third run have 357 as well, which main `a3d81ae2` did not, so the gain is a little larger than the difference. Requests take as many instructions as before.

| Linux arm64, this change against main `f1d25429` | Before | After |
| --- | ---: | ---: |
| Starter `--native`, start | 494,473 | 400,386 |
| Issues `--native`, start | 480,461 | 395,461 |
| Starter `--native`, bytes | 2,430,032 | 2,233,424 |
| Starter `--fast`, start | 583,503 | 581,707 |
| Issues `--fast`, start | 565,529 | 572,044 |
| `--fast`, bytes | 1,774,952 | 1,774,952 |

For `--fast` both differences are smaller than the spread of one program (10,000).

## What is left

Of 413,839 instructions on arm64, 219,070 are the system's loader, 143,800 its C library and 50,900 the program. The two that stand out are not ours: the loader looks up each function of three libraries, and Rust's start reads `/proc/self/maps` once (96,000).

The start is only 0.5 and 0.9 percentage points under the limit. A link with a static `libgcc` would save the loader one library. Not tried.

## Checks

| Check | Result |
| --- | --- |
| `cargo test --test it -- fast_build:: native_ refinements:: typed_forms:: private_fields:: echo:: closures vm_ perf:: ahead`, features of CI, macOS arm64 | 136 passed |
| `cargo test --bin kscript -- native` | 5 passed, with a new one that compares the lookup in the data with a map |
| One earlier run of `connect::locked_vm_and_native_enforce_framing_limits_and_grants` on a busy Mac | Failed once with a time-out of 5 seconds in its part without `--native`, then passed 3 of 3 |
| Windows | Not run by hand |
