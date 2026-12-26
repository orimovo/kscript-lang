# Windows parallel tests and bare calls

In [the previous run](https://github.com/orimovo/kscript-lang/actions/runs/52002866433) Windows shard 2 took 662 seconds. The parallel build and tests accounted for 156 seconds. When Windows is selected, a separate job now runs the same command. Linux and macOS keep that command on shard 2. Filtered and documents-only runs still skip it.

The bare-call test keeps each rejected call in a separate program so every expected diagnostic is checked. The 13 accepted calls each have their own scope in one program. In an isolated macOS test harness with fast builds and unoptimised native examples, the median of three runs fell from 11.05 seconds to 1.81 seconds. Hosted timings vary.

Run `python3 -B tools/check.py`, then `KSCRIPT_TEST_NO_OPT=1 CARGO_PROFILE_DEV_DEBUG=0 cargo test --locked --test it -- bare_updates::a_result_the_receiver_could_store_is_not_dropped --exact`. Repeat with `--features fast-build` before `--test it`. The hosted Windows run checks the additional job.
