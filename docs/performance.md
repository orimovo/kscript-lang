# Performance and fair comparisons

[Plan](../README.md) · [Compiler](compiler.md) · [LLM evaluations](llm.md)

This chapter owns the measurement method, the blocking budgets and the latest results. Each result names the revision it measured. Older reports are listed under [history](#history).

The Linux x64 production CLI and standalone apps built with `--target x86_64-unknown-linux-musl` use static linking. Reproduce the production checks, two process series, memory measurements and two edited-build series with `sh benchmarks/build/musl.sh`. Install the Rust target with `rustup target add x86_64-unknown-linux-musl`. See [build sessions](compiler.md#native-build-sessions) for cache limits.

## Latest results

We tested [7860ba3](https://github.com/orimovo/kscript-lang/commit/7860ba394f4ebdc10a39a88648538184e8a56596) on an AMD EPYC 9354 Linux x64 machine with Go 1.27.5, PHP 8.5.4 CLI and Rust 1.91.1. This development build still reports 0.1.5. The [raw samples](../evidence/2026-12-16/results.json) identify executables by SHA-256.

#### Builds and execution

The [seven-workload comparison](../benchmarks/build/compare.py) produced the expected output for each program and each edit. KScript led Go in all 63 median and 49 p95 comparisons in this run. These are small standalone workloads. Both toolchains and the filesystem were warm. KScript packaged checked operations with its prebuilt runtime. Go used its usual standard library cache and stripped output. First builds used a fresh directory and compiler process. For structural edits KScript kept a compiler session open while Go ran a new build command. Each edit added a branch and changed the expected result.

| Range of medians across the seven workloads | KScript | Go |
| --- | ---: | ---: |
| First build, five builds | 2.86–3.45 ms | 154–186 ms |
| Structural edit, five edits | 0.78–1.15 ms | 151–226 ms |
| Execution, 30 launches | 0.85–1.52 ms | 2.86–5.15 ms |
| Peak RSS, separate 30 launches | 412–644 KiB | 1,980–2,268 KiB |
| Stripped application | 507,936–863,680 bytes | 1,515,680–1,548,448 bytes |

#### Comparison with the 0.1.5 release

[Direct paired runs](../benchmarks/build/paired.py) alternated the candidate and published developer CLI in the same directory with identical inputs. Over 20 first builds per workload the candidate took 0.13–0.44 ms longer at the median, a 4.8–17.6% regression. Over 100 launches per workload the median execution difference ranged from 20 microseconds faster to 36 microseconds slower. Peak RSS moved by −18 to +24 KiB. Six programs grew by 3,008 bytes and the scalar startup program shrank by 4,096 bytes. A separate, sequential comparison was more sensitive to host load. The paired result is the better estimate of the change. First-build cost remains open.

The developer CLI on this host grew from 8,324,128 to 10,446,960 bytes. It now also carries templates for host-enabled GNU applications. Locally the static minimal production CLI measured 1,975,000 bytes against a 2,000,000-byte budget. Neither the registry nor the services executable is linked into this CLI.

### HTTP

The [loopback probe](../benchmarks/http/load.py) opens a fresh HTTP/1.1 connection to `/health` per request. Each cell represents 8,192 validated responses across four trials. All recorded batches passed. The PHP comparison uses its single-process CLI server. Go uses its own scheduler. KScript runs with either one or four workers. Rates include connection handling, request parsing and response headers. This route uses no database, identity provider, TLS or reverse proxy. Do not extrapolate it to a Laravel application or production network.

| KScript workers | Clients | KScript standalone | KScript VM | Go | PHP CLI |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 1 | 5,082 | 5,179 | 3,616 | 4,429 |
| 1 | 8 | 14,638 | 15,718 | 20,438 | 10,235 |
| 4 | 1 | 4,558 | 4,639 | 3,937 | 4,556 |
| 4 | 8 | 25,834 | 27,310 | 20,191 | 11,160 |

With four workers and eight clients, standalone p95 latency was 509 µs versus 720 µs for Go and 899 µs for PHP. Median sampled RSS was 3,908 KiB versus 14,448 and 19,860 KiB. With four workers and one client, PHP had the lower p95 at 277 µs versus 308 µs for standalone. The two-request-per-second difference in that row is too small to treat as a lead.

Earlier trials of the explicitly static musl runtime slowed down as worker counts grew. GNU builds handled concurrent requests better on this machine. Allocator contention is a hypothesis. Some exploratory load-client runs timed out, so their partial results were discarded. Both final one- and four-worker runs completed. GNU host applications require a compatible glibc environment. For static deployment select `--target x86_64-unknown-linux-musl` and measure that binary under the intended load.

### One-worker recheck

The [follow-up data](https://github.com/orimovo/kscript-lang/tree/624c124/evidence/2026-12-16/http) cover 262,144 verified responses. Each row used eight concurrent clients, four rotating trials and fresh loopback connections. Each file also includes a one-client run. Go used its default HTTP server throughout. The worker setting applies to KScript. The Go process could use all available cores.

| Machine | KScript workers | Standalone requests/s | VM requests/s | Go requests/s | PHP CLI requests/s | Standalone / Go p95 (µs) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| EPYC 9354 A | 1 | 18,867 | 18,643 | 17,851 | 10,477 | 818 / 981 |
| EPYC 9354 B | 1 | 19,593 | 20,179 | 17,579 | 10,574 | 612 / 1,002 |
| i9-11950H | 1 | 29,267 | 31,009 | 38,762 | 11,556 | 381 / 300 |
| i9-11950H | 4 | 53,344 | 53,312 | 38,358 | 11,488 | 176 / 306 |

Both KScript modes led on throughput and p95 in the two EPYC runs. Go had lower median latency there, 321 and 332 µs against standalone's 346 and 349 µs. The one-worker comparison reversed on the i9. The EPYC host had substantial variability. During development some closely spaced probes timed out. We spaced the final pairs to allow older connections to drain. These short HTTP/1.1 probes cover a health check. They do not measure HTTPS, keep-alive, database workloads or sustained capacity.

**Since 25 December** threads of the host wake each other only when one waits. The [measurements](../progress/2026-12-25-health-against-go.md) have Go in the same job, on six kinds of processor. A body or a reply of 900 KB takes 22% to 51% less time:

| Requests/s against Go | Built app | `kscript run` |
| --- | ---: | ---: |
| One worker, one client | +8% to +34% | +7% to +28% |
| One worker, eight clients, AMD | −6% to +14% | −12% to +9% |
| One worker, eight clients, Intel and ARM | −10% to −4% | −13% to −8% |

**A request in pieces.** It is sent in two pieces 6 ms apart, beside eight busy `/health` clients. The change above had made its slowest 5% wait longer than on [9d2ec0e](https://github.com/orimovo/kscript-lang/commit/9d2ec0e45252852f3abe9424772dc236e9feaef6), the main before it. Since 25 December a worker reads such a request between two whole ones, at most once in 100 µs, and the wait is back:

| p95, built app | 9d2ec0e | Before the repair | With it |
| --- | ---: | ---: | ---: |
| One worker | 0.35–0.81 ms | 1.11–1.30 ms | 0.32–0.80 ms |
| Four workers | 0.41–0.62 ms | 0.81–1.05 ms | 0.38–0.58 ms |

These are the lowest and highest p95 of eight trials in GitHub run 51793828511, on Linux x64 and ARM64. The time runs from the second piece to the end of the reply. `kscript run` was not measured with this load. Small requests beside 32 slow clients pay for it: their time is −1% to +7% of [bb9d4dc](https://github.com/orimovo/kscript-lang/commit/bb9d4dcce611b9d2e333adb21ceed02aa6c0ae2d).

The measuring step is on the branch `perf/health-vs-go` ([6323470](https://github.com/orimovo/kscript-lang/commit/6323470cefc18289602fde1444b7714ffd00cedd)), which is never merged. To repeat it, name the commits to compare in `REFS` in `.github/workflows/vs-go.yml` there and push that branch. Its step "Attacks on a running server" runs the case `gsplit` of `attacks/attack.py`: 300 such requests. Read the lines `split head 6 ms, 8 on /health`.

The [stream host](../src/system.rs) can coalesce single-frame writes on Linux and flush on write shutdown. The optional socket dependency is used in the developer VM and Linux host templates. The source-emitted Rust path remains independent. The HTTP library parses a content length once and defers constructing error results. Five pure templates remained byte-identical. The GNU web executable grew by 20,600 bytes to 1,230,512 bytes. Its median sampled RSS was 3,534 and 3,530 KiB on EPYC, against 14,408 and 14,144 KiB for Go.

The measured development snapshot used CLI `28f4925f`, catalogue `09e77a2d`, HTTP source `202c0894` and web executable `a901ddfc`. The same web executable and lock ran on both systems. Later editor and live component checks changed the development kit. The [offline verifier](https://github.com/orimovo/kscript-lang/blob/624c124/evidence/2026-12-16/verify.py) checks complete hashes, inputs and calculated results.

### Reproduce

The [raw samples](../evidence/2026-12-16/results.json) identify executables by SHA-256. The offline verifier is in git at [624c124](https://github.com/orimovo/kscript-lang/blob/624c124/evidence/2026-12-16/verify.py). To repeat on Linux x64, place the developer executable in `$CLI`, the published 0.1.4 production executable in `$BASE`, the 0.1.5 developer executable in `$PREVIOUS` and the matching preview catalogue in `$CATALOG`. Use absolute paths.

```sh
python3 -B benchmarks/build/compare.py --kscript "$CLI" --baseline "$BASE" --fast --target x86_64-unknown-linux-musl --builds 5 --samples 30 > results.json
python3 -B benchmarks/build/paired.py "$CLI" "$PREVIOUS" > pairs.json
folder=$(mktemp -d)
cp benchmarks/http/* "$folder/"
cp "$CLI" "$folder/kscript"
cp "$CATALOG" "$folder/kscript-libraries-v1.json"
cd "$folder"
python3 -B bench.py --build
python3 -B load.py --workers 4 --output load-4.json
python3 -B load.py --workers 1 --output load-1.json
```

### Step 12 runs

The [22 December results](../evidence/2026-12-22/step-12/README.md) hold repeated process and HTTP rounds, the issue tracker, parallel reads, the platform table and every unsuccessful trial, on a shared macOS arm64 host with Linux x64 budgets from CI. KScript led Go on startup and integer loops there and took 3.7 to 3.9 times as long on both text workloads. No model has run the coding tasks. Re-run with the [evaluation harness](../benchmarks/evaluation/README.md), which lists the limitations. The [21 December baseline](../evidence/2026-12-21/step-12-baseline/summary.md) is older and was measured before steps 09 to 11 merged.

## Typed route dispatch

Run `python3 -B libraries/kscript-routes/tests/bench.py /absolute/path/to/kscript` in the libraries checkout with an optimized host and fast-build CLI on Linux. The script compares 32 GET handlers with hand-written calls to the same selection and response functions. Both return the same distinct text for each path. Each measurement uses one loopback connection per request and records the median after 50 warmups and 1,000 checked requests. The listener runs with a single worker. Peak RSS includes startup.

Two shared-host Linux x64 runs on 16 December gave these ranges of medians in microseconds. Both standalone binaries measured 1,231,088 bytes. Peak RSS ranged from 6,948 to 7,072 KiB for the VM and 3,580 to 3,756 KiB for standalone.

| Backend | First direct | First block | Last direct | Last block |
| --- | ---: | ---: | ---: | ---: |
| VM | 94–130 | 91–178 | 133–254 | 136–192 |
| Standalone | 92–260 | 92–98 | 170–177 | 136 |

The last route still requires a linear scan. Host load varied substantially, so these observations do not establish equivalent latency. Recheck on a quiet host before using them as a deployment estimate.

## Pull request profiles

Open the **profile** job in [CI](../.github/workflows/ci.yml) for the comparison with the pull request's target commit. The candidate is the proposed merge. A merge group uses its base commit, a direct main push uses the previous tip, a release candidate uses the original main commit and a run by hand uses the commit where the branch left main. One Linux x64 runner builds both CLIs with the candidate's Rust toolchain, release optimisations and debug line tables. The shipped binaries keep their usual stripping settings.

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

Instruction counts measure CPU work on these four paths. They cannot establish wall time, latency under contention, I/O cost or memory consumption. Keep the [absolute budgets](../benchmarks/budgets.json), standalone measurements and [application benchmarks](../benchmarks/application/run.py) alongside this comparison.

## Growth in built applications

The `package` job builds [one application](../benchmarks/growth/cases.py) with `kscript build` and runs every list, map, text and byte operation in it at three sizes: *n*, 2*n* and 4*n*. [The check](../tools/growth.py) also grows [22 kinds of source](../benchmarks/growth/compiling.py) for `kscript check`. A single-size budget cannot see an operation that copies the whole list for every item. This one can.

| Part | Rule |
| --- | --- |
| Cost | Instructions executed, from Cachegrind on Linux and retired instructions on macOS. A busy runner cannot change the outcome |
| Order | log2 of (cost at 4*n* less cost at 2*n*) over (cost at 2*n* less cost at *n*). In proportion is 1, quadratic is 2 |
| Failure | Order over **1.35** unless [known.json](../benchmarks/growth/known.json) lists the case and build |
| Leaving the list | A listed case under 1.2 fails too, so a fix removes its entry in the same change |
| Same results | Every case prints the same with `--fast`, `--native` and `kscript run`, or the job fails |
| New operations | `tools/test_growth.py` fails while a built-in has no case |

Pull requests measure the default `--fast` build. The [nightly run](../.github/workflows/competition.yml) measures `--native`. `kscript run` shares the interpreter with `--fast` and showed the same cases over the limit.

[The deployed check](../tools/deployed.py) builds the web starter and the [issues benchmark](../benchmarks/application/issues.kscript), serves them as in production and compares startup instructions, instructions for each request, the peak of the program's own memory and the size of the file with [baseline.json](../benchmarks/growth/baseline.json). Over 10% more of any fails, and from 5% more the job prints a warning. It also reports resident memory, startup time, p50, p95 and p99 without failing on them. After an intended change, copy the figures the job prints into the baseline. It also echoes request bodies of three sizes and fails when the instructions grow out of proportion to the size. Each figure is the middle of three counts, because one count can be far off the rest. Two such counts at one size still move it.

For x86-64 Linux GNU release templates the build uses the same identical
code folding as the CLI when Rust supplies LLD and no custom linker was
selected. Those release templates also use four-byte function alignment for
the image crate and four-byte loop alignment. Keep the image at
optimisation level 2 with overflow checks. The deployed check measures the
resulting standalone program, including its request instruction counts.
Keep the baseline and its 10% limit unchanged when testing linker changes.
When a change makes the program smaller for good, set the baseline down.

A runtime that Cargo builds for programs with host calls is optimised as one
program (`lto = "fat"` of `profile.image` and `-Clto=fat` for its template).
On Linux x64 the starter went from 2,198,464 to 1,859,328 bytes with 1 to 3%
fewer instructions for each request. Optimising for size instead saved 223 KB
for 20% more instructions, and a lower inline limit 128 to 185 KB for 3 to 5%
more, so neither is used.


The resident peak also counts pages of the program file and of shared libraries that the system has read ahead. One commit had 4,020 KiB on one machine and 4,180 KiB on another. The check therefore leaves the pages of files out, takes the smallest of seven starts and limits the size of the program file by itself. It does not limit a new shared library or a file that the program maps: only the reported resident peak shows those.

| Peak of the `--fast` starter | KiB |
| --- | ---: |
| Between starts of the same program on one machine | up to 130 |
| Smallest start on three runners | 3,764, 3,768 and 3,888 |
| With 112 KB more code in the program | about 100 more |

Until 24 December CI built the runtime of these programs with 16 code generation units, and a release with one. The programs in CI were 112 KB larger than released ones, and their peak came within 3% of the limit. `profile.image` in [Cargo.toml](../Cargo.toml) now sets one unit for both. The memory that the starter allocates did not grow: 388 KiB before and after.

**The start.** The runtime reads a `--fast` program once, before it runs. Until 24 December it copied each text and each list of locals into memory of its own, and every worker and helper thread read the program again. Now they share one program, and its text stays in the executable. Libraries of catalog/576.1, one worker, x86-64 musl on GitHub:

| `--fast` | Startup | With one request |
| --- | ---: | ---: |
| Starter, before → after | 1,090,574 → 742,053 | 1,282,786 → 926,953 |
| Issues, before → after | 1,073,869 → 725,636 | 1,409,304 → 1,046,044 |

The peak of one worker stayed the same within the spread above. The deployed check starts one worker, the default, whatever the machine has. With more, macOS arm64 shows the memory of the starter: 2,608 → 1,968 KB with four workers and 3,600 → 2,160 KB with eight.

The same on Linux x64 (GitHub, run 51722467452): peak of the starter, and in brackets without the pages of files.

| Workers | `--fast`, before → after, KiB | `--native`, before → after, KiB |
| ---: | ---: | ---: |
| 1 | 3,940 (384) → 3,968 (392) | 4,168 (300) → 4,160 (320) |
| 4 | 4,520 (960) → 4,168 (596) | 4,376 (516) → 4,392 (540) |
| 8 | 5,296 (1,720) → 4,448 (892) | 4,720 (812) → 4,700 (840) |

```sh
cargo build --release --locked --features host,mcp,fmt,lsp,debug,ide,fast-build --bins
python3 -B tools/growth.py --kscript target/release/kscript --only 'list.map'
python3 -B tools/deployed.py --kscript target/release/kscript --record
```

### Updates in place

A list or map method that gives a changed value reuses the object when nothing else holds it, and copies it otherwise. For `xs = xs->push(x)` and `r.xs = r.xs->push(x)` the VM and native code let go of the variable first, because the next instruction replaces it. This is safe only while a failure of the method, its type check or the store ends the program. Do not add a method to `updates` in [values.rs](../src/values.rs) whose failure `try` can catch.

Each list and map keeps its rendered size and depth. A write through `make_mut` in [gc.rs](../src/gc.rs) forgets both, and the writer then states the new ones. A size that is too small would let a value pass the limits, so measure a value in the form it is stored. A checked list also keeps the element type and how many items hold it.

A function that adds to a list it was given still copies once per call, since the caller holds the list too.

## Nightly performance requests

The [benchmark agent](../benchmarks/agent.py) runs [nightly at 03:37 UTC and on demand](../.github/workflows/competition.yml). It checks output before accepting a time. Seven workloads compare the VM and standalone executable with Go and PHP. They cover startup, two integer loop sizes, repeated text extraction, validated IDs, a dependent integer recurrence and the same text operation with changing indices. The latter two controls preserve dependencies between iterations, so a fixed range sum or a short repeating input cannot stand in for general execution. The runner alternates the order and records versions, source hashes, raw samples, medians and p95. Build time, HTTP and long-running server memory require their own experiments.

```sh
target=x86_64-unknown-linux-musl
cargo build --release --locked --no-default-features --target "$target"
python3 -B benchmarks/agent.py --samples 30 --target "$target" --kscript "target/$target/release/kscript"
```

The benchmark agent uses `php -n` for all seven workloads so optional PHP extensions do not inflate process startup. Pass `--system-php` to measure the host configuration separately. The report records which invocation was used.

Open `target/competition/competition.md` for the work list and `competition.json` for the data. In CI use the job summary or download the `competition-<commit>` artifact. A slower median creates a request with the workload, backend, peer, size of gap and investigation target. Repeat small or noisy differences before optimisation. Close a request after two independent 30-round runs on the same host meet or beat the peer while preserving outputs and release budgets. Each report describes that run. It does not send messages, open GitHub issues or automatically close older requests. The fixed release budgets remain blocking.

Compare results from the same host.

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


## Concurrent HTTP health check

After the build above, run `python3 -B load.py --workers 4` in the same directory with a worker-enabled CLI. Omit the flag to repeat the default single-worker measurement. The [driver](../benchmarks/http/load.py) uses a separate [Go client](../benchmarks/http/client.go) with a new loopback connection per request. Both the one-client control and eight-client test rotate all four engines over four starts, four batches and 512 requests each. The trial stops on an incorrect response or a timeout. Go uses its default scheduler, PHP uses one CLI worker and the KScript worker count includes the calling thread. Compare median and tail latencies, verified throughput and sampled server RSS from `load.json`. This fixture exercises two bytes of body data, no TLS and no database.

## Active Linux x64 budgets

`python3 -B tools/performance.py` builds two locked release binaries with the repository Rust toolchain. The [budget file](../benchmarks/budgets.json) sets ceilings for Ubuntu 24.04 x64. The [runner](../tools/performance.py) rejects missing metrics, invalid ceilings and incorrect output. The workflow shows raw timings in logs and totals in its job summary. An alternative file can be passed with `--budgets PATH` for local failure tests.

| Metric | Decision |
| --- | --- |
| Warm VM | One warmup and nine timed runs after compilation. Median ceilings in ms are 26 inline, 35 local, 35 imported, 55 interpolation, 18 mixed, 220 for the collection stress loop and 115 for validated types and 14 for shared text. |
| Built program size | A `--fast` web starter or issues application is at most 2,000,000 bytes, checked by [deployed.py](../tools/deployed.py) in the job that compares it with its baseline. It also warns from 5% over the baseline and fails from 10%. The baseline may move in an ordinary change with a progress file, but never above the maximum. Only the owner, in person, raises the maximum. `--native` programs have none yet, and other platforms print their size without failing |
| Package overhead | Imported median divided by local median must be at most 1.30. Both execute 100,000 function calls with the same answer. This excludes module loading. |
| Standalone | Compile once. Warm up once, then time nine fresh processes including startup, stdout and exit. Median ceilings are 10 ms for the tiny loop, 32 ms for imported squares, 48 ms for interpolation, 115 ms for validated types and 18 ms for shared text. Each stripped file must fit in 1,100,000 bytes. The production CLI had a fixed budget of 3,000,000 bytes, approved by the user on 21 December with a size review at step 13 before 1.0. On 29 December the user approved [profile-guided optimisation](#profile-guided-production-command), which takes it over that figure: [budgets.json](../benchmarks/budgets.json) has the ceiling. The ceiling rose from 2,000,000 on 17 December to make room for the elegant blocks compiler features F3 to F8: main was at 1,989,448 bytes, and F7 plus F8 measured 2,013,832. It rose from 2,100,000 on 18 December so typed views and sealed types can ship in every build profile; with them the Linux x64 binary measured 2,183,896 bytes. `opt-level = "z"` would have fitted the old ceiling but slowed some VM workloads by up to three times. The user approved both raises. Review it before the next release. It rose from 2,250,000 on 19 December, approved by the user, because typed views with `<k:...>` tags and named imports together left under 500 bytes in a local build and CI had measured about 4 KB more than local. It rose from 2,350,000 on 20 December, approved by the user, because typed function values add 40,960 bytes in every profile: CI measured 2,388,696 bytes against 2,347,736 on main. 2,400,000 would have left about 11 KB for the next plan steps. |
| Peak RAM | GNU time reports peak RSS for three fresh processes on both the alias and typed fixtures. Every run must fit in 12,288 KiB for the CLI or 10,240 KiB for native output. Check results on each launch. |
| VM heap | A separate build enables `stats_alloc` for one execution after compilation. Count allocations plus reallocations, and bytes requested including positive growth. Check each fixture against its own limits, including the shop. These totals measure allocation traffic. They do not measure peak live memory. |

Timing uses the normal release build with counters disabled. Confirm a first missed median with another round and use a third to break a tie. Two misses fail the metric. Never retry incorrect output, missing samples, allocation or file-size failures. CI ceilings allow for shared runners. Use the tighter investigation threshold below for controlled runs. Record evidence, owner and review date for any proposed relaxation. Peer performance is reported separately.

### Production CLI size changes

| Date | Change | Size (musl) | Cause and attempts | Ceiling | Approval |
| --- | --- | --- | --- | --- | --- |
| 21 December | Generic records (plan step 05 part 2) | 2,421,464 to 2,487,000 (+65.5 KB; host +59.6 KB) | Instance code, parser and `describe`, spread with no single hotspot. `inline(never)` on the new functions and removing a sort gained nothing. `opt-level = "z"` was rejected on 17 December. Gating `describe` out of production is rejected by "One language in every profile". | 2,450,000 to 2,550,000 | Raised by the coordinator under delegation, pending user review. The user can reverse it |
| 21 December | Inline field rules and every-field errors (plan step 14 part 1) | 2,548,440 to 2,556,632 (+8,192 bytes; 2,568,920 before trimming) | Rule parsing, the rule substitution, the all-failures walk and `describe` rules. Trimmed two sort instantiations. main had 1,560 bytes spare. | 2,550,000 to 3,000,000 | Approved by the user, 21 December; size review at step 13 before 1.0 |
| 22 December | Trim: unwind tables and map sorts | 2,966,296 to 2,675,400 (−290,896 bytes) | See [below](#trimming-the-cli-without-slowing-it) | Unchanged | None needed |
| 23 December | Memory budget | 2,894,928 to 2,917,200 (+22,272; +53,760 before trimming) | The allocator methods are not inlined, and the allocator says how large a freed block is, so thousands of call sites pass one argument less. glibc builds drop unwind tables too | Unchanged | None needed |
| 24 December | Trim: the crash-trace reader | 2,995,088 to 2,734,400 (−260,688 bytes) | See [below](#trimming-the-cli-without-slowing-it) | Unchanged | None needed |
| 24 December | [Forms read by their types](language.md#read-a-form) | 2,730,304 to 2,742,592 (+12,288 bytes) | The form reader, `T.fromForm` and the list of fields that may be shown. `->refused(page)` is in host builds only | Unchanged | None needed |
| 24 December | [Forms that ask the database](language.md#ask-a-model-about-a-field), with the row above | 2,839,216 to 2,892,208 (+52,992 bytes; 2,895,888 before trimming), local builds | Reading and checking the lines, completion, `describe` and two steps of the runtime, with no single hotspot. Three sorts now use `distinct`. ⚠️ The glibc build of CI is over: 3,053,200 bytes at `4bd9dade`, and main has 2,996,584. It needs `perf/smaller-command` first. Both together have 2,596,040 with musl | Unchanged | None asked for |
| 24 December | Trim: one copy of the same code | 2,845,088 to 2,565,488 (−279,600 bytes; glibc 2,997,480 to 2,521,368, −476,112) | See [below](#one-copy-of-the-same-code) | Unchanged | None needed |
| 24 December | [Every mistake in the production command](#what-a-list-of-every-mistake-costs) | 2,624,224 to 2,711,680 (+87,456 bytes), local builds | The search for every mistake 48,384, mistakes in doc comments 27,520, the rest edits and suggestions | Unchanged | None needed |
| 24 December | [Everyday gaps](../progress/2026-12-24-everyday-gaps.md): JSON mappings with paths, the status of an error, problems of an uncaught failure, `title()`, empty defaults | macOS arm64, local builds: 2,411,216 to 2,444,368 (+33,152 bytes). musl: read it in CI | The mapping parser, checks and reader are the largest part. Spread, with no single hotspot | Unchanged | None needed |
| 26 December | [Scripts](../progress/2026-12-26-scripts.md): caught mistakes, places of failures, computed defaults, date sums, currencies and the log | 2,799,872 to 2,883,040 (+83,168 bytes), local builds on `6acc4068` | No single part was measured on its own | Unchanged | None needed |
| 28 December | [A type on a json block](language.md#a-block-read-as-a-type) | musl, local builds on `a5e20484`: 3,041,032 to 3,056,424 (+15,392 bytes). CI measured main at 2,868,392 | The fence type, the check of the block while building and its messages. A built program keeps its size (740,944, `aliases`) | Unchanged | None needed |
| 28 December | [A method that changes `this`](language.md#a-method-that-changes-this) | musl, local builds, with the row above: 3,056,424 to 3,061,288 (+4,864 bytes) | The probe of such methods and storing the value back. A built program keeps its size (740,944, `aliases`) | Unchanged | None needed |
| 28 December | [`finally` on Ctrl+C](language.md#ctrlc) | musl, local builds: 3,061,288 to 3,062,584 (+1,296 bytes); `--features host` GNU CLI 5,126,936 to 5,131,800 (+4,864). A built program with a `finally` 945,016 to 946,344 (+1,328), one without unchanged (543,064), also from the host CLI | A signal handler in `meter`, one atomic load every 1,024 steps and in each wait. A native build of a 300,000,000 step loop: median of 7 runs 0.706 s before, 0.712 s after | Unchanged | None needed |
| 28 December | [Programs that a stopped script started](language.md#ctrlc), after review | musl, local builds after the merge of main: CLI 3,075,640 to 3,077,432 (+1,792), a built program with a `finally` 946,344 to 949,736 (+3,392) | The time of the signal, noted by a thread, and the limit of a started program | Unchanged | None needed |
| 29 December | [Trim: sorts that came back](../progress/2026-12-29-cli-sorts-trim.md) | glibc 3,005,288 to 2,971,824 (−33,464), musl 2,956,792 to 2,923,192 (−33,600), local builds on `7bae885` | Eight kinds of item had a standard sort of their own again. They use [`maps`](../src/maps.rs) or insert one by one | 3,005,432 to 2,971,888 | None needed |

`cli_bytes` was fixed at 3,000,000 (approved by the user, 21 December). Release 0.20.0 went over it and raised it to 3,005,432. The [trim of 29 December](../progress/2026-12-29-cli-sorts-trim.md) lowered it to the measured 2,971,888. It was then 2,976,000, [with room to spare](../progress/2026-12-29-cli-bytes-headroom.md), and is 2,988,000 [for typed maps](../progress/2026-12-29-typed-maps-size.md), to be trimmed later. It went to the measured 2,942,368 ([less inlining](../progress/2026-12-29-cli-inline-trim.md)) and then 2,927,912, after merging main ([short texts](../progress/2026-12-29-short-text-reads.md)). It is back at 2,988,000, the ceiling the user had approved, [so that open feature work is not blocked](../progress/2026-12-29-cli-bytes-room.md). It is 3,220,000 since the static command is [profile-guided](#profile-guided-production-command): CI measured 3,155,832, and the rest is room for feature work, to be trimmed later. It is 3,280,000 since 2 January (approved by the user): the work waiting for 0.25.0 adds up to about 3.26 MB, with [smaller messages](https://github.com/orimovo/kscript-lang/pull/1052) already counted. Step PRs do not raise it. Step 13 reviews the size before 1.0: duplicate generic code and a `cargo bloat` pass on musl.

#### Less inlining in the Linux x64 production command

28 December. `-Cllvm-args=--inlinehint-threshold=50` in `RUSTFLAGS`, for the static release build, the CI build that rehearses it and the performance job. Test and developer builds and other systems do not have it. It is in the workflows and [ci_profile.py](../tools/ci_profile.py), as the `RUSTFLAGS` of CI would override a Cargo setting. To undo it, take it out of those three files.

| Linux x64 production, main at `85f24e25` | Without | With |
| --- | ---: | ---: |
| Static musl, bytes | 3,063,808 | 2,890,240 |
| glibc, bytes | 3,109,960 | 2,938,136 |

Its cost, in instructions counted by Callgrind on the static build: the run workloads change by −1% to +4%, very small scripts by about +10% and `check benchmarks/types/main.kscript` by +22%. The timed budgets did not show it beyond their spread.

29 December, main `289b464`: `-Cllvm-args=--inline-threshold=25` (now 20, below) in the same three files, next to the hint. It lowers the threshold for functions without `#[inline]`, which the hint does not reach. Local builds, Rust 1.95.0:

| Linux x64 production | Before | After |
| --- | ---: | ---: |
| glibc, bytes | 2,984,864 | 2,942,240 (−42,624) |
| static musl, bytes | 2,935,320 | 2,892,344 (−42,976) |

| Cost on glibc | Result |
| --- | --- |
| VM medians of the nine timed cases, 11 rounds in turns ([opt_compare.py](../benchmarks/build/opt_compare.py)) | geometric mean 0.995, worst 1.018 |
| Instructions (Callgrind) of `check` of `mixed` and of `types` | +1.1% and +1.7% |
| Instructions of `run` of `loop`, `mixed`, `types`, `aliases`, `inline`, `interpolate` | −0.4% to +0.9% |

| Not adopted (musl) | Bytes | Reason |
| --- | ---: | --- |
| `--inline-threshold=15` | −74,336 | `check` +3 to 4%, timed VM cases up to +5% |
| `--inline-threshold=0` | −107,296 | `check` +7%, timed VM cases up to +9% |
| `--inline-threshold=25` with `--inlinehint-threshold=25` | −101,408 | Instructions of `mixed` +31%, of `interpolate` +48% |
| 4-byte function alignment, no vectorising, hot and cold splitting, GVN hoisting | none, or larger | |

Also measured, not proposed: profile-guided optimisation trained on the programs in `examples/bench` and `benchmarks/types` (musl, local builds). The timed VM cases had a geometric mean of 0.81 and `blocks` 0.43, but the command grew by 214,784 bytes (7%), and the settings tried to limit the growth left it at least 152,000 bytes larger or lost the speed. It would need a larger size budget, a training run in the release and `llvm-profdata`.

29 December, main `a1402f4`, a second step. A short text had its UTF-8 checked each time it was read as `str`: 8% of the instructions of the `types` run. Its byte length, its character count, the parts of an email and the name of a handle now read the stored bytes, and the threshold is 20. Local glibc builds with the release flags:

| Change | Before | After |
| --- | ---: | ---: |
| Production command, bytes | 2,944,064 | 2,931,960 (−12,104) |
| Instructions of `run types` | 383.6 M | 355.0 M (−7.5%) |
| Instructions of `run mixed` and `run interpolate` | 69.1 M, 202.8 M | −0.6%, −0.9% |
| Instructions of `check`, and `run` of `loop`, `aliases`, `inline` | | within +0.2% |

#### Profile-guided production command

29 December. The static Linux x64 production command is built by [tools/pgo.py](../tools/pgo.py): once to count what it executes, then again with those counts. The release, the CI build that rehearses it and the musl budgets job all use it. The user approved the size it costs. Other platforms and developer builds are built once.

| Question | Answer |
| --- | --- |
| Where the profile comes from | The same job makes it, from the checked-out commit. None is committed, downloaded, cached or passed between jobs |
| What runs while counting | `check` and `run` of the listed programs under `examples/`, without a grant, with only `HOME` (an empty temporary folder) and the profile path in the environment |
| Tools | `llvm-profdata` of the pinned toolchain, from `rustup component add llvm-tools` |
| Same again | Two local builds of one commit gave identical files |
| What training does not see | `examples/bench` and `benchmarks/types`, which the timed budgets use. Their results are not from programs the build was tuned to |
| Instrumented command | Stays in `target/pgo`. `tools/dist.py` packages `target/TARGET/release` only |

| Static musl, local builds | Once | Profile-guided |
| --- | ---: | ---: |
| Bytes | 2,877,816 | 3,155,704 (+277,888) |
| Median time of the nine VM cases, geometric mean, 9 rounds in turns | 1.00 | 0.80 |
| Instructions of `run mixed`, `types`, `interpolate` | | −15%, −16%, −18% |
| Instructions of `check types` and `check mixed` | | −25% and −20% |

### What a list of every mistake costs

Only a program with a mistake pays for it. Best of four runs of `kscript check FILE --json`, 24 December, optimised developer build on Apple silicon without link-time optimisation. Before, the program was compiled again for each mistake.

| Program | Mistakes | Before | Now |
| --- | ---: | ---: | ---: |
| 6,000 lines of functions | 50 | 1.72 s | 0.07 s |
| The same | 333 | 7.07 s | 0.09 s |
| 6,000 lines with records | 50 | 1.45 s | 0.09 s |
| A script of 3,900 lines | 35 | 0.50 s | 0.06 s |
| 6,000 lines of functions | 0 | 0.03 s | 0.03 s |

[A test](../tests/mistakes.rs) fails when 50 mistakes take six times as long as one. With thousands of mistakes the search stops after a fixed amount of work: 5,000 wrong signatures took 18 seconds, and take 0.2.

### Trimming the CLI without slowing it

22 December, base `2ff98c1`. Rows are local musl builds with `rust-lld`; the CI total is in the table above. [Raw data](../evidence/2026-12-22/cli-trim.json).

| Change | Bytes | Why it was there | Evidence |
| --- | ---: | --- | --- |
| Discard `.eh_frame` in musl release builds ([build.rs](../build.rs)) | −191,736 | Release builds abort on panic, so nothing unwinds. Debug information in the prebuilt standard library makes LLVM emit a table for every function anyway | Machine code unchanged. A panic prints the same message, location and (already empty) backtrace |
| Build maps with `ordered` ([values.rs](../src/values.rs)) instead of `collect` | −105,504 | `collect` into a `BTreeMap` sorts first, and every item type and iterator got its own copy of the sort, about 4 KB each | Heap counts equal on all 11 gated workloads, VM geomean 0.98, instruction counts within 1.35%. `pluck` allocates 10.5% less |

24 December, base `af8ce2db`, for [library bundles](packages.md#decision-one-import-for-several-libraries). The loader grew and the total did not: 2,721,608 to 2,720,616 bytes.

| Change | Why it was there |
| --- | --- |
| One set built by insertion (`distinct` in [values.rs](../src/values.rs)) instead of `collect` | `collect` into a `BTreeSet` sorts first, and each item type had its own copy of the sort, about 6 KB |
| `intersect` and `difference` mark the values both lists hold in the map they already have | They built a second set. 3,000 texts, 20 rounds with `unique`: 26.2 to 24.5 ms at best |
| One sort for lists of JSON values (`sort_values` in [modules.rs](../src/modules.rs)) | Each list had its own copy |
| The symbols of a [packed image](../src/pack_codec.rs) ordered by one pass for each code length | A general sort with its own copy |

23 December: glibc release builds discard `.eh_frame` too, unless they carry debug information (the `profile` job, or `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` for a profiler). Linux arm64 production CLI with the [memory budget](security.md#memory-budget): 2,626,376 to 2,495,288 bytes.

The runtime that built programs carry follows the same rule since 23 December. It also has the few functions it needs of `libgcc_s` instead of loading it, and decodes the program into lists of their exact size. The peak of the web starter fell from 2,984 to 2,824 KiB on Linux arm64 with glibc. A static `libm` is no option on x86-64: it needs private symbols of glibc.

24 December: musl release builds leave out the standard library's unwinder and its reader of debug information. A trace after a panic was already empty, because the tables it needs are discarded. `meter` answers "no frames" in their place, so the linker drops 205 functions (names without their hash) and none of KScript's own. A local build went from 2,992,152 to 2,728,968 bytes. The panic message, its place and the exit status are the same with `RUST_BACKTRACE` unset, `1` and `full`, in a thread and after a stack overflow. Programs from `build --fast` for musl change in the same way. `--native` programs do not: they unwind, so they keep the unwinder and their trace. Release builds for glibc do the same [since the next trim](#one-copy-of-the-same-code).

If a later Rust needs another of these functions, the link fails with names that are defined twice. All of those are in the list already, and the missing one is not named. This prints what the standard library uses. Add what the list in [`meter`](../meter/src/lib.rs) lacks:

```sh
nm -u "$(rustc --print target-libdir --target x86_64-unknown-linux-musl)"/libstd-*.rlib 2>/dev/null | grep -o '_Unwind_[A-Za-z_]*' | sort -u
```

⚠️ Do not share one `--target-dir` between two worktrees when you compare sizes. Cargo takes the other tree's `kscript-meter` for current.

Use `ordered` for a new map from an iterator of pairs. Both keep the last value of a repeated key.

24 December, base `91cddc70`. Each row is a local musl build with `rust-lld` of that change alone.

| Change | Bytes | Why it was there | Evidence |
| --- | ---: | --- | --- |
| Pack the error registry ([codes.tsv](../src/codes.tsv)) as the runtime sources already are | −25,920 | 43 KB of plain text. It is unpacked once, when an error is reported or `kscript explain` runs | `the_packed_registry_is_the_file` |
| One copy of a sort for each item type | −24,608 | Every type, comparison and kind of sort (stable or not) adds about 5 KB. `collect` into a `BTreeSet` sorts too. The decoder of packed sources counts lengths and needs no sort | Same order: text, numbers and places have no equal items that differ |
| Pack `standalone.in` and `vm/cycle.rs` with the other runtime sources | −7,840 | They were added as plain text | `standalone_runtime_sources_match_the_stripped_files` |

[Script arguments, exit codes and uncaught messages](language.md#script-arguments) use about 52,000 of these bytes. On main at `2d5735e5` the CLI goes from 2,992,152 to 2,985,784. Sort with [`maps::sort`](#one-copy-of-the-same-code).

25 December, main `f1d25429`, production command for `x86_64-unknown-linux-musl`, built on GitHub ([run](https://github.com/orimovo/kscript-lang/actions/runs/51725811858)):

| Rust | Long addresses | Short addresses (`-z pack-relative-relocs`) |
| --- | ---: | ---: |
| 1.91.1 | 2,875,440 | 2,734,496, crashes at the start |
| 1.95.0 | 2,758,080 | **2,655,984** |

`build.rs` asks for short addresses in musl builds. The musl of Rust 1.93 and later reads them. [On one machine, in turns](https://github.com/orimovo/kscript-lang/actions/runs/51729582864), 1.95.0 with long addresses takes the same time as 1.91.1: −0.6% on glibc and −0.7% on musl over 12 timings.

| Not adopted | Bytes | Reason |
| --- | ---: | --- |
| `-Cllvm-args=-enable-machine-outliner` | −4.1% | Programs that `kscript` runs take 14 to 18% longer over 12 timings, single ones up to 73% |

#### Packed message texts

2 January 2027, on `main` at `bfff24d0`, production command for `x86_64-unknown-linux-musl`, built on one machine as [tools/pgo.py](../tools/pgo.py) builds it.

| Change | Bytes | Why it was there | Evidence |
| --- | ---: | --- | --- |
| Pack about a thousand messages and help texts ([texts.rs](../src/texts.rs)) | −25,000 | They stood as plain text. One is unpacked with all the others when the first is shown | The same words: a build fails if a packed text differs from the source. A `check` that finds nothing wrong unpacks none (513 sample files). A run that shows an error takes about 0.5 ms more |

A new message is written `text!("…")`. Leave a text plain where a run without anything wrong reads it, and where it is data, such as generated code.

#### One copy of the same code

24 December, base `7422d7b5`, the last row at `31582ea1`. Each row comes on top of the rows before it. Musl bytes are local builds with `rust-lld`. The glibc column takes one part out of the finished build, made in a Debian 12 container.

| Change | musl | glibc | Why it was there |
| --- | ---: | ---: | --- |
| Link x86-64 releases with the LLD of the Rust toolchain and `--icf=all` ([build.rs](../build.rs)) | −16,528 | −10,256 | Functions with equal machine code each had a place of their own |
| Leave out the reader of debug information on glibc too ([meter](../meter/src/lib.rs)) | 0 | −200,822 | It printed a trace that was already empty. This is why the glibc build was the larger one. Without it that build is smaller than the musl build |
| Hash maps of the compiler from [maps.rs](../src/maps.rs) | −94,752 | | The standard table is compiled again for each pair of types, about 3 KB each time |
| `json!` from [json.rs](../src/json.rs) | −65,192 | | The macro of `serde_json` writes the copy of the name, the insertion and the freeing at every key |
| Ordered maps of the compiler from [maps.rs](../src/maps.rs) | −99,312 | | As the hash maps, about 5 KB for each pair of types |
| `maps::sort` for the lists of the compiler | −22,360 | | A sort for each item type, about 4 KB |
| Sort very long lists at once, not item by item | +18,528 | | See the table of times below |

| Rule | Reason |
| --- | --- |
| In the compiler, the editor and the loader, take maps and sets from `crate::maps` and `json!` from `crate::json` | One more type costs some 500 bytes instead of 3 to 5 KB |
| Keep the maps of the standard library in values and in everything a built program carries | One insertion into the middle of a `maps::BTreeMap` moves what comes after it |
| Fill a `maps::BTreeMap` with `collect`, `extend` or `ordered` when a file or a package decides how many names come in. Fill a `HashMap` first where a loop looks names up | They sort once. In a loop of `insert`, names in falling order each move all the others |

25 December, base `7805aa90`, 2,867,688 bytes. The same local musl builds, each row on top of the rows before it.

| Change | musl | Why it was there |
| --- | ---: | --- |
| `arrange` in [values.rs](../src/values.rs) sorts the numbers of the items, and `maps::sort` puts the items in their places | −23,072 | Six more sorts had come in, about 5 KB each |
| A link in a `///` comment looks for its name directly | −3,488 | It made a map of all names of the file for each link |
| `table!` in [values.rs](../src/values.rs) for the methods, the fields and the words from other languages | −22,592 | Each text in a table costs 40 bytes besides its letters: place, length and the address to correct at startup |
| One hasher in [maps.rs](../src/maps.rs), one `Token::error` | −5,184 | Both were copied into their callers |
| `made` in values.rs for `keys`, `entries`, `zip`, `split` and the parts of a map or a text | −4,064 | Each copied the loop of `list`. An iterator that only copies items still has its own |
| `{data:#}` in place of `to_string_pretty` in production | −2,112 | The command has the first writer anyway |
| Together | −60,512 | 2,807,176 bytes |

A native Linux program that calls a method is 21,152 to 23,040 bytes smaller (four programs). One that calls none stays the same.

| Rule | Reason |
| --- | --- |
| Sort with `maps::sort` or `maps::arrange`, also one short list. In values and everything a built program carries, `values::arrange` | `sort`, `sort_by` and `sort_unstable` each bring about 5 KB for a new kind of item |
| Carry a constant table of short texts with `table!`. Write its rows as before | 40 bytes for each text. The plain table takes no room when only `table!` reads it |
| Do not search a `table!` in a loop that runs for each item | A row is cut out of the text when it is read. Checking a file of method calls takes up to 21% more instructions than with plain tables |

One function for every `format!` saved 190 bytes, so it is not there: the bytes are the arguments of each place, not the work.

| Checked against main at `1c3323ea` on GitHub | Result |
| --- | --- |
| Heap calls and bytes of the 11 gated workloads, bytes of the built programs | Equal |
| Instructions of `check mixed` and `check types` | −7.4% and −6.5% |
| Instructions of `run mixed` and `run types` | −0.09% and 0.00% |
| Peak memory of `types` and `aliases` on the VM | −8% to −13% |
| Programs from `build --fast` for glibc | 1,965,728 to 1,945,528 bytes, the same memory within the spread of the runs, 1% fewer instructions to start |

The review of this change found long lists in falling order that took much longer. `a_lock_with_very_many_names_in_falling_order_is_refused_at_once` and `many_names_in_falling_order_take_no_longer_than_rising_ones` guard them. Best times of `check` on a Mac, in ms:

| Input | Before the trim | First version | Now |
| --- | ---: | ---: | ---: |
| A `kscript.lock` of 4 MB with 633,604 names | 72 | over 100,000 | 60 |
| 60,000 texts in one `oneOf` rule | 30 | 902 | 28 |
| 60,000 numbers in one `oneOf` rule | 19 | 275 | 19 |
| 33,750 declared errors | 262 | 1,200 | 219 |
| 18,000 names from one import | 249 | 378 | 251 |
| 16,875 structs in mixed order | 768 | 924 | 743 |

| Left for later | Bytes | Why not now |
| --- | ---: | --- |
| Packed relocations on glibc (`-z pack-relative-relocs`) | −121,734 | Only glibc 2.36 and later start such a program. The developer command starts on 2.34 today, so on Ubuntu 22.04 too. The [platform contract](compiler.md#platform-contract) would allow it |
| Packed relocations on musl | about −115,000 | See above: the loader of musl 1.2.3 cannot read them |
| Fields of a rule from `maps.rs` in the compiler | about −12,000 | Four branches change `refinement.rs`. Built programs keep the maps of the standard library, so each crate needs a name for its own |
| A boxed error in the compiler (`Result<T, Value>`) | up to −80,000 | Changes most functions of the compiler |
| One function that makes a `String` from a literal | about −40,000 | Changes about 1,150 places |
| The same link settings on Linux ARM64 | not measured | `rustc` does not use its LLD there by default |

⚠️ External profilers and debuggers cannot unwind these release binaries. Profile a host build with debug information, as the `profile` job does. `cargo test --release --target x86_64-unknown-linux-musl` links unit tests with the same script, so a failing test there aborts the run; CI has no such job.

## One language in every profile

Build profiles differ by capability, never by language. A program the developer CLI accepts must mean the same to the production CLI and to a standalone build. JSON and base64url were gated behind `host` to stay under the production size budget, so the production CLI reported `KS_METHOD` for them. They are now in every profile and `cli_bytes` rises from 2,100,000 to 2,150,000.

| Option | Outcome |
| --- | --- |
| Gate the feature behind `host` | Rejected. One source file behaves differently by profile |
| Move it to a library | Right for helpers written in KScript. Parsing untrusted JSON needs the bounded native parser |
| Raise the budget | Chosen. Standalone programs still carry the parser only when they call it |

Permissions, host services and developer tools stay profile-selected: those are capabilities. CI sizes decide.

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

**Unwinding audit.** Nothing in `src` calls `resume_unwind` or `set_hook`. Since 22 December [ahead.rs](../src/ahead.rs) calls `catch_unwind` around the work of a helper thread, and [parallel.rs](../src/vm/parallel.rs) checks a `.join()`. Both only help where a panic unwinds: tests, debug builds and `--native` programs. Elsewhere such a panic ends the process like any other. `tests/connect.rs` uses `catch_unwind`, but cargo always builds tests with unwinding. The scoped `--serve` workers in [system.rs](../src/system.rs) ignore a worker's result, so a panic there used to end one worker and now ends the process. Production servers run as standalone images, which already abort; the production CLI has no `serve`.

Native standalone programs are built by `rustc` from emitted source, so the CLI profile does not change them (identical bytes, timings within noise).

⚠️ A panic now aborts the process. Before, a panic in one `--serve` worker thread unwound that thread only. Standalone programs (`profile.image`) already abort.

Not measured: HTTP requests per second. `hostReceive` runs only on Linux, so the [HTTP benchmark](../benchmarks/http/bench.py) cannot run on this host. Repeat it on Linux before treating request latency as unchanged. The VM `interpolate`, `mixed` and `types` cases exercise the same hot path.

### Native release builds

`kscript build app.kscript --out app --native --release` adds fat link-time optimization and one code generation unit. The [issues application](../benchmarks/application/issues.kscript) for `x86_64-unknown-linux-musl`, Rust 1.91.1, medians of five alternating clean builds on a 4-core GitHub runner (23 December):

| Measure | `--native` | `--native --release` | Change |
| --- | ---: | ---: | ---: |
| File | 2,235,784 bytes | 1,810,056 bytes | −19.0% |
| Build time | 22.56 s | 26.73 s | +18.5% |
| Build CPU time | 34.79 s | 26.78 s | −23.0% |
| Peak RAM, `rustc` | 659,536 KiB | 613,568 KiB | −7.0% |
| Peak RAM, linker | 117,460 KiB | 84,328 KiB | −28.2% |

`rustc` does the link-time optimization itself, so its peak is the one that matters. Instructions per request rise 1.2% to 1.9%, and server CPU time stays within the 10% investigation threshold. It makes files smaller, not requests faster.

### Unused library functions in applications

An app that imports a library but calls one function:

| Path | Unused exports shipped? |
| --- | --- |
| Native build (`rustc`) | No. Host modules only they use are left out [since 23 December](../src/native.rs) |
| Fast image build (developer CLI) | No since the [prune pass](../src/prune.rs) |
| `kscript run` (VM bytecode) | Loaded, not shipped |

400 unused functions in one imported library, macOS arm64, median of 7 runs:

| Fast image | Size (bytes) | Peak RSS (bytes) |
| --- | ---: | ---: |
| No unused functions | 793,056 → 793,056 | 1,884,160 → 1,867,776 |
| 400 unused, before → after | 1,039,296 → 793,056 | 2,179,072 → 1,867,776 |

The pass keeps bodies reachable from the entry through calls, function values and method tables, with their argument layouts. Native builds use the same walk but keep every function's original number, so failures name the same place. The issues application for x64 musl went 2,235,784 → 2,208,648 bytes (−1.2%) and built 4.3% faster. Strings and rules of unused code stay.

### What a native program leaves out

24 December, base `729430ce`. Bytes of the programs that `tools/performance.py` builds, as local x64 musl builds with `rust-lld`. On GitHub the last two columns are 8 bytes lower for each program. The limit stays 1,100,000.

| Program | main | With script arguments | Now |
| --- | ---: | ---: | ---: |
| startup | 603,408 | 1,091,760 | 624,240 |
| blocks | 626,064 | 1,094,800 | 646,832 |
| imported | 990,288 | 1,104,208 | 726,576 |
| interpolate | 624,112 | 1,106,704 | 644,688 |
| aliases | 998,800 | 1,113,840 | 764,496 |
| types | 1,061,744 | 1,123,216 | 886,096 |

Reading the words after a program's name pulled the whole type system into every program. On main, one comparison did the same. What brought it in, measured in this order on `types`:

| Change | Bytes | Why it was there |
| --- | ---: | --- |
| The compiler writes what `main` takes (`WANTS`) and whether anything throws (`THROWS`) into the program. Both are constants, so the linker drops the rest | −19,360 | A program without parameters carried the parser of every type |
| Generated code calls the part of an operator that it needs: `equality`, `order`, `member` or `arithmetic` | −6,944 | `binary` holds them all, and `in` calls every method of every type |
| The checks of a rule call `equality` and `order` | −198,016 | The same. A rule has no other operators |
| A rule without fields starts with an empty map | −12,800 | Code that fills a map |

A program that takes no arguments still refuses every word. It has a small refusal of its own for that. A program with parameters also knows the capital letters of every alphabet, 17,376 bytes, so `--ИМЯ` is told of `--имя`. Heap calls and bytes of the 11 gated workloads are equal to main. Times against main: 1.00 in the VM and 0.99 for built programs, the geometric mean of the medians of 12 paired rounds on a busy Mac.

In code that a built program carries, call the narrow part when the operator is known, not `Val::binary`. For a map that you made, read `fields.get(..)`, not `Val::field`.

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

## History

Earlier reports are retired. Each is available at its git revision.

| Report | Measured revision | Headline | Source |
| --- | --- | --- | --- |
| 0.1.3, 15 December | [3cf85a8](https://github.com/orimovo/kscript-lang/commit/3cf85a8802ff7190010fe4a3849eec66fc3d73b1) | Faster process medians than Go and PHP on seven workloads, two EPYC series | [report](https://github.com/orimovo/kscript-lang/blob/624c124/docs/performance-2026-12-15.md) |
| 0.1.4, 15 December | [aad6c7d](https://github.com/orimovo/kscript-lang/commit/aad6c7d00af6ed37a616110928408bbeadd95200) | Led Go in all 14 process comparisons; native builds | [report](https://github.com/orimovo/kscript-lang/blob/624c124/docs/performance-0.1.4.md) |
| 0.1.5, 16 December | v0.1.5 | Prebuilt-runtime builds: milliseconds instead of seconds | [report](https://github.com/orimovo/kscript-lang/blob/624c124/docs/performance-0.1.5.md) |
| HTTP issue report, 16 December | pre-integration | Go led eight-client HTML throughput; KScript used the least RAM. Reports in [benchmarks/application](../benchmarks/application/run.py) | [report](https://github.com/orimovo/kscript-lang/blob/624c124/docs/application-benchmarks.md) |
| Interpolation, validated types, peers, 15 December | `c6265a5`…`82d6acf` | Interpolation about 45–49% faster; type reuse about 37% faster | [performance.md at 624c124](https://github.com/orimovo/kscript-lang/blob/624c124/docs/performance.md) |

Open comparisons: the complete issue tracker with real persistence, authenticated access, writes and jobs on disposable data; framework peers; TLS and keep-alive; sustained load at a common p99 limit.
