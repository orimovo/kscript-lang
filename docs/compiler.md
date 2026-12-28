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
    B --> A["build · prebuilt runtime and typed program"]
    A --> E["Standalone executable"]
    B --> R["build --native · Rust functions and basic blocks"]
    R --> N["rustc · host executable"]
    B --> D["bytecode · JSON inspection"]
```

The execution paths share checked operations, value formatting and resource limits. [The standalone template](../src/standalone.in) is Rust source included by the emitter using `include_str!`. Its `.in` suffix marks it as generator input. It supplies the entry point, local frames and limits. The [emitter](../src/native.rs) appends the program functions. Use `kscript emit-rust FILE` to inspect the combined source. The standalone binary contains the generated functions and runtime support. It needs no bytecode interpreter or installed KScript runtime. The current instruction stream is an internal representation with no loader for external bytecode. The isolated copy experiment uses a separate [four-byte program](../src/backend.rs).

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

### Checked scalar operations

The native emitter recognises straight-line assignments of up to 24 operations and small arithmetic callees of up to eight operations. Eligible expressions use checked integer temporaries. Unsupported effects, branches into the expression and incompatible argument layouts retain normal stack lowering. The emitter charges the original steps, virtual operand depth and frame limits. [Parity tests](../tests/perf.rs) check results, failure locations and resource exhaustion.

## Method calls that update

[updates.rs](../src/compiler/updates.rs) handles a statement that is only a call. It records the calls whose value the statement drops, including those in `match` arms and ternaries. Each one is settled once its result type is known: the same type is stored, checked as an assignment, and a result with nowhere to go is an error. A built-in on a path such as `rows[key()]->push(x)` drops the receiver code already emitted and compiles `rows[k] = rows[k]->push(x)` through the ordinary path assignment, with `k` evaluated once. `xs->pop()` becomes a read of the last item and an assignment of `xs->take(xs.length - 1)`. The backends see only existing instructions, so the checks on parallel blocks and captures apply unchanged.

[takes.rs](../src/compiler/takes.rs) finds the struct methods that [write `this`](language.md#a-method-that-changes-this) by compiling each one that could, until no more are found. Such a method returns a list of its result and `this`, and the call stores the second into the `var`. Both are existing instructions.

## Automatic memory reclamation

KScript currently has immutable lists and maps. The [shared handle](../src/gc.rs) uses reference counting. Copying a handle, passing a list into a function and returning it all preserve the underlying object. Dropping the last handle frees it and releases its children. Text uses ordinary owned strings. Numbers and booleans are inline values. No script has to trigger collection.

```kscript
var saved = []
if true {
    let rows = [[7, 8], [9, 10]]
    saved = rows[0]
}
echo saved[1]
```

```mermaid
flowchart LR
    A["Inside the block"] --> B["rows holds two lists"]
    B --> C["saved also holds the first list"]
    C --> D["Clear the rows slot at block exit"]
    D --> E["Outer list and second list reclaimed"]
    D --> F["saved still holds the first list"]
    F --> G["Print 8"]
    G --> H["Last reference released at exit"]
