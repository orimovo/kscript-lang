# Start default shards while the host builds

In [the previous run](https://github.com/orimovo/kscript-lang/actions/runs/52098927092) the macOS default archive took 43 seconds, the slowest default archive took 66 and the Windows host archive took 145. Each suite now waits on its own archive matrix. The two matrices share the build and execution steps, including local fallback and the checks for the checkout and toolchain. A filtered branch run still selects just the host.

Verified locally with `actionlint .github/workflows/tests.yml` and `python3 -B tools/check.py` (304 tests, 37 skipped). For the full queue run, compare the nextest inventory by OS, suite and test name including repetitions against all 15,108 results. Include all six producers, 24 shards and both parallel jobs when measuring runner use.
