# Native build probe

Run from the repository root with the pinned Rust toolchain, Go, Python 3.10+ and an uninstrumented release KScript binary.

```sh
python3 -B benchmarks/build/run.py --kscript target/release/kscript > build-probe.json
```

The [runner](run.py) uses the [typed workload](../types/README.md) with the same company ID change in Go and KScript. The original offset of 1 warms the toolchains. Five rounds set the offset to 2 through 6, keeping all IDs valid. Each edit adds 100,000 to the expected checksum. Both languages compile the edited source twice to fresh destinations. The second invocation keeps the source unchanged. Go can reuse its ordinary package cache. KScript starts a new rustc process with no incremental compilation flag.

The `emit_rust` observation includes process startup, loading, binding, source generation and JSON output. Direct `rustc_O` reads this generated source on standard input with the [backend flags](../../src/backend.rs) and includes linking. The runner requires the default KScript and `rustc_O` binaries to have the same SHA-256 for every edit. These are independent process observations, so their times need not add up exactly. The other two direct Rust builds vary optimization while retaining overflow checks. No KScript defaults change.

Build order rotates once per edit. Every executable must pass an untimed output check. The first binary from each measured build pair and each directly compiled Rust binary then get six fresh timed runs per edit in rotating order. The 30 process samples per variant include startup, output and exit. Raw samples are nanoseconds. Summaries are milliseconds with nearest-rank p95. Five build samples make the build p95 the largest observation. These results cover warm caches on a single machine. Cold toolchain builds, peak memory and larger programs need separate measurements.
