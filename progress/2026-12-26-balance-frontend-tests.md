# Balance the frontend tests

In [CI on main](https://github.com/orimovo/kscript-lang/actions/runs/51994528935) the last Windows shard took 771 seconds, including 153 seconds for the parallel build and tests. Shard 2 took 454 seconds. Run that step on shard 2 and run the examples just after the default tests. Both the five-shard and eight-shard runs keep all commands. Filtered runs still run only the requested tests.

The two early-output tests stop each child after the expected lines arrive and check for a buffered final line. The long output test still verifies all 40,000 lines and successful completion. On macOS the two tests together took 32.55 seconds before and a median of 1.83 seconds after, excluding Cargo builds. The effect on hosted runners needs a full CI run.

Recheck with `python3 -B tools/check.py` and `KSCRIPT_TEST_NO_OPT=1 CARGO_PROFILE_DEV_DEBUG=0 cargo test --locked --test it -- does_not_wait_for_long_work --test-threads=1`. Repeat the Rust check with `--features fast-build` before `--test it`.
