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

**Prototype: cancellable reads (step 11, tests only).** [src/reads.rs](../src/reads.rs) reads a group of granted files on the caller and up to three helpers. No program can reach it: the reads of a `parallel` entry still run in order in every build.

| Part | Behaviour |
| --- | --- |
| Grants | The caller's read grant and the package's permission are both needed. Each name passes the same check as `hostRead`. Helper threads hold no grants |
| Limits | 16 entries, 1 MiB each, three helpers for the process. A full pool reads in order on the caller. Too many entries open nothing |
| Failure | Stops only later entries, so the failure reported is the one reading in order would meet, except a deadline. Later failures are listed best effort. No partial result |
| Cancellation | Polled before each open and each 8 KiB transfer. Every thread has ended and every file is closed before the group returns. `KS_CANCELLED` takes precedence |
| Not covered | Interrupting one transfer inside the operating system (slow network disks). Database reads |

Before a program can use it, the executor must pass its cancellation and the caller's grant down.

**Decided 22 December (user).** Entries may do every read, concurrently in every build ([decision and slices](../docs/roadmap.md#decided-reads-in-parallel-blocks)). Slice 1 is built, still in order: entries admit `hostRead`, `hostByteLength` and `hostServiceRead`, which sends listed provider reads only and marks them ([rules](../docs/security.md#reads-in-parallel-blocks)). Slice 4 adds `hostRedisRead` ([rules](../docs/security.md#redis-reads)).

**Decided 21 December (user).** `parallel { ... }` parses in every build and runs sequentially, keeping [one language in every profile](../docs/performance.md#one-language-in-every-profile).

**Built (step 11, unreleased).** `tests/parallel.rs` records the sequential reference on the VM and both standalone builds. The syntax, binder, purity rejection and sequential lowering are in ([rules](../docs/language.md#parallel-blocks)).

**Differs from the sketch above.** Entries are compiled inline in the enclosing frame, not as child functions: a child frame would turn known local functions into dynamic calls and drop null narrowing. The VM executor keeps them inline too: it runs an entry's range with a copy of the frame it reads, so step counts and call depth do not change.

**Bounded executor (experimental).** Behind the `parallel-exec` cargo feature, which no released build enables, `kscript run` joins a block's entries ([executor](../src/vm/parallel.rs)).

| Part | Built |
| --- | --- |
| Scheduling | The caller plus up to three helpers, a process-wide limit, no queue. With no helper free the entries run in order, so nested joins progress |
| Parity | A join is speculation on pure work. Any failure, limit or uncopyable value discards it and the entries run in order, which gives the failure, position and step budget. No second attempt follows in that execution |
| Limits | Depth, locals, value stack and live captures as in order. At most 64 entries are joined. Each side copies at most 100,000 values, 4 MiB and 32 levels. Copies are bounded, not charged as steps |
| Cancellation | A failed or over-budget entry signals its siblings, and a nested join stops with its parent, polled every 1,024 steps. One discarded attempt turns joining off for the whole execution, nested joins included. Every thread ends before the block does. The run deadline is inherited |
| Effects | Child threads have no host grants. A block that can reach a host operation is not joined, so no read is repeated |
| Not joined | Any program with an index assignment (its cost depends on shared storage), function values, attached methods, IP and other domain values, blocks with fewer than two entries that call or loop, `--gc-stats`, the debugger, `kscript test`, standalone image and native builds |

**Left.** The one discarded attempt per execution is not charged as steps (at most one pass of each thread, bounded by the step budget and the deadline), so near a deadline an armed run can time out where the sequential one would not. Must be settled before any build enables the feature. Also left: joining in standalone builds, charging copied bytes, disconnect propagation, secondary failures in declaration order (the rerun reports only the first), the performance gates, using cancellable reads in a block, result field names in editor completion.
