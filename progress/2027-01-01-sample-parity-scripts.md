# Single test scripts, trailing commas and performance samples on native

Milestone: sample parity (`python3 -B tools/samples.py inventory`). Rule: every test and check of the C# sample is kept, and what is written another way has a row in `tests/samples/gaps/b.json`.

Converted `tests/{strings,types,random-bytes,scripts}.test.kscript`, `tests/performance`, `tests/mistakes/trailing-commas*.kscript` and the scripts and data they need. Two rows of batch A that waited for the trailing-comma files are put right.

Checks: `python3 -B tools/samples.py native --kscript target/release/kscript` (1259 tests, 7 programs, 351 other files, 0 not as recorded), Linux.

Not checked: Windows, macOS.
