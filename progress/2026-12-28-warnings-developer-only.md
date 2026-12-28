# Check warnings are in the developer build only

The production `kscript check` lists mistakes and no warnings, as the user chose. Where a warning was to fail the check it refuses with `KS_LINT_UNAVAILABLE`. See [warnings](../docs/formatting.md).

Linux x64 release build of `kscript` without features: 3,117,176 bytes before, 3,066,960 after (50,216 less).

Checked: clippy with four feature sets, the lint and mistake tests with and without the developer features, and Branch tests. The tests that expect a warning run where the developer features are built.

This also takes `KS_SKIPPED`, which a project cannot switch off, out of the production command.
