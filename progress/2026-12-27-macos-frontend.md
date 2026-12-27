# Start the macOS parallel suite with the archive builds

In [the full run before this change](https://github.com/orimovo/kscript-lang/actions/runs/52095060397), macOS host shard 2 took 413 seconds including 168 for parallel execution. Run that build and Clippy independently on macOS as on Windows. Archive-only consumers on both systems no longer restore Cargo build caches. A local build remains the fallback and main still populates the caches.

Verified with `actionlint .github/workflows/tests.yml` and `python3 -B tools/check.py`. For hosted verification run CI manually on the branch, compare the 15,108 nextest passes by OS, suite and name including repetitions, check Clippy on each OS and sum job durations. The PR records hosted measurements. Local checks do not establish hosted timings.
