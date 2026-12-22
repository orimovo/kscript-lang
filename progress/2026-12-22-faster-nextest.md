# Faster frontend tests in CI

`frontend` now runs four nextest shards per OS instead of two, and builds tests without debug info (`CARGO_PROFILE_DEV_DEBUG=0`). No test is skipped or removed.

- Before: most of each nextest step was test run time, from CPU-heavy scripts on a debug `kscript`. rust-cache holds dependencies only, so warm and cold builds took about the same.
- Check: `python3 -B tools/check.py`; per-shard test counts in the run's nextest summaries add up to the two-shard totals.
- Timings: see the pull request.
