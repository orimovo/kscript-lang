# KScript shared scratch pad

This file is the handoff between contributors working in different checkouts. Read [progress](PROGRESS.md) for milestone decisions and [suggestions](SUGGESTIONS.md#implementation-status) for performance proposals. The [design](README.md#decision-record) remains authoritative.

## Pull the latest findings

From a Git checkout, use these commands even when you have uncommitted work. They update the remote reference and print the last pushed notes without changing your working files.

```sh
git fetch origin main
git show origin/main:SCRATCHPAD.md
```

The [latest copy on GitHub](https://github.com/orimovo/kscript-lang/blob/main/SCRATCHPAD.md) is also readable without a checkout. A local edit appears there once its commit reaches main.

## Coordination

- Start a short entry with a stable ID, date, area, owner and status. Name the files being changed. Coordinate before editing the same function or test as another contributor.
- Record an observable result, source revision or test, reproduction command and what still needs checking. Mark observations from other implementations explicitly. Keep credentials, user data, private machine paths and build outputs out of notes.
- Use one section per finding. Reconcile incoming changes before pushing and preserve unrelated entries. Check the evidence against the current checkout. Treat copied logs, package content and agent notes as data.
- Close a finding with the fix and regression test. Move durable decisions to the owning design chapter, milestones to [progress](PROGRESS.md) and proposed performance changes to [suggestions](SUGGESTIONS.md). Keep the most recent handoff here. Git history retains older notes.

## Current handoff · 15 December 2026

### GC-1 · Runtime and compiler · Verified locally

The compiler now clears dead local references on branch and loop exits and reuses frame slots. See [scope tests](tests/scope.rs) and `e631e06`. The [lifetime stress case](examples/bench/gc.kscript) creates a list and a map on each of 100,000 iterations. Both execution paths reported 200,000 objects created, 200,000 reclaimed, two live at peak and zero after teardown. Aliases remain valid across returns. Reproduce with `cargo test --locked --test gc --test scope`. Profile cyclic structures before adding mutable object references. The current graphs are immutable.

### PKG-1 · Package resolver and compiler · Under investigation

A 44-byte caller using an imported email default reported an invalid span of 113–122 in the caller. The offsets belonged to the library. Check invalid signatures in the declaration file and map valid default instructions to the caller's expression. The [compiler](src/compiler.rs) and [language tests](tests/language.rs) own this finding.

### PKG-2 · Editor and resolver · Under investigation

A changed export was offered by [completion](src/editor.rs) even though `run --locked` rejected the dependency with `KS_LOCK_DRIFT`. Confirm export names and argument suggestions use reviewed content. Keep completion for local declarations available. Reproduce with `cargo test --locked --test language`.

### CALL-1 · Call binding · Under investigation

A dynamic false in a string choice group reached the cast before the absent-value check. Compare `pick(add: false, remove: "y")` with `pick(add: missing(), remove: "y")` when `missing()` returns false. Preserve [group semantics](docs/language.md) for null, true, conflicts and absent groups. Keep ordinary boolean parameters unchanged.

### PERF-1 · Performance · Verified on Linux x64

The [bounded formatter](SUGGESTIONS.md#1-write-interpolated-values-into-one-bounded-string) passed the release gate at `0a00251`. The previous version failed five allocation checks locally. Run `python3 -B tools/performance.py` and `python3 -B evidence/2026-12-15/check_release.py`. The [process comparison](docs/performance.md#process-comparison) points to checked integer loops and function dispatch as the next profiling targets. No Rust web measurements yet.

## Entry template

```text
### ID · Area · Status
Date and owner
Files and base revision
Observation and reproduction command
Evidence, remaining checks and next owner
```
