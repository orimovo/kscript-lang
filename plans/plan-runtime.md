# Runtime implementation plan

These proposals cover [milestones 4–6](../docs/roadmap.md). Start with a sequential reference and record its results before changing scheduling or code generation. Each stage can ship independently behind a development switch. Keep release defaults unchanged until parity, independent security review and the [performance gates](../docs/performance.md) pass. Paths below belong to kscript-lang unless prefixed with kscript-libraries.

## 1. Join independent expressions within one scope

Prototype one expression in [the grammar](../docs/language.md). The functions below stand for independent, pure calculations over a previously authorised issue.

```text
let summary = parallel {
    heading: formatHeading(issue),
    estimate: estimatePoints(issue)
}
return "{summary.heading} ({summary.estimate})"
```

In src/syntax.rs recognise contextual `parallel` before a brace in expression position. Require at least one unique name and a value per entry. In src/compiler.rs bind every expression against the enclosing environment. Infer a record with the declared field order and individual result types, including nullability and refinements. A sibling is never in scope. Reject duplicate fields, mutable captures, shared handles, escaping control flow and effects that cannot be proved safe, including through indirect calls. Keep existing identifiers and scoped library blocks working. Test byte spans, formatter round trips, completions in src/lsp/ and offline explanations in src/agents.rs.

Lower each entry to a child function with explicit immutable inputs and a result slot. Implement sequential execution first, then a bounded executor shared by src/vm.rs, src/image_runtime.rs and generated code through src/native.rs and src/standalone.in. Keep heap ownership local to each worker. Copy bounded values across the join until immutable sharing has a measured benefit. Preserve child references during pruning in src/prune.rs. Never expose thread identity, completion order or task handles.

- Charge queued work, live children, depth, instructions, allocation, copied bytes and host calls against shared request limits. Reserve capacity before allocation. Reject over-limit groups before dispatch. On worker saturation let the caller run ready work so nested joins can progress on one worker. Bound the global queue and apply admission backpressure across requests.
- Propagate the earliest deadline, request disconnect and parent cancellation to descendants. Poll at dispatch, loop back edges, calls and bounded intervals inside long operations. Stop admitting work on failure, signal siblings, join all children and release reservations before returning. Report the first failing field in declaration order among observed failures with its source range. Preserve secondary failures in that order and exclude sibling cancellation noise. External cancellation takes precedence. Return no partial record.
- Initially allow pure work only. Later admit explicitly cancellable reads through src/host.rs with the caller's effective grants intersected with package policy. Require bounded I/O, cancellation acknowledgement and cleanup in kscript-libraries/services/src/storage/pg.rs before enabling database reads. Exclude transaction sharing and irreversible writes. Keep durable dispatch in kscript-libraries/libraries/kscript-job and kscript-worker.

Add tests/parallel.rs with controlled barriers and a fake clock. Force reversed completions, simultaneous errors, cancellation before dispatch and during work, exhausted budgets and a disconnected client. Assert zero surviving children, returned pool capacity and an unaffected next request. Compare VM, fast and native results with sequential fixtures. Migrate only independent bindings. Leave dependent calls in sequence.

```text
let issue = readVisibleIssue(viewer, id)
let heading = formatHeading(issue)
let estimate = estimatePoints(issue)
```

Keep the visibility check outside the group. Roll back by restoring the two individual bindings.

**Prototype: cancellable reads (step 11, tests only).** [src/reads.rs](../src/reads.rs) reads a group of granted files on the caller and up to three helpers. No program can reach it: a `parallel` entry still refuses every host operation in every build.

| Part | Behaviour |
| --- | --- |
| Grants | The caller's read grant and the package's permission are both needed. Each name passes the same check as `hostRead`. Helper threads hold no grants |
| Limits | 16 entries, 1 MiB each, three helpers for the process. A full pool reads in order on the caller. Too many entries open nothing |
| Failure | Stops only later entries, so the failure reported is the one reading in order would meet, except a deadline. Later failures are listed best effort. No partial result |
| Cancellation | Polled before each open and each 8 KiB transfer. Every thread has ended and every file is closed before the group returns. `KS_CANCELLED` takes precedence |
| Not covered | Interrupting one transfer inside the operating system (slow network disks). Database reads |

