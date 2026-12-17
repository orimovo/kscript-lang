# Performance and fair comparisons

[Plan](../README.md) · [Compiler](compiler.md) · [LLM evaluations](llm.md)

See the [16 December Linux comparison](performance-2026-12-16.md) for the latest compiler, paired regressions and HTTP results.

The Linux x64 production CLI and standalone apps built with `--target x86_64-unknown-linux-musl` use static linking. Reproduce the production checks, two process series, memory measurements and two edited-build series with `sh benchmarks/build/musl.sh`. Install the Rust target with `rustup target add x86_64-unknown-linux-musl` on the benchmark machine. See [build sessions](compiler.md#native-build-sessions) for cache limits.

The [0.1.5 report](performance-0.1.5.md) measures the developer CLI's default standalone builds, structural edits and the resulting applications against Go and the previous KScript backend. The [0.1.4 results](performance-0.1.4.md) cover native builds and the earlier VM experiment. Read the [0.1.3 measurements](performance-2026-12-15.md) for the two dedicated host series, hosted check, checked RAM and size measurements, build experiments and HTTP test.

## Typed route dispatch

Run `python3 -B libraries/kscript-routes/tests/bench.py /absolute/path/to/kscript` in the libraries checkout with an optimized host and fast-build CLI on Linux. The script compares 32 GET handlers with hand-written calls to the same selection and response functions. Both return the same distinct text for each path. Each measurement uses one loopback connection per request and records the median after 50 warmups and 1,000 checked requests. The listener runs with a single worker. Peak RSS includes startup.

Two shared-host Linux x64 runs on 16 December gave these ranges of medians in microseconds. Both standalone binaries measured 1,231,088 bytes. Peak RSS ranged from 6,948 to 7,072 KiB for the VM and 3,580 to 3,756 KiB for standalone.

| Backend | First direct | First block | Last direct | Last block |
| --- | ---: | ---: | ---: | ---: |
| VM | 94–130 | 91–178 | 133–254 | 136–192 |
| Standalone | 92–260 | 92–98 | 170–177 | 136 |

The last route still requires a linear scan. Host load varied substantially, so these observations do not establish equivalent latency. Recheck on a quiet host before using them as a deployment estimate.

## Pull request profiles

Open the **profile** job in [CI](../.github/workflows/ci.yml) for the comparison with the pull request's target commit. The candidate is the proposed merge. A merge group uses its base commit, a direct main push uses the previous tip and a release candidate uses the original main commit. One Linux x64 runner builds both CLIs with the candidate's Rust toolchain, release optimisations and debug line tables. The shipped binaries keep their usual stripping settings.

The [profiler](../tools/pr_profile.py) runs `check` and `run` on the same [mixed interpolation](../examples/bench/mixed.kscript) and [validated types](../benchmarks/types/main.kscript) inputs with each binary. It verifies the JSON responses and reconciles the per-function Cachegrind instruction counts with each process total. Missing results, incorrect output, timeouts and incomplete profiles fail the job.

Each row reports executed instructions (Ir), including startup and compilation. A workload fails when it uses **over 10% more instructions and over 10,000 additional instructions**. The floor protects small cases from fixed setup differences. The summary lists the busiest functions and the largest increase for each workload. For example, a change from 600,000 to 675,000 instructions fails the check even if the elapsed time stays inside its existing budget.

Download the **instruction-profiles** artifact within 14 days for the Markdown report, JSON, build identifiers, logs and both sets of raw profiles. Use `cg_annotate candidate-run-mixed.cachegrind` with the corresponding source tree to inspect individual lines. Compare the same function in `base-run-mixed.cachegrind` before changing it. Inlining can move costs between functions.

To reproduce on Linux with Valgrind installed, set `BASE` to the path of a clean checkout of the target commit and run from the candidate checkout.

```sh
export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only CARGO_PROFILE_RELEASE_STRIP=none
toolchain=$(rustup show active-toolchain | cut -d' ' -f1)
(cd "$BASE" && cargo +"$toolchain" build --locked --release --no-default-features --bin kscript --target-dir target/base-build)
cargo build --locked --release --no-default-features --bin kscript --target-dir target/candidate-build
python3 -B tools/pr_profile.py --base "$BASE/target/base-build/release/kscript" --candidate target/candidate-build/release/kscript --out target/pr-profile
```

Instruction counts measure CPU work on these four paths. They cannot establish wall time, latency under contention, I/O cost or memory consumption. Keep the [absolute budgets](../benchmarks/budgets.json), standalone measurements and [application benchmarks](application-benchmarks.md) alongside this comparison.

## Nightly performance requests

The [benchmark agent](../benchmarks/agent.py) runs [nightly at 03:37 UTC and on demand](../.github/workflows/competition.yml). It checks output before accepting a time. Seven workloads compare the VM and standalone executable with Go and PHP. They cover startup, two integer loop sizes, repeated text extraction, validated IDs, a dependent integer recurrence and the same text operation with changing indices. The latter two controls preserve dependencies between iterations, so a fixed range sum or a short repeating input cannot stand in for general execution. The runner alternates the order and records versions, source hashes, raw samples, medians and p95. Build time, HTTP and long-running server memory require their own experiments.

```sh
target=x86_64-unknown-linux-musl
cargo build --release --locked --no-default-features --target "$target"
python3 -B benchmarks/agent.py --samples 30 --target "$target" --kscript "target/$target/release/kscript"
```

The benchmark agent uses `php -n` for all seven workloads so optional PHP extensions do not inflate process startup. Pass `--system-php` to measure the host configuration separately. The report records which invocation was used.

Open `target/competition/competition.md` for the work list and `competition.json` for the data. In CI use the job summary or download the `competition-<commit>` artifact. A slower median creates a request with the workload, backend, peer, size of gap and investigation target. Repeat small or noisy differences before optimisation. Close a request after two independent 30-round runs on the same host meet or beat the peer while preserving outputs and release budgets. Each report describes that run. It does not send messages, open GitHub issues or automatically close older requests. The fixed release budgets remain blocking.

At `36b6585`, the local run verified 660 timed outputs and 22 preflights. It generated 11 requests in 20 comparisons. The [hosted workflow](https://github.com/orimovo/kscript-lang/actions/runs/49595085336) provides a separate set of timings. Compare results from the same host.

### Check for gaps beyond process medians

The [additional report](../benchmarks/review.py) checks that the measurements use the same compiler, application target, typed fixtures and Go version. It examines p95 and median peak RSS for both KScript backends, stripped application sizes, one-shot builds, the first session request, changed operands, changed structure and execution of edited programs. It records all 46 comparisons in `review.json` and puts each loss in the job summary. Recheck single observations on a quiet host. These comparisons are advisory. Both fixed budget jobs are blocking.

After `sh benchmarks/build/musl.sh`, combine one series with the corresponding measurements in a new directory.

```sh
out=target/musl-thin
report=$(mktemp -d)
cp "$out/a/competition.json" "$out/footprint.json" "$report/"
cp "$out/session-a.json" "$report/session.json"
python3 -B benchmarks/review.py "$report"
```

### Process memory and executable size

Run `python3 -B benchmarks/footprint.py --samples 30 --target "$target" --kscript "target/$target/release/kscript"` on Linux with GNU time after the same production build. This [separate pass](../benchmarks/footprint.py) measures peak resident memory for every checked process. It reports per-engine samples, median and maximum in KiB and the sizes of stripped application executables. It passes `-ldflags="-s -w"` to Go. The ordinary KScript build already strips symbols. The [nightly job](../.github/workflows/competition.yml) saves these measurements in `footprint.json`. Keep the VM CLI size and server measurements separate.

### Limits on loop optimizations

The interpreter can keep an integer recurrence in registers when the multiplier, offset and divisor stay fixed. The divisor may come from a variable. Every iteration checks the original arithmetic and accumulator. For changing list indices the interpreter may keep up to 16 successful results of a pure expression in a range. The standalone compiler borrows slices for string operations and retains up to four entries per lookup at two lookup sites. The caches end with the batch. Unvisited entries never need validation. Neither path may skip checks on changing inputs.

For two nested ranges the [VM](../src/vm/nested.rs) can split the outer counter into at most 16 groups with a common remainder. Within each group, it permits integer expressions with a constant rate of change and checks their endpoints. Denied interior values prevent this shortcut. The inner range is limited to 32 iterations. It checks each distinct assertion and bounds all partial sums before committing. The [native generator](../src/native/scalar_text.rs) can unroll a straight-line final inner range of up to 16 iterations and 256 expanded instructions. It charges the original steps and retains validation and overflow checks. Unknown operations fall back to normal execution.

Failed speculation discards tentative updates and leaves the original operation to report the fault. The VM disables batching during observed execution and active host deadlines. Standalone host batches stop before the next deadline poll. See the [arithmetic cases](../tests/vm_recurrence.rs), [native error cases](../tests/native_text.rs) and [VM cache checks](../src/vm/text.rs).

The typed example creates 10,000 checked IDs and usernames and reuses them 100,000 times. Storing short handles inline reduced VM allocation and reallocation requests from 30,017 to 17 and requested bytes from 216,931 to 1,931 on Linux x64. These figures cover VM execution after compilation. The [blocking budgets](../benchmarks/budgets.json) now allow 32 requests and 4,096 bytes. Handles up to 22 bytes including the leading `@` fit inline. Longer handles share immutable storage.

### Build experiment on the performance host

At `6aa1d08`, five edited builds of the typed example on Linux x64 took a median 2,532.59 ms in KScript and 253.02 ms in Go. The [runtime reuse experiment](../benchmarks/build/README.md#reuse-the-generated-runtime) took 673.96 ms with the shared modules compiled once before timing. Emitting application source took 3.53 ms including process startup and JSON. These results point to the cost of compiling and linking the Rust output. The syntax and the default build remain unchanged.

## Serial HTTP health check

The [Linux benchmark](../benchmarks/http/bench.py) exercises a locked `kscript/http` handler, the standalone build of the same handler, Go net/http and the PHP CLI server. Each service gets four starts with 250 warmups and 2,000 timed requests per start. Order rotates. Every request opens a fresh loopback connection and must return HTTP 200, the expected headers and exactly `ok`. Use a new directory with a verified developer CLI and catalogue. Go, PHP, Python and Rust are required on the benchmark machine.

```sh
work=$(mktemp -d)
cp benchmarks/http/* "$work/"
cp "$HOME/.kscript/bin/kscript" "$HOME/.kscript/bin/kscript-libraries-v1.json" "$work/"
cd "$work"
python3 -B bench.py --build
python3 -B bench.py
```

On the shared Linux x64 host, the old socket polling loop slept for a millisecond when the request had yet to arrive. Both KScript medians were about 1,206 µs. Waiting on the socket with the remaining request budget produced the following results. RSS is the median sampled resident size of the server process, including its shared pages.

| Backend | Median µs | p95 µs | RSS KiB |
| --- | ---: | ---: | ---: |
| KScript standalone | 120 | 226 | 3,654 |
| KScript VM | 121 | 237 | 5,052 |
| Go 1.27.5 | 112 | 218 | 12,764 |
| PHP 8.4.22 CLI with `-n` | 127 | 215 | 15,834 |

The [measurements](../evidence/2026-12-15/http.json) cover 8,000 verified requests per engine in each run. This measures one client, one small response and no TLS. It leaves concurrency, database calls and real application routes unmeasured.

## Concurrent HTTP health check

After the build above, run `python3 -B load.py --workers 4` in the same directory with a worker-enabled CLI. Omit the flag to repeat the default single-worker measurement. The [driver](../benchmarks/http/load.py) uses a separate [Go client](../benchmarks/http/client.go) with a new loopback connection per request. Both the one-client control and eight-client test rotate all four engines over four starts, four batches and 512 requests each. The trial stops on an incorrect response or a timeout. Go uses its default scheduler, PHP uses one CLI worker and the KScript worker count includes the calling thread. Compare median and tail latencies, verified throughput and sampled server RSS from `load.json`. This fixture exercises two bytes of body data, no TLS and no database.

## Earlier comparison with Go and system PHP

On 15 December 2026 the [measured revision](https://github.com/orimovo/kscript-lang/commit/3bfb5c00f874822558773367bd5f4cb55548aca8) generated checked integer temporaries for bounded arithmetic assignments and short calls. It also shared immutable strings over 22 bytes. These results precede the subsequent tool and package changes. Medians cover 30 fresh processes with checked results on a shared Linux x86-64 i9-11950H, Rust 1.91.1, Python 3.14.4 and a warm filesystem. VM measurements include loading, compilation and JSON.

| Milliseconds per process | KScript native | KScript VM | Go 1.27.5 | PHP 8.4.22 |
| --- | ---: | ---: | ---: | ---: |
| Print zero | 1.05 | 1.46 | 1.84 | 50.45 |
| 100,000 square calls | 2.71 | 14.45 | 1.95 | 52.83 |
| 1,000,000 square calls | 16.63 | 131.26 | 2.55 | 76.42 |
| 10,000 validated ID and handle pairs used ten times | 36.63 | 40.29 | 4.31 | 59.19 |

The million-call native run took 6.5× Go's time. The 100,000-call test still exceeds the 1.2× target. See the [integer results](../evidence/2026-12-15/scalar-squares.json) and [typed results](../evidence/2026-12-15/scalar-types.json). These scripts establish no server throughput or production readiness claim.

### What changed RAM and time

The [alias case](../examples/bench/aliases.kscript) keeps a 512 KiB string alive through 48 nested calls. Across ten alternating pairs measured separately with GNU time, median peak VM RSS fell from 29,568 to 5,268 KiB. Native RSS fell from 28,590 to 4,274 KiB. The other fixtures showed little RSS change. The release VM requested 2,106,072 bytes on this case, down from 27,795,972. On the validated type loop, requests fell from 350,025 to 30,017 and bytes from 3,367,015 to 216,931. These include reallocations.

Compared with `7fafa49`, the median of 30 paired changes was as follows. Negative values mean less time. Each VM observation is a warm median of nine runs. Standalone observations include launching the executable. The shared host varied in load, so use paired changes for this experiment and the separate process results above for peer comparisons.

| Workload | Warm VM | Standalone |
| --- | ---: | ---: |
| Shared payload | −86.2% | −78.6% |
| Imported arithmetic | +2.6% | −67.6% |
| Validated types | +1.3% | −7.5% |
| Simple interpolation | −1.6% | +6.2% |
| Mixed interpolation | +1.4% | −0.7% |

The [first trial](../evidence/2026-12-15/first-text-pairs.json) at `067ffb5` regressed simple native interpolation by 32.8%. Copying complete UTF-8 fragments directly into a 128-byte join buffer and specialising the writer reduced that regression. The remaining 6.2% is an open cost. Keep the [paired samples](../evidence/2026-12-15/scalar-text-pairs.json), all allocation limits and exact error checks when improving the emitter. The timing samples include all changes between the revisions.

Build `7fafa49` and `3bfb5c0` separately as described in [the paired protocol](#bounded-interpolation). Set `BEFORE` and `AFTER` to their checkout paths. Run the comparison from the newer checkout. Linux requires GNU time installed at `/usr/bin/time`.

```sh
python3 -B benchmarks/compare.py "$BEFORE/target/release/kscript" "$AFTER/target/release/kscript" \
  --case aliases --case imported --case types --case interpolate --case mixed --rss \
  --meters "$BEFORE/target/meter/release/kscript" "$AFTER/target/meter/release/kscript"
python3 -B benchmarks/peers/run.py --kscript "$AFTER/target/release/kscript"
python3 -B benchmarks/types/run.py --kscript "$AFTER/target/release/kscript"
python3 -B evidence/2026-12-15/check_scalar.py
```

### Tooling and server footprint

The [toolchain comparison](../evidence/2026-12-15/tool-profiles.json) at [4ddac12](https://github.com/orimovo/kscript-lang/commit/4ddac1251494e65ed9b3b06f3570990a36b8d8ad) measured the validated-type workload on the same Linux host. The developer build links MCP and dispatches a sibling formatter. The production build saves **774,088 installed bytes (31.0%)**. Of that, 40,312 bytes come from the smaller CLI and 733,776 from leaving out the formatter.

| Release build | CLI bytes | Formatter bytes | Total tool bytes | VM peak RSS | Standalone peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
| Production | 1,723,816 | 0 | 1,723,816 | 3,872 KiB | 3,054 KiB |
| Developer | 1,764,128 | 733,776 | 2,497,904 | 3,930 KiB | 3,052 KiB |

Both CLIs built the same 4,084,536-byte standalone executable, verified by SHA-256. Peak RSS is the median of 20 fresh processes per cell, alternating profile order with GNU time. The small differences give no evidence of a substantial runtime memory saving. A deployment shipping only this executable saves zero bytes by changing toolchains. Server performance remains unmeasured.

```sh
cargo build --locked --release --no-default-features
cargo build --locked --release --features mcp,fmt --target-dir target/developer --bins
python3 -B benchmarks/tools.py target/release/kscript target/developer/release/kscript
```

For the HTTP milestone, run identical routes against the same data and concurrency. Measure cold-start time, idle and peak RSS, allocations per request, requests per second, p50/p95/p99 latency and errors. Test the packaged application separately from a long-lived VM. Report executable and image bytes independently from resident pages. A smaller download does not predict faster requests.

## Previous comparison before scalar lowering

On 15 December 2026 at `f0e50ed`, the fastest startup in this sample was KScript native. Go led both integer workloads and the typed workload. KScript's 1.2× Go target for integer execution remains open. These are medians of **30 full process launches per case**, in milliseconds, on a shared Linux x86-64 Intel i9-11950H. The filesystem was warm. Each executable printed a checked result. VM timings include loading, compilation and JSON output. PHP CLI uses its default configuration.

| Workload | KScript native | KScript VM | Go 1.27.5 | PHP 8.4.22 |
| --- | ---: | ---: | ---: | ---: |
| Print zero | 1.00 | 1.47 | 1.81 | 50.91 |
| 100,000 square calls | 11.91 | 14.36 | 1.87 | 53.38 |
| 1,000,000 square calls | 108.31 | 130.03 | 2.62 | 76.83 |
| 10,000 validated ID and handle pairs, ten uses each | 39.18 | 38.81 | 4.26 | 59.08 |

The typed native result was about 9.2× Go's time and the million-call result was 41.3×. All 540 timed outputs and 18 preflights passed. This says little about servers that run for hours. API throughput, browser performance and memory under concurrent load still need separate measurements. Different machine load between experiments makes comparisons across runs unreliable.

### What changed execution time

The [Go fixture](../benchmarks/types/main.go) uses integer operations and string slicing. The [KScript emitter](../src/native.rs) generates Rust functions, but many operations still pass tagged values through a stack. Loading a string can copy its contents. A direct local field read used to copy the entire receiver, and an index operation allocated its error even when it succeeded.

Between `f23a2bc` and `f0e50ed`, `LocalField` started borrowing the receiver and indexing began constructing errors only on failure. The two original step charges and the temporary stack capacity check remain in both backends. On the same typed fixture the VM made 340,018 allocations instead of 650,018, plus 10,007 reallocations in both builds. Allocated bytes fell from 6,297,015 to 3,367,015. The [30 alternating pairs](../evidence/2026-12-15/field-pairs.json) measured median paired reductions of 11.5% for warm VM execution and 11.4% for standalone execution. This measures both changes together. The CI allocation limits now exclude the earlier result.

The experiment proposed at this baseline was to keep checked integers in scalar locals across straight-line operations and inline small calls when the compiler can prove that argument binding, overflow behaviour, diagnostics and budgets stay equivalent. Measure the same square workloads, including invalid and overflow inputs, before enabling a new lowering.

### Where build time goes

The [build probe](../benchmarks/build/README.md) used the `f23a2bc` compiler and five matched edits with warm caches. Median build time was **243 ms in Go** and **1,903 ms in KScript**. Immediate no-edit rebuilds took 226 ms and 1,949 ms respectively. The KScript frontend emitted the Rust source in 2.22 ms including CLI startup and JSON. Compiling and linking that output separately with Rust 1.91.1 took 1,974 ms and reproduced the executable byte for byte for every edit. These are separate measurements.

The default one-shot command recompiles the generated functions together with runtime support on every native build. Dropping Rust optimisation to level zero cut the median build to 667 ms and increased process time from 52 to 278 ms. The default is unchanged. The [session probe](../benchmarks/build/session.py) measures opt-in reuse of a previously compiled application image. The nightly report stores first, edited and structurally changed builds in `session.json`. Cached artifacts need a trusted origin and a key covering source, target, toolchain, options and runtime ABI.

### Reproduce the comparison

Use Python 3.10 or newer, Go, PHP and the pinned Rust toolchain. The saved runs used Python 3.14.4. Build the two revisions separately as in [the paired protocol](#bounded-interpolation) with `BEFORE` pointing to `f23a2bc` and `AFTER` to `f0e50ed`. From the current repository run the following.

```sh
python3 -B "$BEFORE/benchmarks/build/run.py" --kscript "$BEFORE/target/release/kscript"
python3 -B benchmarks/compare.py "$BEFORE/target/release/kscript" "$AFTER/target/release/kscript" \
    --case types --meters "$BEFORE/target/meter/release/kscript" "$AFTER/target/meter/release/kscript"
python3 -B benchmarks/types/run.py --kscript "$AFTER/target/release/kscript"
python3 -B benchmarks/peers/run.py --kscript "$AFTER/target/release/kscript"
python3 -B evidence/2026-12-15/check_competition.py
```

The last command checks binary identities and recomputes medians and p95 from the [build trials](../evidence/2026-12-15/build-probe.json), [typed processes](../evidence/2026-12-15/optimized-types.json), [startup and integer processes](../evidence/2026-12-15/optimized-squares.json) and the paired observations above. All timed samples are retained. Earlier experiments follow for context.

## Text extraction after the first benchmark request

The [fixture](../examples/bench/text.kscript) makes 200,000 method calls and checks every field. The VM and standalone emitter now borrow arguments from the operand stack. Both use a compile-time index of the same checked method signatures. On Linux x64 VM allocation calls including reallocations fell from 200,013 at `36b6585` to 13 at `1abd03e`. Allocated bytes fell from 6,401,520 to 1,520. CI limits this example to 25 calls and 2,300 bytes.

A local 30-process trial took 68.908 ms on the VM and 63.282 ms standalone, compared with 76.866 and 71.437 ms before the change. PHP took 70.275 ms and Go 4.020 ms in the second trial. The second run used a working checkout with optional tools under development, disabled in the measured binary. Repeat on a clean revision before closing requests. This measures a small process, including startup. It does not predict web request performance.

## Active Linux x64 budgets

`python3 -B tools/performance.py` builds two locked release binaries with the repository Rust toolchain. The [budget file](../benchmarks/budgets.json) sets ceilings for Ubuntu 24.04 x64. The [runner](../tools/performance.py) rejects missing metrics, invalid ceilings and incorrect output. The workflow shows raw timings in logs and totals in its job summary. An alternative file can be passed with `--budgets PATH` for local failure tests.

| Metric | Decision |
| --- | --- |
| Warm VM | One warmup and nine timed runs after compilation. Median ceilings in ms are 26 inline, 35 local, 35 imported, 55 interpolation, 18 mixed, 220 for the collection stress loop and 115 for validated types and 14 for shared text. |
| Package overhead | Imported median divided by local median must be at most 1.30. Both execute 100,000 function calls with the same answer. This excludes module loading. |
| Standalone | Compile once. Warm up once, then time nine fresh processes including startup, stdout and exit. Median ceilings are 10 ms for the tiny loop, 32 ms for imported squares, 48 ms for interpolation, 115 ms for validated types and 18 ms for shared text. Each stripped file must fit in 1,100,000 bytes. The production CLI must fit in 2,100,000 bytes. The ceiling rose from 2,000,000 on 17 December to make room for the [elegant blocks](elegant-blocks.md) compiler features F3 to F8: main was at 1,989,448 bytes, and F7 plus F8 measured 2,013,832. The user approved the raise. Review it before the next release. |
| Peak RAM | GNU time reports peak RSS for three fresh processes on both the alias and typed fixtures. Every run must fit in 12,288 KiB for the CLI or 10,240 KiB for native output. Check results on each launch. |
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

## Production CLI size: opt-level and panic strategy

17 December, macOS arm64 host builds for speed, `x86_64-unknown-linux-musl` (`rust-lld`, `--no-default-features`) for bytes. Runs alternate order; ratios are candidate / current (`opt-level = "s"`). The host was loaded (load average 17–22), so read ratios within about ±5% as noise. Raw data: [all variants](../evidence/2026-12-17/opt-level-panic.json) and [31-round abort vs unwind](../evidence/2026-12-17/vm-abort-vs-unwind.json). Re-run with [opt_compare.py](../benchmarks/build/opt_compare.py).

| Profile | CLI bytes | VM geomean | VM worst | `check` | Peak RSS | Decision |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `s` (before) | 2,093,768 | 1.00 | 1.00 | 1.00 | 1.00 | |
| **`s` + `panic = "abort"`** | **1,923,880** | **0.95** | **1.01** | 0.99 | 0.97–0.98 | **Adopted** (−169,888) |
| `z` | 1,987,432 | 1.65 | 3.07 | 1.01 | 0.95–0.97 | Rejected: VM 1.1–3.1× slower |
| `s`, dependencies at `z` | 2,093,864 | n/a | n/a | n/a | n/a | No saving |
| `s` + abort + dependencies at `z` | 1,922,984 | n/a | n/a | n/a | n/a | −896 over abort alone |
| `3` | 2,543,912 | 0.94 | 1.20 | 0.97 | 1.02–1.06 | +450 KB for about 6% VM |

The 2,093,768 baseline is main at `9d9c8da`. Main `d826163` measures 2,101,448 before and 1,930,504 after (−170,944).

**Local and CI bytes differ.** CI measures with `rustup target add x86_64-unknown-linux-musl && python3 -B tools/performance.py --target x86_64-unknown-linux-musl`, which runs `cargo build --locked --release --target x86_64-unknown-linux-musl --no-default-features` on Ubuntu with the default `cc` linker and reads `target/x86_64-unknown-linux-musl/release/kscript`. Local macOS numbers here set `CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld`, which lays out and garbage-collects sections differently. Observed gaps: CI 2,097,880 vs local 2,093,768 at `9d9c8da` (+4,112), and CI 2,110,168 vs local 2,098,888 at `b8e8fdf` (+11,280). The gap is not constant, so use local figures only to compare two builds. Take the budget number from the CI `performance (x86_64-unknown-linux-musl)` job or a Linux host with `cc`.

**Unwinding audit.** Nothing in `src` calls `catch_unwind`, `resume_unwind` or `set_hook`, and no `.join()` result is checked for a panic. `tests/connect.rs` uses `catch_unwind`, but cargo always builds tests with unwinding. The scoped `--serve` workers in [system.rs](../src/system.rs) ignore a worker's result, so a panic there used to end one worker and now ends the process. Production servers run as standalone images, which already abort; the production CLI has no `serve`.

Native standalone programs are built by `rustc` from emitted source, so the CLI profile does not change them (identical bytes, timings within noise).

⚠️ A panic now aborts the process. Before, a panic in one `--serve` worker thread unwound that thread only. Nothing in `src` calls `catch_unwind`, and standalone programs (`profile.image`) already abort.

Not measured: HTTP requests per second. `hostReceive` runs only on Linux, so the [HTTP benchmark](../benchmarks/http/bench.py) cannot run on this host. Repeat it on Linux before treating request latency as unchanged. The VM `interpolate`, `mixed` and `types` cases exercise the same hot path.

### Unused library functions in applications

An app that imports a library but calls one function:

| Path | Unused exports shipped? | Evidence |
| --- | --- | --- |
| Native build (prod CLI, `rustc`) | No | 400 unused functions: byte-identical executable (SHA-256 equal) |
| Fast image build (developer CLI) | **Yes** | 400 unused functions: 724,416 → 980,928 bytes (+256,512, about 640 per function) |
| `kscript run` (VM bytecode) | Loaded, not shipped | `bytecode` output 3,279 → 583,342 bytes |
| Real app ([issues](../benchmarks/application/issues.kscript) with `kscript/http`) | Yes, fast image | 15 of 32 function bodies, 39% of instructions, unreachable from the entry by `Call` edges (upper bound) |

Smallest fix: before `image::emit`, keep only bodies reachable from body 0 through `Call` (and any function-value) operands and renumber the call targets. Test with the synthetic library above and a function reached only through a handler value. Not implemented here: production bytes are unaffected and F20 will change the call encoding.

### Embedded runtime sources

The production CLI carries the Rust runtime source that `kscript build` compiles into standalone programs. On main `48ea1b7` that is 131,815 bytes of source. The byte-oriented packer stored it in 64,826 bytes. A comment-stripped, Huffman-coded stream ([pack_codec.rs](../src/pack_codec.rs)) stores it in 29,096. The musl CLI (`rust-lld`) went 1,948,680 → 1,919,816 (−28,864). VM code is unchanged, and the generated programs differ only by the dropped comments. Decoding all sources takes 0.37 ms. `kscript build` alternating-run medians against main: 0.98–1.00 (`mixed`, `loop`); `check` and `run` 1.00, because nothing decodes at startup. Data: [runtime-source-pack.json](../evidence/2026-12-17/runtime-source-pack.json).

## Prebuilt CLI profiles

On Linux x64 with Rust 1.91.1 the initial prebuilt candidate measured 2,000,000 bytes for the production CLI and 2,245,168 bytes for the developer CLI plus 735,664 for the formatter. The earlier production CLI at `36b6585` was 1,989,832 bytes. The difference includes method dispatch, tool discovery and general fenced literals. These are executable sizes. Measure memory and concurrent web traffic separately. Reproduce with `cargo build --locked --release --no-default-features --bin kscript`, record the size, then repeat with `--features host,fmt,lsp,mcp --bins`.

### Library docblocks

The [block loop](../examples/bench/blocks/main.kscript) passes a 44-byte literal to a package 100,000 times. The compiler emits the same operations, argument layout and literal pool as a direct call to `measure.docblock("The quick brown fox jumps over the lazy dog.")`. The VM shares long literals from the program pool. Standalone applications use static strings. Small VM strings still fit inline.

On Linux x64 the initial direct call at `97637da` requested 100,006 allocations and reallocations totalling 6,401,328 bytes. With shared literals the fenced loop used six calls and 1,328 bytes. These are allocator requests during execution, excluding compilation. The [budgets](../benchmarks/budgets.json) cover execution time, allocations, standalone size and production CLI size.

### Application size and development tools

For a single printed `hello` line on Linux x64, Rust 1.91.1 and Go 1.27.5 produced the following sizes. Both programs ran and printed the same bytes.

| Toolchain | Before stripping | Stripped |
| --- | ---: | ---: |
| KScript | 3,977,352 | 428,824 |
| Go | 2,342,201 | 1,511,584 |

The unstripped comparison used KScript at `f9a24cb` and default `go build`. For the stripped comparison use `kscript build hello.kscript --out hello` and `go build -ldflags="-s -w" -o go-hello hello.go` with a single `fmt.Println("hello")`. Rust now strips symbols on standalone and release builds. This removes debugging information. Development CLI builds keep symbols. KScript standalone emission contains runtime code and the checked program. Editor commands, LSP, MCP and the formatter are absent. This measures file size for a tiny application only.
