# KScript implementation progress

Updated 15 December 2026. The [delivery plan](docs/roadmap.md) defines completion. The new engine is experimental. C# examples are comparison fixtures. The new language has no backward compatibility requirement.

**All seven milestones have runnable examples or tests.** Each still has work before it meets the [exit criteria](docs/roadmap.md#delivery-order). Track individual performance proposals in the [suggestions register](SUGGESTIONS.md#implementation-status).

| Milestone | Working now | Still needed |
| --- | --- | --- |
| 0 · Foundation | Hosted CI, pinned [C# inventory](tests/compatibility/inventory.json) of 2,017 files, [34 migration decisions](tests/compatibility/ledger.json), 17 paired programs and seven mapped failures, locked Rust dependencies, Linux release budgets | Broader executable parity, enforced merge gates and performance baselines per platform |
| 1 · Language | Parser, functions, typed arguments, optional choices and flags, control flow, [native refinements](docs/native-types.md#declare-a-native-refinement-today), diagnostics, [scoped completion](tests/completion.rs), standalone formatter, [LSP](docs/llm.md#connect-an-ide) and optional [KScript MCP library](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-mcp/src/index.kscript) | General expression inference, records, closures, full static analysis, editor and agent parity |
| 2 · Execution | Bounded VM, checked integer code generation, standalone builds via Rust, [copy experiment](tests/copy.rs) with cooperative cancellation and audit | Handle-based file broker for untrusted inputs and evaluation of direct LLVM lowering |
| 3 · Packages | Local source libraries, [integer math](examples/mathlib/README.md), explicit exports, static linking, [labelled selection](docs/packages.md#choose-libraries-by-label), project and global tools, separate development and production graph locks, dependency explanations | Authenticated registry, signed tool distribution, isolated providers and revocation |
| 4 · Runtime | Checked arithmetic, shared immutable text, list and map collection, scope cleanup, GC telemetry, native email, handle, [UUID](docs/native-types.md#uuid-values-today), [seven more checked types](docs/native-types.md#additional-checked-types), filePath, money and duration subset | Cycle strategy before mutable graphs, full native catalogue, structured concurrency, error handling and standard libraries |
| 5 · Applications | [Web starter](docs/packages.md#web-starter), explicit file, network and process grants, persistent HTTP, typed provider plans, typed HTML components, [issue policy](examples/issues/main.kscript) | Production server, persistence, identity, workers, live UI and desktop packages |
| 6 · Delivery | [Prebuilt installer](docs/install.md) for the `kscript` command. [Unsigned preview rehearsal](docs/status.md#unsigned-preview-rehearsal) verifies ZIP contents, checksum and smoke test in the OS matrix | Migration tooling, independent reproducibility, signed installers, upgrade and rollback drills, support policy |

See the [shared scratch pad](SCRATCHPAD.md) for active investigations and reproduction steps.

## Verification

At `36b6585` the local Linux release suite passed 138 tests. The [comparison runner](docs/status.md#reference-inventory-and-migration) matched all 17 selected programs and seven mapped failures. The 92 C# suite checks are reference-only. The 34 decisions include 11 preserved, 10 changed, 10 deferred and three unsupported cases. These counts describe the selected ledger, not the percentage of full parity. All 41 [performance budgets](docs/performance.md#active-linux-x64-budgets) passed. Reproduce with `cargo test --release --locked` and `python3 -B tools/performance.py`. The [tool profile tests](tests/profiles.rs) and [selection tests](tests/labels.rs) also cover omitted dependencies, conflicting identities and project precedence. The installed developer CLI answered an MCP ping using a disposable global configuration. Registry downloads and arbitrary executable plugins remain out of scope for this prototype.

Run the [development checks](docs/status.md). The executable examples cover [control flow](examples/language.kscript), [a loop](examples/loop.kscript), and [a separate library](examples/shop/main.kscript). The [integration suite](tests/language.rs) checks native versus VM results, Windows and Unix line endings, compiler diagnostics, dependency tampering, private functions and package scaffolding. The [copy suite](tests/copy.rs) uses disposable directories.

The [collection stress case](examples/bench/gc.kscript) creates 200,000 managed objects in 100,000 iterations. The [GC tests](tests/gc.rs) check peak live objects, reclamation on errors and identical results in the VM and standalone builds. Read the [memory model and limitations](docs/compiler.md#automatic-memory-reclamation).

The [package and language regressions](tests/language.rs) cover imported signature diagnostics, default instruction spans and suggestions after a dependency edit. [Choice group tests](tests/choices.rs) exercise dynamically computed false on both backends. The [refinement example](examples/refinements.kscript) defines three types and emits a single dynamic validation instruction. Imported functions enforce their own defining module's rules.

The [MCP host CI run](https://github.com/orimovo/kscript-lang/actions/runs/49597820538) passed on Linux, macOS and Windows including the installer. The protocol is KScript. Rust supplies the bounded JSON transport and checked library call interface. The [KScript tests](tests/mcp.rs) also import the package as ordinary source. The [text allocation gate](docs/performance.md#text-extraction-after-the-first-benchmark-request) brings the Linux budget count to 43.

## Performance log

The [Linux comparison](docs/performance.md#earlier-comparison-with-go-and-system-php) at `3bfb5c0` measured 16.63 ms for one million native square calls, down from the earlier 108.31 ms. Go took 2.55 ms on the latest run. One hundred thousand calls took 2.71 ms against 1.95 ms. Both sustained execution and build time still trail Go. The typed VM loop now makes 30,017 allocation calls including reallocations, down from 350,025. Peak VM memory on the large shared string case fell from 29,568 to 5,268 KiB. Simple native interpolation still took 6.2% longer than at `7fafa49`.

The [production toolchain](docs/performance.md#tooling-and-server-footprint) at `4ddac12` saved 774,088 bytes on disk compared with the developer tools. Both produced byte-identical applications. Measure HTTP latency and memory under load when the server library exists.

### Earlier experiments

The [custom type workload](docs/performance.md#reusing-validated-types) measured a 37.0% VM and 38.5% native reduction in paired elapsed time when reusing a checked ID and username ten times. Go still led this workload for both build and execution. These process timings include startup.

[Suggestion 1](SUGGESTIONS.md#1-write-interpolated-values-into-one-bounded-string) is implemented. Both backends render interpolated values into one bounded string. The [release results](docs/performance.md#bounded-interpolation) show a 48–49% reduction in paired elapsed time on the simple fixture and 45–46% on mixed values. The previous formatter fails the new allocation checks. The [peer comparison](docs/performance.md#process-comparison) still shows a large gap to Go on sustained integer work. Suggestions 2–5 await Rust host interfaces. Web throughput remains unmeasured here.

On the development Linux x64 host, nine timed warm VM runs after one warmup measured 100,000 square calls. Typed integer instructions and direct counter slots reduced the imported median from 17.80 ms to 13.08 ms. The same function defined locally took 13.18 ms after optimisation. Both returned 333328333350000. These are exploratory observations, with no claim of statistical significance. They exclude parsing, loading, compilation and process startup.

Use the [measurement protocol](docs/performance.md) for comparisons. Update this ledger when a milestone gains runnable evidence or a known limitation changes.

### Package-defined docblocks

- Direct aliases can handle a matching fenced literal with an exported, typed `docblock` function. The compiler emits ordinary calls. VM, standalone, rejected signatures and completion tests passed on Linux.
- A 100,000-call loop requested 1,328 bytes during VM execution. See [measurements and limits](docs/performance.md#library-docblocks). The optional LaTeX package lives in kscript-libraries.

- Enabled symbol stripping in standalone and release builds. The Linux x64 hello executable fell from 3,977,352 to 428,824 bytes. The same output with stripped Go was 1,511,584 bytes. Size gates are tighter. Execution and RAM comparisons remain separate.

### Native installation, IDE, services and tests

- Native setup works offline on Linux x64 with an empty PATH. POSIX and PowerShell bootstraps verify a per-platform setup executable. The optional developer step adds the IDE package and launches VS Code installation. The actual editor host exercised F5, Run, Check, formatting, UTF-16 diagnostics and completion in a disposable Linux profile.
- HTTP supports persistent service execution with fresh state, request limits and failure recovery. Linux passed 31 single requests on each backend and persistent request tests. It remains sequential and needs a TLS proxy. The VM debugger cannot inspect native programs or pause running code.
- Library commands, imported extension methods and `*.test.kscript` discovery passed CLI checks. Package selection is offline. Developer tools stay out of the production CLI and generated applications. All six platform pairs passed the offline install rehearsal.

- VS Code packaging now uses the libraries repository's pinned build action. The resulting VSIX travels separately in the developer setup and ZIP. No extension binary is tracked in Git or embedded in the CLI. SHA-256 checks cover packaging and editor installation. The Linux smoke test also rejects a replaced VSIX.

### Typed libraries and provider commands · 15 December

- Exported refinements, enum members and interface fields work across direct imports in the VM, standalone output and project completion. The [tests](tests/extensions.rs) distinguish two modules with the same type name. Isolated LSP buffers still have no filesystem access.
- Added [typed environment plans](docs/packages.md#environment-and-deployment-commands), service composition, Docker Compose generation and CLI registration from a package manifest. Seven command tests passed on Linux, including a second library with a different command, target selection, omission, secret filtering, failure codes and an isolated executable. Docker Compose validated the JSON offline. No service was deployed.
- The offline catalogue includes graph, mask, providers, Docker, network, process and Redis packages. The Linux library suites exercised VM and standalone paths. Digest drift fails. Channel and range selection only considers the version in the installed catalogue. Hosted matrix results and release checks are tracked separately.
- The library-owned IDE build and Windows installer smoke tests passed on GitHub. The first typed Linux build passed all 49 performance checks. The [provider table](docs/packages.md#environment-and-deployment-commands) records remaining differences including remote deployment and rollback.

### Independent packages and site readiness · 15 December

- Removed the local library tree and the IDE checksum file. The online installer takes the latest stable catalogue and VSIX from the [library repository](https://github.com/orimovo/kscript-libraries). Production skips both. Offline setup includes a tested fallback. Linux passed eight installer scenarios and the [isolated CLI checks](tests/catalogue.rs) for missing, substituted, malformed and oversized catalogues. [Compiler CI](https://github.com/orimovo/kscript-lang/actions/runs/49621910675) and [library CI](https://github.com/orimovo/kscript-libraries/actions/runs/49621922237) passed. All 19 package tags and the [published catalogue](https://github.com/orimovo/kscript-libraries/releases/tag/catalog/11.1) were verified.
- The catalogue contains 19 packages. [Router](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-router) and [language selection](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-i18n) each passed six suites. Eight multilingual HTTP cases passed in the locked VM and a standalone Linux executable. These cover escaping, HEAD, missing pages, invalid paths and unsupported methods.
- The [site scanner](tools/site_parity.py) reports aggregate blockers without copying application content. The migration gate is **blocked**. Original script acceptance, equivalent application behaviour and deployment readiness are separate checks. Priorities include converting legacy views, persistence, identity, outbound HTTP and live interactions.
- Two Linux x64 runs of 30 paired processes on the text workload improved VM medians by about 11% and standalone medians by 16%. The repeat went from 65.91 to 58.97 ms and 59.38 to 49.86 ms respectively. Go still leads this workload. The [runtime change](src/values.rs) preserves literal slices and [standalone indexing](src/native.rs) borrows adjacent locals. All 49 Linux performance checks passed.
- The debugger test used to expect a protocol string embedded in developer binaries. Both profiles now exclude it. With the catalogue removed, the standalone debugger fails without writing protocol output. With the catalogue present, all eight debugger tests passed on Linux in both service and full developer builds. The VS Code extension host passed F5, Run and Check with the separate catalogue.
- The [HTTP benchmark](docs/performance.md#serial-http-health-check) verified 8,000 requests per engine. Kernel socket timeouts replaced millisecond polling on connected sockets. Standalone median latency fell from 1,207 to 120 µs on a single loopback client. Go measured 112 µs. The VM and standalone server used less resident memory in this test. Concurrency remains unmeasured.
- System PHP configuration inflated startup on the test machine. Disabling optional configuration files reduced its median from 51.0 to 9.5 ms and changed the number of KScript wins from nine to four of ten. The competition agent now defaults to `php -n`. The complete local test matrix before the network change passed 478 test invocations. The installer publisher passed 30 consecutive serial developer test runs and eight install scenarios after reproducing Linux executable write contention.
- The macOS catalogue job stopped after a 1 MiB raw TCP response when outbound reads also changed socket timeouts. Restored the previously passing outbound transfer path, which half-closes the write side before reading replies. The faster deadline-aware path is limited to accepted server connections. The [TCP test](tests/connect.rs) now reports child output when an expected request is missing.
- At `5970817` the [hosted benchmark](https://github.com/orimovo/kscript-lang/actions/runs/49623349463) verified 660 timed outputs. Both KScript engines led Go on startup. The other eight Go comparisons and six PHP comparisons remain open.
- [Preview packaging](https://github.com/orimovo/kscript-lang/actions/runs/49623738565) correctly stopped before publication when four Windows debug symbol files appeared among the 24 expected assets. The publisher now stages each build privately and promotes only the installer. The ninth [smoke test](tests/installer/smoke.py) caught both unexpected files in the downloaded x64 Windows package. Both Linux profiles and all nine local checks passed after staging.
