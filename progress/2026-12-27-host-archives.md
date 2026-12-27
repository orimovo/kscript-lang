# Independent host archives and native test builds

Milestone 0, [test run time](../docs/ci-cd.md#test-run-time). In [the previous queue run](https://github.com/orimovo/kscript-lang/actions/runs/52112661264) all host tests waited for the Windows archive. Start each OS after its own build and run macOS in six partitions. The explicit native leg of the macOS in-place update tests shares two links for 22 failure cases. The VM and fast backend keep all original inputs.

The Windows default archive groups 47 probes into four executables, with a fresh process per case and a loading control. The original top-level scripts still run in the VM and build individually on Linux and macOS, on main and in optimised runs. The grouped forms run in functions in separate modules, so they cannot replace all top-level builds.

## Checks

- Run `python3 -B tools/check.py`, `actionlint .github/workflows/{ci,branch,tests}.yml`, `cargo fmt --all --check` and `CARGO_PROFILE_DEV_DEBUG=0 cargo clippy --offline --locked --workspace --all-targets --all-features -- -D warnings`.
- With `CARGO_PROFILE_DEV_DEBUG=0`, the sorted output of `cargo nextest list --offline --locked --features host,lsp,mcp,fmt,debug,ide,fast-build --bins --tests` matched the combined six lists with `--partition count:N/6` (3,020 entries on macOS).
- Run `CARGO_PROFILE_DEV_DEBUG=0 KSCRIPT_TEST_NO_OPT=1 KSCRIPT_TEST_BATCH_NATIVE=1 KSCRIPT_TEST_BATCH_PROBES=1 cargo nextest run --locked --test it -E 'test(/^(large_values::one_operation_asks|tagged_enums::implicit_checks|struct_unions::a_value_checked|field_rules::every_boundary|in_place_updates::(typed_lists|a_size_that))/)'`. Repeat with both batch settings at zero and with the host features above. All six cases passed locally. One macOS run took 3.03 s for the default test group versus 13.40 s without the new batching, and 3.70 s versus 12.34 s with host features. Times exclude compilation of the harness. Compare hosted jobs and all nextest names including duplicates on the queue before drawing conclusions about Windows.
