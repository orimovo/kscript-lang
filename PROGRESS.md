# KScript implementation progress

Updated 15 December 2026. The [delivery plan](docs/roadmap.md) defines completion. The new engine is experimental. Keep existing applications on the original KScript until their compatibility reports pass.

| Milestone | Working now | Still needed |
| --- | --- | --- |
| 0 · Foundation | Hosted CI, pinned C# reference fixtures, local checks, locked Rust dependencies | Comprehensive compatibility ledger, enforced merge gates and performance baselines per platform |
| 1 · Language | General parser, expressions, functions, typed arguments, optional choices and flags, control flow, formatter, source diagnostics, catalogue, partial completion | Refinements, user-defined records, closures, complete static analysis, full editor and agent parity |
| 2 · Execution | Checked instructions, bounded VM, direct Rust function emission for standalone builds, isolated copy experiment | Secure file broker for untrusted inputs, cancellation, audit and evaluation of direct LLVM lowering |
| 3 · Packages | Local source libraries, manifests, explicit exports, static linking, SHA-256 dependency locks | Registry, publisher identity, signatures, isolated providers, revocation |
| 4 · Runtime | Checked arithmetic, lists and maps, native email, handle, filePath, money and duration subset | Full native catalogue, structured concurrency, error handling, remaining standard modules and platform matrix |
| 5 · Applications | CLI library example | HTTP, persistence, authentication, queues, live UI and desktop |
| 6 · Delivery | Development builds only | Migration, signed installers, rollout rehearsals and support policy |

## Verification

Run the [development checks](docs/status.md). The executable examples cover [control flow](examples/language.kscript), [a loop](examples/loop.kscript), and [a separate library](examples/shop/main.kscript). The [integration suite](tests/language.rs) checks native versus VM results, Windows and Unix line endings, compiler diagnostics, dependency tampering, private functions and package scaffolding. The [copy suite](tests/copy.rs) uses disposable directories.

## Performance log

The [performance suggestions](SUGGESTIONS.md) record an isolated interpolation experiment against `2ed93b3` and application measurements from a separate Go backend. The Rust experiment measured lower elapsed time in the VM and native output on one workload. The change remains outside the runtime. Web performance in this repository is still unmeasured.

On the development Linux x64 host, nine timed warm VM runs after one warmup measured 100,000 square calls. Typed integer instructions and direct counter slots reduced the imported median from 17.80 ms to 13.08 ms. The same function defined locally took 13.18 ms after optimisation. Both returned 333328333350000. These are exploratory observations, with no claim of statistical significance. They exclude parsing, loading, compilation and process startup.

Use the [measurement protocol](docs/performance.md) for comparisons. Update this ledger when a milestone gains runnable evidence or a known limitation changes.
