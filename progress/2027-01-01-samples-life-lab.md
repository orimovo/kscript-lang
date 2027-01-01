# C# samples: life-lab

`samples/life-lab` (five files, 26 tests) is converted under `examples/samples/life-lab`. Differences are C-1 to C-8 and the reused rows in `tests/samples/gaps/c.json`.

Checked: `python3 -B tools/samples.py native --kscript target/debug/kscript` (41 tests and 5 programs, 0 files not as recorded), `kscript check` on the four other files, `python3 -B tools/check.py`.

Not checked: the desktop window was type-checked only, not opened. The terminal menu was run only by its test. Only Linux x64. `kscript.json` and `index.html` of the sample are not converted.
