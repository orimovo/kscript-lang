# Reuse test builds across runners and cases

Compare with [the preceding full run](https://github.com/orimovo/kscript-lang/actions/runs/52011774296). Sum the durations of jobs that ran and separately measure the time from the first start through ci-ok. Verify the six isolated soak jobs, all four ecosystem parts and the test names in each frontend suite. The service build now resolves libraries main once per run. Each compiler and service artifact uses its producer's attempt so a partial retry can find it.

In the unoptimised default Windows and macOS suites the two private field tests and two collection tests build groups of cases. Each case still runs in a new process. Both VM inputs for private fields and all 22 invalid collection cases keep their original scripts. The grouped native cases run in functions. Linux, fast-build and optimised checks continue to build individual top-level scripts.

On macOS all four focused tests passed in both configurations. Use `KSCRIPT_TEST_NO_OPT=1 cargo test --locked --test it -- in_place_updates::typed_lists in_place_updates::a_size_that private_fields::another_structs_rules private_fields::nothing_else` and repeat with `--features fast-build` before the separator. Run `python3 -B tools/check.py` and `actionlint .github/workflows/{ci,compatibility}.yml`. Hosted timings and cross-platform results belong on the PR.

[The first run with shared builds](https://github.com/orimovo/kscript-lang/actions/runs/52018991783) matched all 15,108 frontend passes by platform, suite and name. The six soak jobs and their build used 769 runner-seconds, down from 1,609. Windows host shard 1 spent 95 seconds on Clippy in an 8m 51s job. Move that same command to the 3m 09s parallel execution job. Check the step ran once on each platform.
