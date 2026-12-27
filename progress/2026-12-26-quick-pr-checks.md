# Quick checks before the full merge queue run

The preliminary run tests the Linux unit suite, CLI, diagnostics and directly matched integration modules. It cannot report the full verdict. A policy change runs both workflows for the transition. Queue branch pushes run every platform, the site and all four ecosystem parts. The queue requires a successful full run and handles one candidate at a time.

The local macOS archive trial matched all four default, four offline and four host partitions by test name. Use `python3 -B tools/check.py`, `actionlint` on the changed workflows and `mergify config validate`. Compare hosted nextest names including repetitions per platform and suite, check the six soak jobs, all ecosystem commands and both stage durations. The PR records the results. A live queue merge and warm main caches are separate checks after rollout.

## Native test build costs

[The first hosted archive run](https://github.com/orimovo/kscript-lang/actions/runs/52024925578) matched all 15,108 nextest results by platform, suite and name. Its 24 archive consumers and six producers plus the parallel Windows job used 135m 30s of runner time, down from 147m 36s. In Linux default shard 1 the private input test took 37.526s and the exit-code test took 10.989s.

The three private-field rejection tests now share one native build each in the unoptimised Windows and macOS runs. The default Linux archive run opts into the same grouping for these and the existing private and collection probes. Each failure gets its own process. The grouped native probes run inside functions. All original scripts remain in the VM, fast-build, optimised and Linux main runs. The exit-code test still builds all five entry points, with at most two independent builds at once.

With `KSCRIPT_TEST_NO_OPT=1` on macOS, the private input case went from 12.69s to 1.82s. Across the three tests, 26 compiler checks, 31 VM inputs and 26 native executions matched. For a local comparison, run `KSCRIPT_TEST_NO_OPT=1 KSCRIPT_TEST_BATCH_NATIVE=1 cargo test --locked --test it -- private_fields::input_supplying private_fields::dynamic_paths private_fields::a_write_outside script_arguments::main_chooses_the_exit_code in_place_updates::typed_lists in_place_updates::a_size_that private_fields::another_structs_rules private_fields::nothing_else`. All eight passed, also with `--features fast-build` before the separator. Compare hosted durations on the same OS and feature set. Concurrent test times overlap.

## Library test service provenance

CodeQL alert 26 flagged a dynamic checkout in scheduled and manual compatibility runs. The producer and every consumer now fetch the fixed libraries main branch. The consumer accepts the producer's full commit ID only if it identifies a commit in that history. Each workflow builds the service once and shares it within that run. Full CI builds the service alongside the compiler. The previous cross-run executable cache has been removed.

Run `python3 -B tools/check.py` and `actionlint .github/workflows/{ci,compatibility,library-service}.yml`. The temporary Git regression exercises a current and previous main commit, an unrelated branch, a tree, a missing object, a short ID, a branch name and an empty value. On a rewritten main history a partial retry must fail if it cannot verify the original revision. Check the CodeQL verdict and hosted timings in the PR.
