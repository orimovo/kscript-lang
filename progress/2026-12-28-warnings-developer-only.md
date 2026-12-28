# Check warnings are in the developer build only

The production `kscript check` lists mistakes and one warning, `KS_SKIPPED`, as the user chose: it says what a response leaves out. Where a warning was to fail the check it refuses with `KS_LINT_UNAVAILABLE`. See [warnings](../docs/formatting.md).

Linux x64 release build of `kscript` without features: 3,117,176 bytes before, 3,071,056 after (46,120 less). Keeping `KS_SKIPPED` costs 4,096 of that.

Checked: clippy with four feature sets, the lint and mistake tests with and without the developer features, and Branch tests. The tests that expect a warning run where the developer features are built.

Naming warnings left the production command with the others.
