# Windows host archive and waiting tests

Milestone 0, [CI test run time](../docs/ci-cd.md#test-run-time). In the [baseline queue](https://github.com/orimovo/kscript-lang/actions/runs/52119318228) the Windows host archive took 270 seconds, including 225 seconds in Cargo. The Windows test CLI now skips local ThinLTO while retaining optimisation level 1, overflow checks and debug assertions. Other targets, packaged runtimes and release profiles are unchanged.

The Windows host archive now shares the explicit native links for the same 22 in-place update cases as macOS. All inputs still run in separate processes, with each original VM and fast build and the individual Linux native builds. The scheduler test keeps all five cases on all three backends, with the same delays, failure status and log assertions. Only the waits for input overlap.

On macOS arm64, the following command took 13.86 seconds in nextest, versus 25.07 seconds on the baseline with batching disabled. The scheduler case alone went from 25.07 to 13.86 seconds. Compare the Windows archive plus its consumers on the merge queue separately. These local measurements exclude compilation of the harness.

```sh
CARGO_PROFILE_DEV_DEBUG=0 KSCRIPT_TEST_NO_OPT=1 KSCRIPT_TEST_BATCH_NATIVE=1 cargo nextest run --locked --features host,lsp,mcp,fmt,debug,ide,fast-build --test it --no-fail-fast -E 'test(=budgets::a_task_of_a_scheduler_has_its_own_time_and_is_named) | test(/in_place_updates::(typed_lists|a_size_that)/)'
python3 -B tools/check.py
cargo fmt --all --check
CARGO_PROFILE_DEV_DEBUG=0 cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
actionlint .github/workflows/tests.yml
```
