# Linux performance of KScript 0.1.4

On a dedicated 16-vCPU AMD EPYC 9354 Linux x64 machine, [aad6c7d](https://github.com/orimovo/kscript-lang/commit/aad6c7d00af6ed37a616110928408bbeadd95200) led Go in all 14 process comparisons by median and p95 in **both** series. The VM and standalone executable also used less peak memory at the median in all seven workloads. Go built each of the seven programs faster with ordinary one-shot builds. The new KScript build session took less time for changes to integer operands in one typed program. Go retained its lead for changes to the program structure.

These are measurements of small programs on warm filesystems. They do not establish how a whole API, website or long-running service performs. See the [0.1.3 report](performance-2026-12-15.md) for earlier HTTP measurements. The [raw data](../evidence/2026-12-15/preview4/epyc.json) includes executable and source hashes, 49 budget results and per-process samples. The toolchains were Rust 1.91.1, Go 1.27.5, PHP 8.5.4 with `-n` and Python 3.14.4.

## Public release cross-check

A third 30-round run used the exact `kscript` executable from the [published Linux x64 production ZIP](https://github.com/orimovo/kscript-lang/releases/tag/v0.1.4). The [additional data](../evidence/2026-12-15/preview4/published.json) records the published binary digest separately from the two local builds of the same commit on the benchmark host. All 14 process medians, 14 p95s, 14 median peak memory comparisons and seven stripped size comparisons again favoured KScript.

| Public binary on this machine | KScript | Go |
| --- | ---: | ---: |
| Standalone startup median | 0.923 ms | 2.985 ms |
| Standalone startup p95 | 1.282 ms | 3.941 ms |
| Standalone startup median peak RSS | 392 KiB | 1,980 KiB |
| First typed build in session | 2,541 ms | 201 ms |
| Typed operand edit median | 86.6 ms | 207.6 ms |
| Typed structural edit | 2,602 ms | 222 ms |

Go led in all seven one-shot builds. The first and structural session requests also favoured Go. These nine gaps remain in the [nightly review](performance.md#check-for-gaps-beyond-process-medians).

## Process time

Each cell gives series A / B in milliseconds. The [runner](../benchmarks/agent.py) alternates engines and verifies output on each launch. Each series covers 30 fresh processes per engine and workload, plus preflights. KScript VM includes reading and compiling source and writing the JSON result. Go and standalone KScript use prebuilt executables. Both KScript paths use static Linux x64 builds. The development CLI and the ordinary GNU application target were outside this comparison.

The two square sums and periodic text have exploitable structure. The recurrence and varying-index cases exercise different paths. The type workload checks 10,000 IDs and a small repeating set of usernames with ten uses per record. It benefits from [bounded loop optimizations](performance.md#limits-on-loop-optimizations).

### Median

| Workload | VM | Standalone | Go |
| --- | ---: | ---: | ---: |
| Startup | 1.284 / 1.253 | 1.057 / 0.980 | 2.978 / 3.105 |
| Squares, 100k | 1.411 / 1.491 | 1.030 / 1.049 | 3.152 / 2.955 |
| Squares, 1M | 1.573 / 1.516 | 0.970 / 1.005 | 3.637 / 3.271 |
| Periodic text | 1.640 / 1.568 | 1.258 / 1.052 | 5.482 / 4.975 |
| Integer recurrence | 1.912 / 1.762 | 1.565 / 1.565 | 3.430 / 3.439 |
| Varying text | 2.444 / 2.392 | 3.000 / 2.836 | 5.450 / 5.091 |
| ID and username | 1.641 / 1.727 | 4.519 / 4.944 | 5.451 / 5.585 |

### 95th percentile

| Workload | VM | Standalone | Go |
| --- | ---: | ---: | ---: |
| Startup | 1.606 / 1.740 | 1.589 / 1.369 | 3.955 / 4.522 |
| Squares, 100k | 2.173 / 2.578 | 1.547 / 1.273 | 4.261 / 4.094 |
| Squares, 1M | 2.030 / 1.809 | 1.310 / 1.361 | 5.205 / 4.258 |
| Periodic text | 2.521 / 2.456 | 2.135 / 1.410 | 7.150 / 6.950 |
| Integer recurrence | 2.307 / 2.249 | 1.988 / 1.952 | 4.374 / 4.131 |
| Varying text | 3.245 / 3.133 | 3.735 / 3.600 | 6.639 / 6.205 |
| ID and username | 2.573 / 2.854 | 5.371 / 5.610 | 6.946 / 6.906 |

## Peak resident memory and deployable application size

A [separate pass](../benchmarks/footprint.py) used GNU time to measure each child process. Columns give the median peak in KiB for 30 launches. Both application sizes are stripped. The production CLI itself was 1,970,904 bytes. It can run any source file supported by that profile. Standalone executables contain only the support needed for their program.

| Workload | VM KiB | Standalone KiB | Go KiB | Standalone bytes | Go bytes |
| --- | ---: | ---: | ---: | ---: | ---: |
| Startup | 1600 | 392 | 1980 | 527,744 | 1,515,680 |
| Squares, 100k | 1660 | 612 | 1980 | 859,168 | 1,515,680 |
| Squares, 1M | 1658 | 616 | 2044 | 859,168 | 1,515,680 |
| Periodic text | 1710 | 626 | 1988 | 869,984 | 1,523,872 |
| Integer recurrence | 1600 | 616 | 1980 | 860,768 | 1,515,680 |
| Varying text | 1732 | 630 | 1988 | 873,952 | 1,523,872 |
| ID and username | 1744 | 636 | 2268 | 887,712 | 1,548,448 |

## Native builds

The ordinary `kscript build` recompiled the typed program in 2,386 / 2,677 ms. Go took 213 / 224 ms. Both one-shot observations include linking.

The [session probe](../benchmarks/build/session.py) changed the ID offset five times and verified the changed checksums. The last edit doubled the output, forcing new generated code. KScript kept a single session open, with one private native archive. Go ran a regular build for each case with its package cache. Both created a fresh executable per edit. The first build includes KScript process startup. Each series has one first build and one structural change. Only the middle row shows a build median.

| Build time in ms | KScript A / B | Go A / B |
| --- | ---: | ---: |
| First in session | 2,769 / 2,821 | 233 / 226 |
| Five operand edits | 101 / 115 | 233 / 242 |
| Structural change | 2,717 / 2,744 | 271 / 214 |

The edited executables ran in 5.45 / 5.25 ms at the median, against 5.90 / 6.05 ms for Go. The initial cost matters. Five small changes did not recover it. Use [build sessions](compiler.md#native-build-sessions) for repeated edits, and measure your own change mix.

## Separate embedded VM experiment

The [research probe](../benchmarks/build/image.py) compiled the current Rust VM once as a temporary library, then linked the compiler’s checked instructions into a standalone executable. The program runs through the VM. This experiment is outside the released CLI and covers only the typed workload. The two runtime builds cost 3,108 / 2,882 ms. With that library available, five distinct output expressions took 171 / 171 ms at the median to build versus 275 / 269 ms for Go. The corresponding processes took 1.36 / 1.24 ms versus 6.31 / 6.32 ms for Go. A first build that includes the runtime still loses. A production design would need to generate from the internal instruction types, verify the runtime for each Rust version and target, handle host calls and test full diagnostic parity.

## Why static builds now fit the limits

The [formatter changes](https://github.com/orimovo/kscript-lang/commit/4468821) write short decimal values directly, copy small text fragments in fixed widths and recycle one cleared buffer of up to 128 bytes per thread after the last reference drops. Across [30 alternating before-and-after pairs](../evidence/2026-12-15/preview4/formatting.json) on the development machine, static VM interpolation fell from 60.81 to 16.44 ms at the median. Mixed formatting fell from 20.62 to 6.42 ms. Native interpolation fell from 48.12 to 13.54 ms. The first GNU series improved at the median and had a higher interpolation p95. A repeat improved both. The existing timing, allocation and size ceilings stayed unchanged.

## Reproduce

Use a clean checkout of the release for the first command. The last two commands use the additional research code and archived results in this checkout. The research command uses the release CLI and the same runtime sources.

```sh
sh benchmarks/build/musl.sh
python3 -B benchmarks/build/image.py --kscript target/x86_64-unknown-linux-musl/release/kscript
python3 -B evidence/2026-12-15/preview4/verify.py
```

The Linux runner needs the Rust musl target, GNU time, Python, Go and PHP. The offline verifier needs only Python and the checked-in files.