```

The compiler emits `Clear(start, end)` for dead local slots at block and loop exits, including `break` and `continue`. Calls release their frames on return. Program termination and checked failures drop the remaining stack and frames. The [scope tests](../tests/scope.rs) verify that outer aliases survive. Live top-level bindings may stay allocated until the script ends. The compiler does not yet compute the last use of each variable within a block. At most 256 calls nest. In a `--native` build they also end with `KS_RESOURCE_LIMIT` once they fill their part of a 16 MiB stack: 8 MiB, or less with a small budget (a sixteenth of it for all workers, at least 1 MiB each), because what they used stays with the process. One function has at least 8 MiB, and `KS_NATIVE_LIMIT` refuses one whose generated code passes 8 MiB.

[Block methods](language.md#library-defined-contracts) compile to separate bodies. `Attach` stores a body reference and snapshots of the locals it reads on the completed map handle. `Invoke` checks the execution identity, selects the body by contract signature and restores its captured slots in a fresh frame. The VM and generated Rust share the same [runtime checks](../src/runtime.rs). Captures retain shared collection handles until the last callback reference drops. An execution permits 65,536 live methods and captured slots combined. Capture traversal has a depth limit of 64 and a work limit of 65,536 per attachment.

Use `kscript run examples/bench/gc.kscript --gc-stats`. For a standalone build, use `kscript build examples/bench/gc.kscript --out gc-demo` and `./gc-demo --gc-stats`. The VM reports `gc` in the result or runtime diagnostic. Standalone executables write a JSON line to standard error so the script output is unchanged.

```json
{"gc":{"strategy":"referenceCounting","created":200000,"reclaimed":200000,"peakLive":2,"live":0}}
```

The [stress case](../examples/bench/gc.kscript) creates one list and one map per iteration. The counts refer to distinct collection objects in one execution. `peakLive` measures the high-water mark. `live` measures what remains after teardown. Run `cargo test --locked --test it -- gc:: scope::` to check aliases, nested control flow, errors and identical reports from both paths. Use the [allocation gate](performance.md) to track allocator traffic separately. Neither measure alone establishes total resident memory or bounds an untrusted program.

**Rule: no feature may let a value reach itself without a cycle collector shipping with it.** A cycle would never be freed, and a long-running service would fill its [memory budget](security.md#memory-budget). Objects can only reference older objects today. A mutable reference from a child back to its parent would need cycle handling. Before enabling such references, compare tracing and cycle-aware reference counting on request-sized heaps, retained graphs and long-lived services. Include pause times, peak live bytes, teardown cost and a cycle leak test. The current implementation is single-threaded. File and network handles will require explicit lifetime rules independent of collection.

### Immutable text

The runtime stores up to 22 UTF-8 bytes inline and reference-counts larger immutable strings. A short join uses a 128-byte stack buffer before spilling to a bounded string. Both backends check individual value limits and aggregate output limits. The [alias test](../examples/bench/aliases.kscript) keeps a 512 KiB payload live through 48 recursive calls. Collection telemetry counts lists and maps only. Measure process RAM separately using the [performance runner](performance.md#active-linux-x64-budgets).

One language is compiled by every profile. `host`, `lsp` and the other features add capabilities and tools, never syntax or built-in methods. See [the decision](performance.md#one-language-in-every-profile).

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

### How every mistake is found

A correct program compiles once, and stops at its first mistake if it has one. [One module](../src/modules/mistakes.rs) then reads the program again without the statement that holds it and everything that depends on it, until nothing else is wrong. Such a reading [goes on after a mistake](../src/compiler/every.rs), so 50 mistakes take a few readings and not 50. The [list](formatting.md#find-mistakes) is the same in every command, the production command included, and in the editor.

| Question | Answer |
| --- | --- |
| What depends on a mistake | The names its statement declares, an import that failed, a parameter of an unknown type, and the result of a function that failed without a written result type. Whatever uses one of these is taken out too |
| Why read again at all | A mistake can hide others, and what follows from it must not be told. Only a reading without it can tell the two apart |
| What it costs | [A few readings and 48 KB of the command](performance.md#what-a-list-of-every-mistake-costs), only when there is a mistake. It stops after reading 32 MiB of source or after 500 passes, and counts the rest |
| Corrections | [One place](../src/fixes.rs) turns a mistake into an edit, for the editor, JSON and [`check --fix`](formatting.md#correct-mistakes). `certain` is set only where the compiler knows what was meant |
| When it is not sure | It reports nothing. A list can miss a mistake until the others are corrected, and never holds one that is not there |
| Syntax | The parser goes on at the next line that starts at the depth of the failed statement. After an open bracket or text it stops |

## Platform contract

| OS | x64 | ARM64 | Special cases |
| --- | --- | --- | --- |
| Linux | Existing release target | Existing release target | glibc 2.36, Debian 12's ([built](../tools/debian12.sh) and [tested](../tests/installer/debian12.sh) there). Linux x64 production is static musl |
| Windows | Existing release target | New target | Paths, Unicode, process semantics, installer and signing |
| macOS | Existing release target | Existing release target | Intel and Apple Silicon execution, [app bundles](desktop.md#make-an-app-to-open-with-a-double-click), signing and notarisation |

The [current release matrix](https://github.com/orimovo/kscript/blob/master/.github/workflows/release.yml) describes build targets. Confirm actual hardware, minimum OS versions, SDK licences, linker availability and native smoke coverage for each. Track compiler host and executable target separately. Add ARM32 and RISC-V only when toolchains, test hardware and support ownership exist. Do not promise every CPU.

`kscript build main.kscript --out app.exe --target windows-x64` makes a program for another system: `macos-arm64`, `macos-x64`, `windows-x64`, `windows-arm64`, `linux-x64` or `linux-arm64`. It takes that system's runtime from the release of this version, checked against its `SHA256SUMS`, or from `--parts DIR`. A program for macOS has to be signed on a Mac before Apple silicon starts it: `codesign --force --sign - app`.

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

The [reference application](../examples/issues/main.kscript) now imports a [policy library](../examples/issues/packages/issues/src/index.kscript) with typed team and issue IDs and bounded titles. Run `kscript run examples/issues/main.kscript --locked`. It permits a same-team read, denies a different team and suppresses a notification key already in the supplied history. The [tests](../tests/issues.rs) compare the VM and native program. Membership and delivery history are fixtures.

The next steps for the team issue tracker are live services. A user creates a typed ticket, another team cannot read it, a worker sends one notification, and live views update. Run the same acceptance suite in development and from a packaged binary. Keep database drivers, UI and deployment tools out of a CLI that never imports them.

## Why the first frontend uses Rust

The parser, editor and resolver handle untrusted input. [Rust ownership](https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html) supports enforcing object lifetimes during compilation. Forbid unsafe code in the compiler, the runtime and the generated application. The one exception is a [crate of its own](../meter/src/lib.rs), carried unchanged into generated programs. It holds the counting allocator (decided 23 December, user, [rules](security.md#memory-budget)) and the system calls behind [a hidden password](security.md#asking-a-person), which nothing in the standard library offers. Alternatives we set aside: asking the system for resident memory costs a file read per check and does not say which request took it, and an earlier trial that counted values by hand missed temporary text. Review dependencies and any future backend boundary separately. Memory safety alone cannot enforce package permissions or protect against resource exhaustion.

C++ offers direct access to the [LLVM C++ APIs](https://llvm.org/docs/ProgrammersManual.html). Keep the backend replaceable and measure binding maintenance, compilation latency, debugging and generated application performance before choosing a permanent integration. The current Rust source emitter is a reversible experiment for general scripts and the isolated copy case. It leaves the direct LLVM decision open.

## Self-contained builds

The developer installation defaults to `kscript build app.kscript --out app`. The explicit spelling is `--fast`. The publisher uses [build.rs](../build.rs) and the pinned toolchain to compile executable templates once per platform. On Linux x64, the GNU developer distribution uses glibc for applications with host operations by default and ships a static musl runtime for pure programs. For a static host-enabled application, pass `--target x86_64-unknown-linux-musl`. Both templates are prebuilt. This increases the developer download while keeping the production CLI and per-app executable independent of the alternate template. End users need no Rust installation, source checkout or linker. macOS uses the operating system’s `/usr/bin/codesign` to refresh the local ad hoc signature after the program changes. Distribution signing remains a separate step.

1. The compiler resolves imports, verifies any required locks, checks the program and lowers it to typed operations. The [encoder](../src/image.rs) stores numbers, strings, bindings, refinements and instructions as data: all text in one piece, then 32-bit words.
2. A bounded sequence of primitive literal outputs can use the scalar runtime. General applications use the VM. Only checked host operations select a host-enabled VM. The copy prototype uses a dedicated runtime. The executable still needs explicit runtime grants for file, network and process access.
3. The [builder](../src/backend.rs) chooses a prelinked executable, fills its read-only data slot and publishes a new file without overwriting existing output. Slots reserve 4 KiB, 256 KiB or 16 MiB, so large programs can increase the apparent size in steps. [Files of `build.files`](security.md#files-inside-a-built-program) stand behind the program in the same slot. Unused padding is omitted from the CLI. The application reads only its own slot. No project cache, external bytecode loader or application-side compilation is involved. The whole program is read and checked once, before any of it runs. A program that is cut, too long, has text that is not UTF-8 or has an unknown instruction ends with `KS_IMAGE`. The values of its indexes are not checked, because only the compiler writes them. Text stays where it is in the executable, and all workers and helper threads run the one program.
4. `kscript build app.kscript --session` accepts the JSON lines below. Every request rechecks the source and lock. The reuse flag indicates whether the same runtime template served the previous successful build. Structural changes can reuse it. A change in program size or runtime requirements can switch templates.

The [regressions](../tests/fast_build.rs) build with an empty PATH and check the standalone output, limits and diagnostics. The minimal production CLI omits these templates to stay small. Build on the developer installation and copy the result to the target host.

## Native build sessions

`kscript build app.kscript --out app --native` selects the separate optimizing Rust backend. On Linux x64 append `--target x86_64-unknown-linux-musl` for a static executable with the installed Rust target and bundled `rust-lld`. The production CLI and source builds without the `fast-build` feature default to this backend.

Append `--release` after `--native` for the executable you ship: `kscript build app.kscript --out app --native --release`. It adds link-time optimization over the whole program and one code generation unit, for a smaller file and a [longer build](performance.md#native-release-builds). Checks, panics, target and stripping stay the same. Sessions and `--fast` refuse it with `KS_USAGE`.

For native builds in an editor or watcher, start one `kscript build app.kscript --session --native` process and send a JSON object per line on standard input. Each line requests a fresh output path. Wait for its one-line JSON result before updating sources for the next build. Close input to end the session.

```sh
printf '%s\n' '{"out":"app-1"}' '{"out":"app-2"}' | kscript build app.kscript --session --native
```

The first result has `reused: false`. Each request reloads all files, checks the module graph and optional lock, and lowers the checked program. The compiler separates the integer and text operands it can safely substitute into a small link unit. It hashes the remaining generated Rust, including every guard, embedded constant, refinement, host configuration and operation. When this matches the previous native image and that archive still has its original SHA-256, it compiles and links only the operand unit. The executable is self-contained and reports `reused: true` in the build response. Some constant changes alter optimized code and trigger a full rebuild. The separate copy experiment always rebuilds.

Choose `--target`, `--env` and `--locked` at launch, in that order. Each request accepts only `out`, with a maximum line size of 64 KiB. Build failures return a diagnostic and leave existing executables alone. Use trusted compiler tools and a private temporary directory. The process creates a new workspace, keeps one archive, never imports another session's cache and cleans up on normal exit. Restart it after changing the build toolchain. An abrupt process kill can leave temporary files. The process listens on no network port and never runs the output. See the [session tests](../tests/build_session.rs).
