# KScript implementation progress

Updated 15 December 2026. The [delivery plan](docs/roadmap.md) defines completion. The new engine is experimental. Keep existing applications on the original KScript until their compatibility reports pass.

**Where we are.** Milestones 0–4 have runnable work. The application and release milestones remain planned. No milestone has passed every [exit criterion](docs/roadmap.md#delivery-order). A successful script or CI run covers a subset of each milestone. Track individual proposals in the [suggestions register](SUGGESTIONS.md#implementation-status).

| Milestone | Working now | Still needed |
| --- | --- | --- |
| 0 · Foundation | Hosted CI, pinned C# reference fixtures, local checks, locked Rust dependencies, Linux release budgets | Comprehensive compatibility ledger, enforced merge gates and performance baselines per platform |
| 1 · Language | General parser, expressions, functions, typed arguments, optional choices and flags, control flow, formatter, source diagnostics, catalogue, partial completion, [int, string and handle refinements](docs/native-types.md#declare-a-native-refinement-today) | Additional refinements, user-defined records, closures, complete static analysis, full editor and agent parity |
| 2 · Execution | Checked instructions, bounded VM, direct Rust function emission for standalone builds, isolated copy experiment | Secure file broker for untrusted inputs, cancellation, audit and evaluation of direct LLVM lowering |
| 3 · Packages | Local source libraries, manifests, explicit exports, static linking, SHA-256 dependency locks | Registry, publisher identity, signatures, isolated providers, revocation |
| 4 · Runtime | Checked arithmetic, automatic collection of immutable lists and maps, scope cleanup, GC telemetry, native email, handle, filePath, money and duration subset | Cycle strategy before mutable graphs, full native catalogue, structured concurrency, error handling, remaining standard modules and platform matrix |
| 5 · Applications | Planned. A CLI library demonstrates the package interface. | HTTP, persistence, authentication, queues, live UI and desktop |
| 6 · Delivery | Planned. Development builds only. | Migration, signed installers, rollout rehearsals and support policy |

See the [shared scratch pad](SCRATCHPAD.md) for active investigations and reproduction steps.

## Verification

Run the [development checks](docs/status.md). The executable examples cover [control flow](examples/language.kscript), [a loop](examples/loop.kscript), and [a separate library](examples/shop/main.kscript). The [integration suite](tests/language.rs) checks native versus VM results, Windows and Unix line endings, compiler diagnostics, dependency tampering, private functions and package scaffolding. The [copy suite](tests/copy.rs) uses disposable directories.

The [collection stress case](examples/bench/gc.kscript) creates 200,000 managed objects in 100,000 iterations. The [GC tests](tests/gc.rs) check peak live objects, reclamation on errors and identical results in the VM and standalone builds. Read the [memory model and limitations](docs/compiler.md#automatic-memory-reclamation).

The [package and language regressions](tests/language.rs) cover imported signature diagnostics, default instruction spans and suggestions after a dependency edit. [Choice group tests](tests/choices.rs) exercise dynamically computed false on both backends. The [refinement example](examples/refinements.kscript) defines three types and emits a single dynamic validation instruction. Imported functions enforce their own defining module's rules.

## Performance log

The [latest comparison](docs/performance.md#current-comparison-with-go-and-php) at `f0e50ed` reports the startup, integer and validated-type process times alongside Go and PHP. Borrowing local receivers and constructing index errors lazily reduced allocation calls on the typed VM workload from 660,025 to 350,025 including reallocations. The paired native result improved by 11.4%. The build probe found most time in Rust compilation and linking. Both build and sustained execution still trail Go.

The [custom type workload](docs/performance.md#reusing-validated-types) measured a 37.0% VM and 38.5% native reduction in paired elapsed time when reusing a checked ID and username ten times. Go still led this workload for both build and execution. These process timings include startup.

[Suggestion 1](SUGGESTIONS.md#1-write-interpolated-values-into-one-bounded-string) is implemented. Both backends render interpolated values into one bounded string. The [release results](docs/performance.md#bounded-interpolation) show a 48–49% reduction in paired elapsed time on the simple fixture and 45–46% on mixed values. The previous formatter fails the new allocation checks. The [peer comparison](docs/performance.md#process-comparison) still shows a large gap to Go on sustained integer work. Suggestions 2–5 await Rust host interfaces. Web throughput remains unmeasured here.

On the development Linux x64 host, nine timed warm VM runs after one warmup measured 100,000 square calls. Typed integer instructions and direct counter slots reduced the imported median from 17.80 ms to 13.08 ms. The same function defined locally took 13.18 ms after optimisation. Both returned 333328333350000. These are exploratory observations, with no claim of statistical significance. They exclude parsing, loading, compilation and process startup.

Use the [measurement protocol](docs/performance.md) for comparisons. Update this ledger when a milestone gains runnable evidence or a known limitation changes.
