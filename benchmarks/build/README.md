# Native build probe

Run from the repository root with the pinned Rust toolchain, Go, Python 3.10+ and an uninstrumented release KScript binary.

```sh
python3 -B benchmarks/build/run.py --kscript target/release/kscript > build-probe.json
```

The [runner](run.py) uses the [typed workload](../types/README.md) with the same company ID change in Go and KScript. The original offset of 1 warms the toolchains. Five rounds set the offset to 2 through 6, keeping all IDs valid. Each edit adds 100,000 to the expected checksum. Both languages compile the edited source twice to fresh destinations. The second invocation keeps the source unchanged. Go can reuse its ordinary package cache. KScript starts a new rustc process with no incremental compilation flag.

The `emit_rust` observation includes process startup, loading, binding, source generation and JSON output. Direct `rustc_O` reads this generated source on standard input with the [backend flags](../../src/backend.rs), including `-C strip=symbols`, and includes linking. The runner requires the default KScript and `rustc_O` binaries to have the same SHA-256 for every edit. These are independent process observations, so their times need not add up exactly. The other two direct Rust builds vary optimization while retaining overflow checks. No KScript defaults change.

Build order rotates once per edit. Every executable must pass an untimed output check. The first binary from each measured build pair and each directly compiled Rust binary then get six fresh timed runs per edit in rotating order. The 30 process samples per variant include startup, output and exit. Raw samples are nanoseconds. Summaries are milliseconds with nearest-rank p95. Five build samples make the build p95 the largest observation. These results cover warm caches on a single machine. Cold toolchain builds, peak memory and larger programs need separate measurements.

## Reuse the generated runtime

```sh
python3 -B benchmarks/build/reuse.py --kscript target/release/kscript > build-reuse.json
```

The [standalone experiment](reuse.py) uses the same warmup, edits and process checks. Each round rotates three builds to fresh destinations. Go uses its regular cache, KScript runs its usual `build`, and `linked` builds the generated application against a temporary Rust library. All three must exit successfully and print exactly the expected checksum and newline. The experiment performs 18 preflights and 90 timed executions.

During warmup the probe splits the non-host [emitter](../../src/native.rs) output before `use execute as dispatch`. It compiles the shared modules once as an `rlib`, exposing the GC stats type, GC measurement function and optional cycle module only in this temporary copy. The application retains its state, limits, validation rules, function bodies and entry point. Both compilations keep unsafe code forbidden and use the same optimisation, overflow checks and stripping as the normal backend.

| JSON field | What it times |
| --- | --- |
| `runtime_setup.rustc_ns` | One compilation of the shared modules on this host, outside the five edited builds |
| `build.linked` | Wall time from invoking `emit-rust` through JSON decoding, splitting, comparing runtime bytes, hashing the archive and compiling and linking the application |
| `build.emit_rust` | Frontend CLI process within `linked`, including startup and JSON output |
| `build.app_rustc` | Application compilation and linking within `linked` |
| `process` | Fresh executions, timed separately for all three builds |

Compare `linked` with `kscript` and `go` directly. Adding its two nested timings would count work twice. Parsing is only one part of `emit_rust`. A grammar change that leaves the generated Rust unchanged can only affect a fraction of that time. Compare execution time and executable bytes too, since splitting crates may affect optimisation.

The archive lives in a private temporary directory for one run. A change to its digest or the runtime source stops the probe. A production cache would need a trusted origin, a key covering toolchain, target, flags, source and runtime ABI, and tests for invalidation and reproducibility. This experiment covers a single trusted fixture with no host operations and leaves the compiler unchanged.

## Measure edited sessions

```sh
python3 -B benchmarks/build/session.py --kscript target/release/kscript > session.json
```

The [session probe](session.py) executes the installed build protocol. It times the first build including process creation, the same five changes to ID values as the main probe, and a final changed expression that doubles the checksum. It requires a cache hit for all five operand edits and a miss for the structural change. Go runs its ordinary cached build for each input. Every output is executed and validated. Timed execution rotates the edited executables in 30 pairs. Report first and structural builds separately alongside the five-sample median. Warm toolchain caches and an active KScript session do not measure cold installation or a fresh KScript process per edit.

## Test a reusable embedded VM

```sh
python3 -B benchmarks/build/image.py --kscript target/x86_64-unknown-linux-musl/release/kscript > image.json
```

The [probe](image.py) runs on Linux x64 with the Rust musl target. It compiles [the existing VM](image.rs) once in a private temporary directory. The first build and five different output expressions use the same typed input, with each application compiled anew. The measurement includes a KScript CLI launch, checked disassembly, restricted operand conversion, verifying the runtime digest, compilation and linking. The resulting executable runs through the embedded VM. Always include `runtime_build_ns` alongside the first app time and edited medians. The Rust runtime compilation is an upfront cost.

This is a controlled experiment with a trusted compiler and the checked-in fixtures. It supports their integer and handle rules. There is no external instruction-file input. The experiment does not change the CLI, implement a general loader or distribute a Rust archive.
