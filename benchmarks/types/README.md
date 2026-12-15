# Reusing validated values

Compare [KScript](main.kscript), [Go](main.go) and [PHP](main.php) on 10,000 pairs of company IDs and ASCII handles. Each program validates the ID and handle once per pair, then uses both values ten times. Every use checks the normalized name and adds the ID, name length and inner loop index to a checksum. The only output is `501475000`.

The KScript control moves both assignments inside the inner loop. The runner checks the two refinement instruction sites against the loop positions before timing. The estimated change covers all work associated with the assignments, including conversion, temporary values and scope cleanup.

Run from the repository root with Python 3.10+, Go 1.20+, PHP 8+, and the pinned Rust toolchain on PATH.

```sh
cargo build --locked --release
python3 -B benchmarks/types/run.py --kscript target/release/kscript --samples 30 > types.json
```

Each build is timed once with existing toolchain caches. Each engine gets one untimed preflight. The runner rotates the first engine each round and checks every fresh process through exit. VM time includes loading, compilation and JSON output. PHP uses its CLI defaults. Go and standalone KScript run prebuilt executables. The raw observations are in nanoseconds. Summary times are in milliseconds with nearest-rank p95.

The paired percentage is the median of `100 × (reuse / repeated − 1)` across rounds for the same backend. Negative means faster reuse. This comparison includes process startup. It covers ASCII handles with ordinary spaces, positive in-range IDs and bounded arithmetic. It does not measure cold builds, peak RSS, heap allocations or the cost of invalid inputs.
