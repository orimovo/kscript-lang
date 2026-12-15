# Compiler, applications and platform support

[Plan](../README.md) · [Performance](performance.md) · [Security](security.md)

## Starting point

The C# implementation already has an interpreter, [optimised execution paths](https://github.com/orimovo/kscript/blob/master/KScript.Core/Runtime/FastBlocks.cs) and a native host. Existing [compile](https://github.com/orimovo/kscript/blob/master/docs/compile.md) distributes a reduced host with application inputs. Measure startup, sustained execution and packaging independently. Preserve the existing implementation as the compatibility oracle for unchanged semantics.

## Running today

```mermaid
flowchart LR
    S["KScript files"] --> P["Parse each module"]
    P --> C["Resolve calls, check types, lower operations"]
    C --> B["In-memory instructions and source ranges"]
    B --> V["run · Rust VM"]
    B --> R["build · Rust functions and basic blocks"]
    R --> N["rustc · host executable"]
    B --> D["bytecode · JSON inspection"]
```

The two execution paths share checked operations, value formatting and resource limits. The standalone binary contains the generated functions and runtime support. It needs no bytecode interpreter or installed KScript runtime. The current instruction stream is an internal representation with no loader for external bytecode. The isolated copy experiment uses a separate [four-byte program](../src/backend.rs).

Run `kscript bytecode examples/loop.kscript` to see the [loop](../examples/loop.kscript), including source byte ranges. After the initial values are stored in slots 0–2, these are the remaining instructions.

```text
 6  Load(0)            total
 7  Load(1)            counter
 8  AddInt             checked addition
 9  Store(0)           update total
10  Advance(1, 2, 12)  finish at the inclusive bound or advance
11  Jump(6)            repeat
12  Load(0)
13  Echo               print 6
14  Halt
```

## Proposed pipeline

```text
Source → tokens → syntax tree → binding → types and effects → typed IR
                    ↓                         ↓                   ↓
             formatter and LSP        docs and agents       verified optimiser
                                                              ├─ bytecode VM
                                                              └─ LLVM → executable
```

Prototype Rust for the compiler and runtime. Compare against improving the current engine on the same workloads. Decide after measuring cold builds, incremental feedback, executable size, runtime cost, portability and maintenance. Keep LLVM out of the basic script execution path.

| Boundary | Contract |
| --- | --- |
| Frontend | Preserve trivia and source spans, recover from incomplete input, resolve imports deterministically and disambiguate literals by expected type. |
| Semantic model | One binder for overloads, flags, groups and scoped extensions. Record nullability, effects, error paths, symbols and source maps. |
| Typed intermediate representation | Explicit control flow, checks, calls, cleanup and capability operations. Verify invariants before and after each optimisation. |
| Bytecode | Versioned format, validated instructions, bounds, stack shapes and resource quotas. Reject incompatible caches safely. |
| Native backend | Lower identical semantics with debug locations and verified host interfaces. Differential tests include errors and external effects. |
| Runtime | Shared value semantics, task scheduler, allocators and checked OS adapters. Ship only reachable modules and explicitly selected assets. |

Evaluate escape analysis, unboxed scalars, specialised collections and inlining against measured bottlenecks. Prototype reference counting with cycle handling versus tracing collection for long-lived web graphs. Measure pause time, peak memory and throughput. Decide ownership of shared mutable state before enabling parallel execution. Resource lifetime must be deterministic even when memory reclamation is deferred.

Prototype structured tasks using `spawn`, `await`, parallel blocks and bounded channels. Define cancellation propagation, deadlines, child completion, backpressure and error aggregation. A request must not leak work after cancellation. Long-lived activities use explicit jobs.

## Platform contract

| OS | x64 | ARM64 | Special cases |
| --- | --- | --- | --- |
| Linux | Existing release target | Existing release target | Define libc baseline, test minimal containers and evaluate musl separately |
| Windows | Existing release target | New target | Paths, Unicode, process semantics, installer and signing |
| macOS | Existing release target | Existing release target | Intel and Apple Silicon execution, app bundles, signing and notarisation |

The [current release matrix](https://github.com/orimovo/kscript/blob/master/.github/workflows/release.yml) describes build targets. Confirm actual hardware, minimum OS versions, SDK licences, linker availability and native smoke coverage for each. Track compiler host and executable target separately. Add ARM32 and RISC-V only when toolchains, test hardware and support ownership exist. Do not promise every CPU.

Proposed commands include `kscript run`, `check`, `test`, `build --release`, `build --target linux-arm64`, `serve`, `fmt`, `lint`, `bench`, `profile`, `docs`, `agents` and `mcp`. Bundle no external KScript or .NET installation requirement for native outputs. Document OS libraries, certificates, assets and desktop resources explicitly.

## The application experience

Use a small core, versioned standard modules and optional first-party framework packages. A new project should go from one script to a deployable service without a separate application language.

| Layer | First useful workflow | Acceptance |
| --- | --- | --- |
| CLI | Parse typed arguments, transform files and print a result | Portable paths, useful diagnostics, cancellation and meaningful exit status |
| HTTP | Typed routes, request decoding, middleware, JSON, errors and streaming | One health route and an authenticated resource with deadlines |
| Data | Typed queries, migrations, schema checks, transactions and test fixtures | Bound values, reversible sample migration and rollback on error |
| Application | Authentication, policies, mail, cache, queues, scheduling and storage | Register a user, enqueue an idempotent job and test with a fake provider |
| UI | Templates, scoped component state, live updates and desktop adapters | Accessible counter, validated form and state isolation across users |
| Operations | Config, structured logs, tracing, metrics and deployment providers | Trace request to query and job without exposing credentials |

Use a reference app for a team issue tracker. A user creates a typed ticket, another team cannot read it, a worker sends one notification, and live views update. Run the same acceptance suite in development and from a packaged binary. Keep database drivers, UI and deployment tools out of a CLI that never imports them.

## Why the first frontend uses Rust

The parser, editor and resolver handle untrusted input. [Rust ownership](https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html) supports enforcing object lifetimes during compilation. Forbid unsafe code in the prototype crate and generated application. Review dependencies and any future backend boundary separately. Memory safety alone cannot enforce package permissions or protect against resource exhaustion.

C++ offers direct access to the [LLVM C++ APIs](https://llvm.org/docs/ProgrammersManual.html). Keep the backend replaceable and measure binding maintenance, compilation latency, debugging and generated application performance before choosing a permanent integration. The current Rust source emitter is a reversible experiment for general scripts and the isolated copy case. It leaves the direct LLVM decision open.
