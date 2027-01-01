# The sad paths of the C# samples on native

Milestone: sample parity ([inventory](../plans/samples.md)). Rule: a file that C# refuses is refused on native for the same mistake at the same place.

Converted `tests/mistakes/sad-path` (237 files) and `sad-path.test.kscript` (472 cases). The files keep their `// expect` lines with native's codes and words; a line that native does not meet stays as C# writes it, and its case is listed as a gap in `tests/samples/gaps/b.json`.

Native does not meet the original in 125 of the 472 cases; each records how it fails. The faults it accepts without a word are listed as B-1 to B-7.

Runner: files that C# refuses name no library to add (one imports `kscript/maths`).

Checks: `python3 -B tools/samples.py native --kscript target/release/kscript` (493 tests, 7 programs, 267 other files, 0 not as recorded, with the branch of the program samples merged), built with `--features ide,testing,host` against catalog/1405.1 on Linux; `python3 -B tools/check.py`.

Not checked: Windows, macOS, and the rest of `tests/mistakes`, `performance`, `run` and the single files.
