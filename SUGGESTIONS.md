# Performance suggestions for KScript contributors and agents

## Not now: the libraries twice in an install

A developer install holds the libraries twice: as text in `kscript-libraries-v1.json`, which `lib add` writes from, and as packages in the store. About 3 MB. Once `lib add` and `make` read the store, the catalogue can drop the text.

## Implementation status

Updated 24 December 2026. **7 of 11 implemented** in this repository. An experiment on another backend counts as evidence for testing an idea here.

| ID | Suggestion | Status | Milestone | Evidence or next acceptance test |
| --- | --- | --- | --- | --- |
| 1 | [Bounded interpolation](#1-write-interpolated-values-into-one-bounded-string) | Implemented | 2, 4 | [Renderer](src/values.rs), [parity tests](tests/interpolation.rs), [follow-up measurements](https://github.com/orimovo/kscript-lang/blob/624c124/evidence/2026-12-15/scalar-text-pairs.json) and [CI budgets](benchmarks/budgets.json) |
| 2 | [Prepared statements](#2-reuse-prepared-postgresql-statements-per-physical-connection) | In progress | 5 | [Local PostgreSQL statements](https://github.com/orimovo/kscript-libraries/blob/main/services/src/storage/pg.rs) are cached per connection. The 30-call versus three-query comparison remains open. |
| 3 | [Escaped rows](#3-render-simple-rows-directly-into-escaped-output) | Proposed | 5 | Verify byte-for-byte escaping, layouts, cancellation and backpressure in the template renderer. |
| 4 | [Connection reuse and request verification](#4-reuse-outbound-connections-and-verify-every-signed-request) | In progress | 5 | The [outbound client](https://github.com/orimovo/kscript-libraries/blob/main/services/src/client.rs) reuses connections per worker. Test signed request verification and pool isolation. The token optimisation has inconclusive results. |
| 5 | [Interrupted writes](#5-treat-interrupted-writes-as-a-correctness-gate) | Proposed | 4, 5 | Exercise disconnects and rollback against the future database host. Verify rows and pool recovery after every burst. |
| 6 | [Abort on panic](#6-abort-on-panic-in-the-production-cli) | Implemented | 4 | −169,888 CLI bytes, VM geomean 0.95. [Measurements](docs/performance.md#production-cli-size-opt-level-and-panic-strategy), [worker threads](src/system.rs), [worker regression](tests/service_workers.rs), [raw data](evidence/2026-12-17/opt-level-panic.json) |
| 7 | [Prune unreachable library functions from fast images](#7-prune-unreachable-library-functions-from-fast-images) | Implemented | 4 | 400 unused functions: fast image −246 KB. [Pass](src/prune.rs), [test](tests/fast_build.rs), [measurement](evidence/2026-12-18/fast-image-pruning.json) |
| 8 | [Entropy-coded runtime sources](#8-entropy-code-the-runtime-sources-embedded-for-native-builds) | Implemented | 4 | −28,864 CLI bytes. [Codec](src/pack_codec.rs), [native build tests](tests/native.rs), [measurements](evidence/2026-12-17/runtime-source-pack.json) |
| 9 | [Drop unwind tables and duplicate map sorts](#9-drop-unwind-tables-and-duplicate-map-sorts) | Implemented | 4 | −290,896 CLI bytes (CI). [Link script](build.rs), [`ordered`](src/values.rs), [test](src/values/tests.rs), [measurements](docs/performance.md#trimming-the-cli-without-slowing-it), [raw data](evidence/2026-12-22/cli-trim.json) |
| 10 | [Small requests](#10-do-no-work-that-a-small-request-does-not-need) | Implemented | 4 | 38,971 fewer instructions for a health request on x86-64 (−17.3%), 15,905 on arm64 (−7.9%). [Host](src/sockets.rs), [values](src/values.rs), [tests](src/system/tests.rs), [raw data](evidence/2026-12-24/request-instructions.json) |
| 11 | [Build a list constant once](#11-build-a-list-map-or-struct-constant-once) | Implemented | 5 | 100,000 reads of a 1,000-item list: 3,693 ms to 26 ms. [Instructions](src/vm.rs), [test](tests/constants_in_functions.rs), [timings](evidence/2027-01-01/constant-reads.json) |

Update the row and the numbered entry in the same change as the implementation. Use **Proposed**, **In progress**, **Implemented**, **Rejected** or **Superseded**. An implemented row links to code and regression tests. Keep any remaining measurement gaps visible.

The shared formatter is the first measured and adopted change in this Rust runtime. The application results came from a separate KScript-to-Go prototype. Use them to select experiments for Rust. The [Rust HTTP measurements](docs/performance.md#serial-http-health-check) cover a small health check. Application workloads need separate comparisons.

Read [progress](PROGRESS.md), [compiler design](docs/compiler.md), [security boundaries](docs/security.md) and the [measurement protocol](docs/performance.md) first. Preserve the checked execution model and compare identical work before changing defaults.

## Adding an entry

Use the [required template and evidence rules](CONTRIBUTING.md#adding-a-performance-suggestion). Include status and scope, problem, hypothesis, evidence, reproduction steps, results and limits, and a decision with the next test. Label unmeasured ideas explicitly. Link each measured claim to raw observations and an analysis command. Keep superseded results and explain exclusions.

Raw captures for the experiments below are retired from the tree; see the [evidence index](evidence/README.md).

## 1. Write interpolated values into one bounded string

**Implemented** 15 December 2026 ([change](https://github.com/orimovo/kscript-lang/commit/1d3d6d0bdc98ddb79fb535d11acf6d0159d0079c), [renderer](src/values.rs), [tests](tests/interpolation.rs)). Each value's size is tracked separately and the current operand is validated even when the result is full, so the caller sees the same error. No HTML escaping. Against `c6265a5`, elapsed time fell 48.2% (warm VM) and 49.3% (native) ([raw pairs](https://github.com/orimovo/kscript-lang/blob/624c124/evidence/2026-12-15/formatter-pairs.json), `python3 -B evidence/2026-12-15/check_release.py`). Sharing immutable text at `3bfb5c0` cut memory but left simple native interpolation 6.2% slower than `7fafa49` (first 32.8%); track it apart from the speedup (`check_scalar.py`). In 0.1.3 the static Linux VM limits were missed, then met with short byte copies, direct small integers and one kept allocation of at most 128 bytes per thread; CI checks GNU and static separately. The original isolated trial (−31.4% VM, −33.4% standalone over 30 pairs) is at [624c124](https://github.com/orimovo/kscript-lang/tree/624c124/evidence/2026-12-15). Repeat the measurements on Windows and macOS.

## 2. Reuse prepared PostgreSQL statements per physical connection

**In progress in the optional SQL provider.** [Go driver samples](https://github.com/orimovo/kscript-lang/blob/624c124/evidence/2026-12-15/http.csv) · [Binary identities and SQL counts](https://github.com/orimovo/kscript-lang/blob/624c124/evidence/2026-12-15/runs.json)

**Milestone 5, after the database host interface exists.** A separate Go backend ran the same generated ten-read handler with three database configurations. Each request issued ten sequential, parameterised statements. Four rounds at 16 connections gave these median requests per second.

| Application CPUs | pgx defaults | pgx exec mode | database/sql with lib/pq |
|---|---:|---:|---:|
| 4 | 5,846 | 3,323 | 2,815 |
| 8 | 5,244 | 3,158 | 2,357 |

The first two columns used the same executable. Exec mode also changes wire formats. The third changes pooling and row decoding. The observed gap motivates separate tests of preparation, protocol and conversion. It does not establish the benefit of any one mechanism in Rust.

- Lower static SQL to a checked query descriptor and bound parameters. Keep dynamic values out of SQL text. Use scoped database handles and recheck authority at execution.
- Bound the statement cache on each physical connection. Respect parameter types, session state, connection replacement, schema changes, pool reset and transaction boundaries. Never cache a result as a substitute for executing the query.
- Keep ten sequential reads and one ordered ten-row query as distinct workloads. For three requests, verify 30 versus 3 calls and 30 rows in both cases through PostgreSQL counters. Compare single reads, pool saturation, failure recovery and p99 latency.

## 3. Render simple rows directly into escaped output

**Proposed for Rust, milestone 5.** [Go report samples](https://github.com/orimovo/kscript-lang/blob/624c124/evidence/2026-12-15/http.csv) in the `improved` suite, path `/report`.

The Go prototype replaced per-row maps and general formatting with a checked column layout and an escaped output buffer. At four and eight CPUs, paired report throughput rose **149.5% and 124.8%** and CPU per request fell **62.1% and 62.7%**. The prototype also changed the result format, so measure those changes separately in Rust.

For a simple, statically known template, resolve field positions once per result layout. Validate names, types and nullability. Escape text before advancing the driver cursor. Cap the output and preserve backpressure. Fall back to normal rendering for unsupported layouts or contexts. Require byte-for-byte tests covering Unicode, quotes, markup characters, nulls, duplicate or reordered columns, empty results and trailing newlines. Test cancellation and late database errors before sending a partial success response.

## 4. Reuse outbound connections and verify every signed request

**In progress in the optional client, milestone 5.** [Go request samples](https://github.com/orimovo/kscript-lang/blob/624c124/evidence/2026-12-15/http.csv) in the `improved` suite, paths `/api/external` and `/api/me`.

The Go follow-up retained more idle connections per upstream. CPU per request fell about 47% while throughput rose only 0.7–1.2% on a delayed upstream. Test connection reuse, handshake counts, deadlines, cancellation and bounded response bodies. Isolate pools by authority and relevant transport settings. Enforce destination and redirect policy on each operation.

Reusing HMAC working state and reducing parsing changed JWT throughput by **−6.5% at four CPUs and +3.1% at eight**. Treat that as inconclusive. Verify signatures, algorithm, expiration and typed claims on every request. Test key changes, wrong signatures, expired tokens and numeric versus string subjects. Avoid caching an authentication decision.

## 5. Treat interrupted writes as a correctness gate

**Proposed for Rust, milestones 4 and 5.** [Disconnect results](https://github.com/orimovo/kscript-lang/blob/624c124/evidence/2026-12-15/disconnects.json) · [SQL statement counts](https://github.com/orimovo/kscript-lang/blob/624c124/evidence/2026-12-15/writes.json)

The first Go field run reported zero HTTP errors but left 55 rows. A separate three-burst test found eight new rows in that build, 29 in the second build and zero in a revised build. The revision let an already-started mutation sequence finish within a bounded deadline after client disconnect. A timeout or statement failure can still leave partial effects.

Define cancellation at the host interface. Preserve cancellation before work starts. Use explicit transactions when atomicity is required and verify rollback. Do not silently change a script's commit boundaries or detach arbitrary tasks. Check row counts before and after **each** server's load, including abrupt disconnects. Verify all five CRUD statements per completed request, pool recovery and isolation of the next borrower.

## 6. Abort on panic in the production CLI

**Implemented.** `panic = "abort"`: 2,093,768 → 1,923,880 bytes, VM geomean 0.95, worst 1.01. Rejected: `opt-level = "z"` (−106 KB, VM 1.1–3.1× slower), dependencies at `z` (no saving). Limit: a panic kills the whole process; HTTP requests per second unmeasured (Linux only). Reproduce: [opt_compare.py](benchmarks/build/opt_compare.py), [evidence](evidence/2026-12-17/opt-level-panic.json).

## 7. Prune unreachable library functions from fast images

**Implemented** ([prune.rs](src/prune.rs)): only bodies and argument layouts reachable from the entry go into a fast image. 400 unused functions: image 1,039,296 → 793,056 bytes, median peak RSS 2,179,072 → 1,867,776 (macOS arm64). Native builds: `rustc` removes the functions, and since 23 December the emitter leaves out host modules only they use (issues app −27,136 bytes, x64 musl). Limits: unused strings and rules stay, `kscript run` is unchanged, the issues app was not re-measured. Reproduce: `cargo test --features fast-build --test it fast_build::`, [measurement](docs/performance.md#unused-library-functions-in-applications).

## 8. Entropy-code the runtime sources embedded for native builds

**Implemented.** [build.rs](build.rs) drops whole-line comments and blank lines; [pack_codec.rs](src/pack_codec.rs) stores one stream with longest-match copies and canonical Huffman codes. 131,815 bytes of source now take 29,096 (was 64,826), CLI −28,864 (musl, `rust-lld`, main `48ea1b7`); source growth costs about 22% instead of 49%. Decoding adds a few milliseconds to `kscript build` only. Reproduce: build with and without the commit, compare `target/.../out/runtime.pack` and the CLI.

## 9. Drop unwind tables and duplicate map sorts

**Implemented.** musl CLI 2,966,296 → 2,675,400 bytes in CI, no workload slower or heavier. Tables are dropped from musl release builds only. Next candidates: packed relocations after a Rust upgrade (−114,880), identical code folding (−64,928). [Measurements and rejected options](docs/performance.md#trimming-the-cli-without-slowing-it).

## 10. Do no work that a small request does not need

**Implemented.** "starter fast / request health" had risen from 201,608 to about 224,000 instructions ([measured](evidence/2026-12-24/request-instructions.json)), mostly buffers cleared on each read and close. x86-64 now: health −17.3%, page −10.2%, html −11.0%, template −5.4%, json −14.0%; arm64 −2.8% to −7.9%; program +136 bytes on x86-64. Processor time on arm64 showed no clear difference. Next: lower the baseline to CI run 51678173691's figures; re-checking a short text's UTF-8 on each read (about 5,600 instructions) needs another storage. [Commands and what did not help](progress/2026-12-24-request-instructions.md).

## 11. Build a list, map or struct constant once

**Implemented** 1 January 2027, measured on Linux x64. A [hidden function](src/compiler/constants.rs) makes each such constant. A read first looks in a table of the run (`Cached`), and the first one calls the function and keeps its value (`Keep`), in `kscript run` and in both kinds of built program. Values copy when changed, so nobody sees that they share one ([test](tests/constants_in_functions.rs)).

Without the table, 100,000 reads of one item of a 1,000-item list took a median 3,693 ms in a built program against 49 ms with the list as a parameter. With it they take 26 ms in a built program, 28 ms in a `--fast` one and 22 ms in `kscript run`, against 39 ms and 28 ms for the parameter. The executable grew by 2,696 bytes ([raw timings and sources](evidence/2027-01-01/constant-reads.json), five runs each, not profile-guided). Not measured: Windows, macOS and peak memory.

## How to decide whether Rust beats the competition

The application evidence came from the original KScript repository's local `benchmarks/application/runtime-results/phase37` experiments on Linux x86-64. The C# parser emitted handlers for Go 1.25.14 with pgx 5.7.6. Short runs used 16 clients, four reversed and rotated rounds, one second of warm-up and two timed seconds per sample, or three for driver controls. VM contention varied. The local reports are outside this repository. Repeat the tests on the Rust implementation before making performance claims.

Use the same fixtures, data, query counts, authentication checks, external delay and resource budgets for Rust VM, Rust native output, existing KScript, handwritten Go, Fastify, ASP.NET, FrankenPHP and FastAPI. Cover single read, ten reads, JWT, CRUD, external API, escaped HTML and the ordered set query. Publish median and tail latency, CPU per successful request, memory, errors, row deltas, raw samples and revisions. Compare cold builds, process startup and warm execution separately. Repeat close outcomes under low contention. Report losses and reject faster runs that change observable work.

## Appends to a text are done in place

`s += x` and a view's `<k:for>` no longer copy the whole text each time: 1 MB built by 100-byte appends took 999 ms and takes 4 ms, and a view of 10,000 rows took 263 ms and takes 17 ms. Not done: `s = s + a + b`, a field or an item of text. [Measurements](progress/2027-01-02-append-in-place.md).

## A write of a struct's field checks the whole struct

`this.count += 1` copies the struct, writes, and checks every field and rule again ([writing a field](docs/language.md#writing-a-field)). Measured on Linux x64, release build: 200,000 writes to a struct of one field take 0.11 s, against under 0.01 s for a local. To try: check only the field written and the rules that name it, where nothing else of the struct can have changed.
