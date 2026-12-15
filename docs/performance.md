# Performance and fair comparisons

[Plan](../README.md) · [Compiler](compiler.md) · [LLM evaluations](llm.md)

## Active Linux x64 budgets

`python3 -B tools/performance.py` builds two locked release binaries with the repository Rust toolchain. The [budget file](../benchmarks/budgets.json) sets ceilings for Ubuntu 24.04 x64. The [runner](../tools/performance.py) rejects missing metrics, invalid ceilings and incorrect output. The workflow shows raw timings in logs and totals in its job summary. An alternative file can be passed with `--budgets PATH` for local failure tests.

| Metric | Decision |
| --- | --- |
| Warm VM | One warmup and nine timed runs after compilation. Median ceilings in ms are 26 inline, 35 local, 35 imported, 55 interpolation, 18 mixed, 220 for the collection stress loop and 115 for the validated types workload. |
| Package overhead | Imported median divided by local median must be at most 1.30. Both execute 100,000 function calls with the same answer. This excludes module loading. |
| Standalone | Compile once. Warm up once, then time nine fresh processes including startup, stdout and exit. Median ceilings are 10 ms for the tiny loop, 32 ms for imported squares, 48 ms for interpolation and 115 ms for validated types. Each file must fit in 5,000,000 bytes. |
| VM heap | A separate build enables `stats_alloc` for one execution after compilation. Count allocations plus reallocations, and bytes requested including positive growth. Check each fixture against its own limits, including the shop. These totals measure allocation traffic. They do not measure peak live memory. |

Timing uses the normal release build with counters disabled. Confirm a first missed median with another round and use a third to break a tie. Two misses fail the metric. Never retry incorrect output, missing samples, allocation or file-size failures. CI ceilings allow for shared runners. Use the tighter investigation threshold below for controlled runs. Record evidence, owner and review date for any proposed relaxation. Peer performance is reported separately.

## Bounded interpolation

On 15 December 2026 we compared `c6265a59d8c505a2022e8b44905e043500348abf` with `1d3d6d0bdc98ddb79fb535d11acf6d0159d0079c`. The [simple fixture](../examples/bench/interpolate.kscript) formats 100,000 lines. The [mixed fixture](../examples/bench/mixed.kscript) formats 10,000 lines with integer, handle, email, duration, money, list and Unicode output. Only the final line is printed. No HTML escaping is performed.

| Workload | Median ms before → after | p95 ms before → after | Median paired elapsed change |
| --- | ---: | ---: | ---: |
| Simple VM | 45.01 → 23.24 | 46.78 → 24.11 | −48.2% |
| Simple native | 37.30 → 18.90 | 39.34 → 20.68 | −49.3% |
| Mixed VM | 12.94 → 7.15 | 19.71 → 8.96 | −45.0% |
| Mixed native | 13.33 → 7.15 | 15.42 → 11.80 | −46.3% |

