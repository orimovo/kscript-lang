# The last test files of batch B on native

Milestone: sample parity (`python3 -B tools/samples.py inventory`). Rule: every test of the C# sample is kept under its name, and what differs has a row in `tests/samples/gaps/b.json`.

Converted `tests/highlight.test.kscript`, `tests/run/setup-handle.test.kscript` and `tests/mistakes/{argument-kinds,convert,csv-values,grid-shapes,text-arguments}.test.kscript`. Native refuses a mistake when it checks, so the five mistake tests ask about one script for each mistake, listed under `added` with `"wrong": true`. The runner requires such a script to fail `check`.

Checks: `python3 -B tools/samples.py native --kscript target/release/kscript` (1316 tests, 7 programs, 351 other files, 0 not as recorded), Linux.

Not checked: Windows, macOS.
