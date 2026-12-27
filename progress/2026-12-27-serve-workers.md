# A provider is told how many workers serve

The owner decided on 27 December that password sign-in allows one check fewer than there are web workers, without a setting. The host sets `KSCRIPT_SERVE_WORKERS` for each provider of a site and removes any other value: [rules](../docs/security.md#how-many-workers-serve). The limit itself is a change in kscript-libraries. An older host sets nothing, so the limit stays at one there.

Checked on Linux: the `provider_messages`, `docs`, `docs_drift`, `project_locks` and `operator_mark` tests, Clippy and `python3 -B tools/check.py`. Windows and macOS are left to CI.
