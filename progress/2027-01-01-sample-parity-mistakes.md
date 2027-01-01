# The sad paths of the C# samples on native

Milestone: sample parity ([inventory](../plans/samples.md)). Rule: a file that C# refuses is refused on native for the same mistake at the same place.

Converted `tests/mistakes/sad-path` (237 files) and `sad-path.test.kscript` (472 cases). The files keep their `// expect` lines with native's codes and words; a line that native does not meet stays as C# writes it, and its case is listed as a gap in `tests/samples/gaps/b.json`.

Native at f44d22c1 plus this change does not meet the original in 126 of the 472 cases. The faults it accepts without a word are listed as B-1 to B-7.

Runner: `{}` in the sentence above a test with `@cases` is the name of the row; files that C# refuses do not name libraries to add; a helper file has no original.

Checks: `python3 -B tools/samples.py native --kscript target/release/kscript` (487 tests, 5 programs, 259 other files, 0 not as recorded), built with `--features ide,testing,host` against catalog/1405.1 on Linux; `python3 -B tools/check.py`.

Not checked: Windows, macOS, and the rest of `tests/mistakes`, `performance`, `run` and the single files.