Before a program can use it: admitting `hostRead` in `parallel` changes the language, which must then hold in [every profile](../docs/performance.md#one-language-in-every-profile) (owner decision), and the executor must pass its cancellation and the caller's grant down.

**Decided 21 December (user).** `parallel { ... }` parses in every build and runs sequentially, keeping [one language in every profile](../docs/performance.md#one-language-in-every-profile).

**Built (step 11, unreleased).** `tests/parallel.rs` records the sequential reference on the VM and both standalone builds. The syntax, binder, purity rejection and sequential lowering are in ([rules](../docs/language.md#parallel-blocks)).

**Differs from the sketch above.** Entries are compiled inline in the enclosing frame, not as child functions: a child frame would turn known local functions into dynamic calls and drop null narrowing. The VM executor keeps them inline too: it runs an entry's range with a copy of the frame it reads, so step counts and call depth do not change.

**Bounded executor (experimental).** Behind the `parallel-exec` cargo feature, which no released build enables, `kscript run` joins a block's entries ([executor](../src/vm/parallel.rs)).

| Part | Built |
| --- | --- |
| Scheduling | The caller plus up to three helpers, a process-wide limit, no queue. With no helper free the entries run in order, so nested joins progress |
| Parity | A join is speculation on pure work. Any failure, limit or uncopyable value discards it and the entries run in order, which gives the failure, position and step budget. No second attempt follows in that execution |
| Limits | Depth, locals, value stack and live captures as in order. At most 64 entries are joined. Each side copies at most 100,000 values, 4 MiB and 32 levels. Copies are bounded, not charged as steps |
| Cancellation | A failed or over-budget entry signals its siblings, polled every 1,024 steps. Every thread ends before the block does. The run deadline is inherited |
| Effects | Child threads have no host grants |
| Not joined | Any program with an index assignment (its cost depends on shared storage), function values, attached methods, IP and other domain values, blocks with fewer than two entries that call or loop, `--gc-stats`, the debugger, `kscript test`, standalone image and native builds |

**Left.** Cancellation reaching nested joins, uncharged speculative work near a deadline, joining in standalone builds, charging copied bytes, disconnect propagation, secondary failures in declaration order (the rerun reports only the first), the performance gates, using cancellable reads in a block, result field names in editor completion.

## 2. Define a portable intermediate representation

[Today's compiler](../docs/compiler.md) exposes inspection JSON and a private image codec in src/image_codec.rs. Keep both separate from the proposed interchange format. Introduce src/ir/ between checked lowering and backend emission. Start with constants, local slots, branches, checked arithmetic, typed calls and returns. Add exceptions, refinements, structured groups, cancellation checkpoints and effect declarations before moving applications. Cross-check each migrated operation against the existing path. Reject unsupported programs explicitly in the prototype.

Specify fixed-width little-endian fields, UTF-8 strings, stable numeric operation IDs, symbolic host imports, typed block parameters and module-relative byte ranges. Exclude pointers, native enum layouts, credentials and resolved permissions. Include magic, major/minor version, required features, host ABI, section lengths and integrity digest. Reject incompatible majors, unsupported semantics and unknown required sections. Skip only length-delimited optional metadata within a compatible major. Never reuse retired IDs. Publish reader/writer fixtures for each supported pair and test older readers against newer output. Rebuild incompatible caches from trusted locked sources. Keep the prior runtime and matching image together for rollback.

Before execution, bound total and decoded sizes, counts, nesting and verifier work. Validate indices, control-flow joins, initialisation, result types, captures, limits and transitive effects. Recheck provenance, lock and host grants independently of the digest. Keep external loading disabled pending review. In tests/portable_ir.rs compare reproducible encodings across machines, round trips and differential execution. Fuzz truncation, overflow, invalid branches, forged effects and malformed source maps. Require bounded rejection before any host call.

**Prototype (step 11, tests only).** [src/ir/](../src/ir/mod.rs) lowers a checked program to version 1.0 of the format, encodes, decodes, verifies and runs it on the VM. No build can write or load a module.

| Part | Built |
| --- | --- |
| Slice | Constants, locals, branches, ranges, checked arithmetic, comparison, interpolation, typed calls, returns, `echo`. Plain `int`, `float`, `bool`, `string` and their nullable forms. Anything else is refused by name |
| Shape | Basic blocks that state the type of every local and operand on entry, so checking is one linear pass |
| Versions | Another major, an unknown required feature, host ABI, section or operation is refused. An unknown optional section is skipped. Recorded 1.0 bytes must stay the same |
| Limits | 4 MiB, 4,096 functions, 65,536 blocks, 262,144 instructions, 4,096 locals, 1,024 operands and 8,000,000 verifier steps |
| Checks | Types, initialisation, control flow, declared effects against those reached through calls, source ranges, SHA-256 (damage only, not origin) |
| Parity | Same output, failure code, source range and step count as the checked program. Loops the VM folds are compared for output only |

Differs from the sketch: tests live in `src/ir/tests.rs`, because the crate has no library to test from outside. A found case: a range that exits backwards passed the first verifier and panicked the VM. It is now refused.

**Left.** Host imports, exceptions, refinements, records and lists, structured groups, cancellation checkpoints, provenance and grant checks, a committed fuzz target beyond the seeded changes (including loop folding on altered modules), measurements. External loading stays off pending review.

## 3. Compare the same issue tracker

Retain benchmarks/application/run.py and its in-memory GET fixtures as a separate series. Its PHP development server cannot supply PHP-FPM results. Add benchmarks/application/tracker/ with a shared seed, migrations, golden responses and a driver adapted from benchmarks/application/client.go. Reuse the team boundary in examples/issues/packages/issues/src/index.kscript and test routing through kscript-libraries/libraries/kscript-routes. Agree the following fixture contract with the application owner before timing.

| Request | Required work and assertion |
| --- | --- |
| GET /issues/7 | Authenticate, resolve membership, query by team and ID, render escaped issue details and verify status, content type and response bytes. Seed a second team with the same ID and a distinct title. |
| POST /issues/7/close | Authenticate, verify CSRF and permission, conditionally close the open row and insert one IssueClosed outbox event in one transaction. Verify the committed row and event after a successful response. A repeated close must produce 409 for the stale revision with no extra event. |

Exercise denial, missing records, concurrent closes, rollback and disconnects outside timing. For write throughput give each request a distinct seeded team with its own open issue 7. Reset between batches outside the timed interval. Count actual transitions. Report hot-row contention and retries separately. Reject samples with incorrect responses, cross-team leakage or unexpected final state.

Compare KScript VM, fast and native builds with Go net/http, plain PHP and Laravel on PHP-FPM behind a FastCGI proxy and Laravel Octane with a pinned server. Use the same ingress, PostgreSQL snapshot, isolation, query semantics, authentication, rendering, logging, connection limits and CPU/RAM quotas. Document worker counts, OPcache, pool reuse, framework middleware and unavoidable proxy differences. Disable response caches. Validate persistent workers across alternating identities.

Run cold starts separately. Warm all peers equally, alternate trial order and repeat paired read, write and fixed mixed loads at one client and increasing concurrency through saturation. Record offered load, completed requests per second, p50/p95/p99, timeouts, errors, CPU per success, whole-service peak memory, database calls and pool waits. Check client headroom. Store commands, revisions, versions, hardware, raw samples and spread under evidence/. Report overlapping noise as inconclusive. Keep build time and archive size separate. No speedup is assumed.

## 4. Qualify platforms and acceleration

Use the [platform matrix](../docs/compiler.md#platform-contract) to track compiler host, executable target and library service support separately. Run golden programs on Linux GNU and musl, macOS and Windows across x64 and ARM64 where available. Check integer overflow, floating-point edge cases, Unicode, line endings, path case and symlinks, clocks, process exits and cancellation. Preserve language results and expose documented OS differences through host adapters. Return an explicit unsupported operation before effects when capabilities are absent.

Prototype WASI with pure programs, a single-worker join and explicitly preopened directories. Test denied traversal, absent sockets and unavailable process creation. Compare RISC-V 64 Linux under emulation for correctness, then require real hardware, toolchain ownership and archive smoke tests before support or performance claims. Verify install, offline execution and rollback on every promoted target.

Profile first. Prototype runtime-selected SIMD for a demonstrated hot loop with a portable scalar fallback. Test forced fallback, unsupported CPUs, unaligned input, tails, overflow and cancellation against the reference. Evaluate GPU offload only for sufficiently large pure batches through an optional provider. Include setup, copies, synchronisation, memory limits and device loss. Require end-to-end gains beyond measurement noise without correctness, size or latency regressions. Otherwise retain the scalar implementation.

## 5. Server sockets

Step 22 is built (unreleased, `host` builds): see the [rules and limits](../docs/security.md#server-sockets). Step 23 (timers, limits, test client) is built (unreleased, `host` builds), except the KScript-facing test binding. Step 24 (held requests) is withdrawn: the relay polls instead, so the request deadline is unchanged. The HTTP adapter still refuses protocol upgrades, each worker serves one connection at a time and a request has five seconds.

**Built in step 22.** `hostSocket` (listen grant, `kscript/socket` adapter) with `next`, `upgrade`, `send`, `close`, `closeAll`. The host re-checks the handshake, owns the connection and queues events. Tests: `cargo test --locked --features host --bin kscript sockets` and `--test sockets`. Built differently from the sketch below: `open` runs in the upgrading request, the entry reads events with `socket.receive()` and the HTTP adapter is not changed.

**Shape.** The host owns the connection. No worker waits on an idle socket. Each event (`upgrade`, `open`, `message`, `close`, `timer`) runs the entry with a fresh VM and the usual budgets, as a request does today, so no new syntax or callbacks. Events for one socket run in order. Host primitives sit behind the `host` feature and a reviewed `kscript/socket` adapter. Routing lives in the library.

| Step | Adds | Rules |
| --- | --- | --- |
| 22 · Routes | Path parameters, request headers at `upgrade`, any HTTP status (401) instead of upgrading | Text frames only. Binary closes 1003, bad UTF-8 1007 |
| 22 · Send and close | By handle. Close code 1000, 1008, 1009 or 4000–4999 | No rooms, broadcast or multi-socket send |
| 22 · Names | A socket may claim one exclusive name, atomically (refuse or replace). Any handler, HTTP included, sends to or closes it | At most one socket per name |
| 22 · Labels | A socket may carry close-only labels. `closeAll(label, code)` | A label can never be sent to |
| 22 · Limits | App sets the maximum message size (1009), 1 MiB ceiling | Bounded socket count, send queue and slow-reader timeout |
| 23 · Timers | Per socket: one-shot and repeating, replace or cancel. Idle timer reset by messages | Repeating covers app-level pings |
| 23 · Idle, head, per address | Host idle limit (300 s), request head deadline (5 s) read off the worker, 16 per address. Operator flags only tighten the head deadline | Strict defaults |
| 23 · Test client | In-process peer for the real host with a hand-driven clock (`cargo test`) | Drives the real host limits and timers. The KScript binding for `kscript test` is not built |

**Accept.**

- 22: bad headers get 401 and no upgrade. A second claim on a name is refused and the first keeps working. An HTTP request closes a named socket and all sockets under a label. 48 KiB arrives intact. Over the app limit closes 1009. VM and standalone agree.
- 23: idle and one-shot timers fire under the fake clock. A cancelled timer does not. A 5 minute idle close passes without waiting. Met in `sockets::tests::clock`; real TCP on the VM, two workers and standalone in `tests/sockets.rs`.

**Measure before release:** round trip and throughput with 32 KiB messages (a fresh VM per message), memory per idle socket, and production CLI bytes. A production build without sockets must stay within `cli_bytes`.

**Built in step 23.** Ops `timer`, `cancelTimer` and `idle` on `hostSocket` (events `{kind: "timer", socket, key}`), the `idle` upgrade option, serve flags `--socket-idle`, `--socket-head` and `--socket-per-ip`, a host-thread head reader and one monotonic clock. The kscript-libraries `kscript/socket` adapter needs wrappers for the timer ops (the fixture in `tests/fixtures/sockets` has them) and its digest pin moves with that change. Not built: the KScript-facing test client (a host call for `kscript test` and a `kscript/test` wrapper), which waits on the library work and the compiler's host-function table.

**Not planned:** a WebSocket client, sharing sockets between processes.

Security rules are in [security](../docs/security.md#server-sockets). Step 22 needs an independent review.

## 6. Bytes and binary messages

Step 26, built (unreleased; `bytes` in every build, binary sockets in `host` builds), after steps 22 and 23. It removes the base64 overhead of about 33% on relayed SSH bytes. The relay starts on text frames and does not wait for this.

| Part | Rules |
| --- | --- |
| Type | Core `bytes`: immutable, bounded, every value 0–255. `length`, slice, join, equality and explicit conversion to and from text and base64. No implicit string conversion. Text decoding fails on bad UTF-8 |
| Sockets | A route opts in to binary. `message` carries `bytes` or `string`, `send` takes either. Without opting in, binary still closes 1003 |
| Limits | The step 22 message size and send queue count raw bytes |
| Boundaries | JSON, views, logs and provider calls refuse `bytes` until converted |

**Built.** `bytes` with `toBytes`, `fromBase64`, `toBase64`, `utf8Text`, `slice`, `join` and `length` ([rules](../docs/language.md#bytes)), and the `binary: true` upgrade option ([rules](../docs/security.md#server-sockets)). A binary event carries `bytes` in place of `data`. Differs from the table: `join` takes one other `bytes`, not a list. Left: the `kscript/socket` wrapper and its digest pin (kscript-libraries), the throughput comparison, and the KScript test client binding from step 23, so the VM and standalone check runs over real TCP and the in-process client covers the host.

**Accept:** 32 KiB holding all 256 byte values arrives unchanged on VM and standalone, through the step 23 test client. A route that did not opt in closes 1003. Over the limit closes 1009. `bytes` used as `string` fails checking.

**Before release:** compare throughput with the base64 path and keep production CLI bytes within `cli_bytes`. Switching the relay to binary changes its wire contract, which its owners decide.

For each implementation stage run `python3 -B tools/check.py`, the [Rust checks](../docs/status.md) and applicable [CI budgets](../docs/ci-cd.md). Record executed targets, gaps and rollback evidence in PROGRESS.md. Publish library changes through the catalogue compatibility workflow.
