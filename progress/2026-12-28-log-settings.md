# Log level and format in kscript.json (15-065)

`log` in `kscript.json`, and `log` in an environment, set the level and the format of `kscript run` and `kscript serve`. Flags win. No key names a file, and built programs read flags only. See [the log of a program](../docs/debugging.md).

Checked: `tests/logging.rs`, clippy with four feature sets, `tools/check.py`.