Simple VM allocation calls fell from 1,300,006 to 400,006 and allocated bytes from 12,601,224 to 5,601,224. Mixed VM calls fell from 350,025 to 100,022 and bytes from 3,181,792 to 1,301,735. The [original isolated trial](../SUGGESTIONS.md#original-isolated-experiment) optimised fewer kinds of values and used different initial capacity. The timings cover the changes together.

Run the following from the current repository, with two clean source directories containing the revisions above. Set `BEFORE` and `AFTER` to their absolute paths. The [comparison script](../benchmarks/compare.py) alternates order over 30 pairs. Each VM observation is a median of nine after warmup. Native observations include process launch through exit. Builds are excluded. Heap counters come from separate instrumented executions.

```sh
for dir in "$BEFORE" "$AFTER"; do
    (cd "$dir" && cargo build --release --locked &&
        cargo build --release --locked --features stats_alloc --target-dir target/meter)
done
python3 -B benchmarks/compare.py "$BEFORE/target/release/kscript" "$AFTER/target/release/kscript" \
    --meters "$BEFORE/target/meter/release/kscript" "$AFTER/target/meter/release/kscript"
python3 -B evidence/2026-12-15/check_release.py
```

See [raw pairs and heap counts](../evidence/2026-12-15/formatter-pairs.json). The analysis script checks the saved medians and nearest-rank p95 against the observations. All measured outputs matched. No pairs were excluded.

## Reusing validated types

At [82d6acf](https://github.com/orimovo/kscript-lang/commit/82d6acf6b9ff3b8a3346878a67b18e11d5bd7a99), the [matched benchmark](../benchmarks/types/README.md) checks 10,000 company ID and handle pairs, consumes each ten times and verifies each normalised name. All six preflights and 180 timed runs printed the expected checksum of 501475000. The KScript control moves the conversions into the inner loop. The difference includes normalisation, binding and cleanup work.

| Engine | Median process ms | p95 process ms | One build with existing caches, ms |
| --- | ---: | ---: | ---: |
| Go 1.27.5 | 7.75 | 11.77 | 245 |
| PHP 8.4.22 CLI | 106.42 | 126.78 | Included in process |
| KScript VM, reuse | 64.90 | 77.18 | Included in process |
| KScript VM, repeated conversion | 97.04 | 119.50 | Included in process |
| KScript native, reuse | 66.41 | 77.92 | 2,144 |
| KScript native, repeated conversion | 97.55 | 120.11 | 2,284 |

For each backend, compare reuse with repeated conversion within each of 30 rotating rounds, then take the median percentage change. Reuse reduced elapsed time by **37.0% in the VM and 38.5% in the native executable**. Go finished fastest and built faster on this run. PHP CLI startup is included. These results cover a single process workload on a shared Linux x86-64 i9-11950H with Rust 1.91.1 and Python 3.14.4. Machine load varied. The build observations have one sample each. They cannot establish a compilation advantage or predict sustained API and UI latency.

Run `python3 -B benchmarks/types/run.py` after a locked release build with Go, PHP and Rust on PATH. The runner checks the positions of the validation instructions before measuring. Recompute the [saved observations](../evidence/2026-12-15/refinement-peers.json) with `python3 -B evidence/2026-12-15/check_release.py`. No timed runs were excluded from this comparison. Measure incremental and clean builds separately before setting a compiler throughput target. Future API and UI tests should check identical input sizes, validation errors, authorisation, throughput, tail latency and retained memory.

## Process comparison

The [peer runner](../benchmarks/peers/run.py) times 30 fresh processes per case with a warm filesystem cache. Each case gets one preflight. It rotates workloads and engines, checks every result and excludes builds. The VM includes loading, compilation and JSON output. Go and native KScript run prebuilt executables. PHP uses the installed CLI defaults. Startup prints zero. The other two cases call a square function in a loop, verify the sum and print it.

| Median / p95 ms | Startup | 100,000 calls | 1,000,000 calls |
| --- | ---: | ---: | ---: |
| Go 1.27.5 | 1.64 / 2.04 | 1.81 / 2.11 | 2.65 / 2.98 |
| PHP 8.4.22 | 50.84 / 53.85 | 53.52 / 64.87 | 77.46 / 90.51 |
| KScript VM | 1.40 / 1.54 | 14.03 / 18.72 | 127.04 / 133.65 |
| KScript native | 1.00 / 1.24 | 11.82 / 13.05 | 107.94 / 116.67 |

Both comparisons used Linux x86-64, Intel i9-11950H, Python 3.14.4, Rust 1.91.1, release builds with overflow checks, one process at a time on a shared development machine. The peer run used the same uninstrumented KScript binary as the formatter candidate. All 12 preflights and 360 timed outputs passed. An earlier exploratory peer run used the allocation counter build and is excluded from the release comparison. Check the [release samples and versions](../evidence/2026-12-15/release-peers.json) with `python3 -B evidence/2026-12-15/check_release.py`. Reproduce with `python3 -B benchmarks/peers/run.py --kscript "$AFTER/target/release/kscript"` with Go, PHP and rustc on PATH.

KScript had the lowest median startup here. Go led both square workloads. Both KScript modes trailed PHP at one million calls. The next experiment is to reduce stack traffic in checked integer loops and function calls. Power state and peak RSS were unmeasured. Other hosts, operating systems and web workloads need separate trials.

## Preliminary local observation on the original C# engine

Linux x86-64, existing [benchmark runner](https://github.com/orimovo/kscript/tree/master/benchmarks), best of three end-to-end processes including startup. The local .NET Release build reported 0.1.0 and was not tied to a verified release. The installed 0.48.0 CLI rejected three examples from the newer checkout. Go was unavailable. These observations motivate a reproducible baseline and cannot establish competitive rankings.

| Workload | Local KScript | PHP 8.4.22 CLI | Node.js |
| --- | ---: | ---: | ---: |
| Hello | 296 ms | 51 ms | 35 ms |
| Fibonacci | 839 ms | 120 ms | 45 ms |
| Integer loop | 446 ms | 184 ms | 151 ms |
| Maps | 968 ms | 135 ms | 185 ms |

## Measurement plan

1. Pin source and fixture revisions, compiler and runtime versions, dependencies, OS, CPU, memory, power settings and build flags. Include current released KScript on matching inputs, the candidate VM and native builds, Go, PHP, Node and appropriately configured Laravel. Record missing tools as unavailable.
2. Verify output, status, precision, error behaviour and side effects before timing. Use equivalent security settings. Separate build, cold process, warm steady state and long-running server results. Time compiler and installer overhead independently.
3. Run repeated interleaved rounds on dedicated machines, starting with 30 process samples. Report median, p95, spread, peak RSS, allocations and artifact bytes. For servers use a separate load generator, warm-up, fixed concurrency levels, throughput, p50/p95/p99 latency and error rate. Record raw results and commands.
4. Cover recursion, loops, strings, lists, maps, sieve, JSON, files, money, native validation, package resolution and compiler latency. Compare HTTP JSON, templates, database CRUD, authentication, upstream latency and the issue tracker. Separate minimal servers from framework comparisons.
5. Gate deterministic allocation and code-size budgets on PRs. Confirm timing regressions on dedicated hosts. Start investigation at a repeatable 10% regression exceeding normal variation. Require justification, reviewer and expiry for a budget change.

## Aspirations to validate

| Metric | Initial target |
| --- | --- |
| Native hello process | Median below 10 ms on each named reference host |
| Idle minimal CLI | Below 10 MiB resident memory with measurement method recorded |
| Native integer workload | Median runtime at most 1.2 times equivalent optimised Go |
| Web application | Compare sustained requests per second at equal p99 latency and error limits |
| Distribution | Standalone CLI executable without separately installed language runtime |

Publish results by platform and workload including losses. Revisit targets after baseline measurement. Security checks, numeric correctness and API behaviour remain enabled.
