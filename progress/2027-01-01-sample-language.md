# The C# samples on native: the language tests

The 145 `.kscript` files of `samples/scripts/tests/language`, 93 of them test files with 704 tests, their data files and the helpers they import are converted to [examples/samples](../examples/samples/README.md). Each test and check is kept. Differences are in [gaps](../tests/samples/gaps/a.json) and counted in [plans/samples.md](../plans/samples.md).

## Read with care

Rows called `SILENT` in `a.json`: the same code means something else natively and nothing says so. A row is a gap when a test of it fails, and "worked around" when the file is written another way.

| Where | What was done |
| --- | --- |
| Project natives such as `MicrowaveButton` | Native has no global types, factories or types made from another. The test files write what they use of them as structs and functions; `samples/scripts/natives` is not converted |
| `grid-cells`, `grid-shapes` | Helper functions in the test files stand for `->cells`, `->positions_of` and masks of any size |
| Signing keys, hashes and the fake model | `kscript/crypto` and `kscript/ai` need grants that the sample run does not give, so those tests throw and are gaps. They never call the library |
| A refused value | C# names it `Shape`. The converted check expects `Type` |

## Checked

`python3 -B tools/check.py`, `python3 -B tools/samples.py native` with a build of this revision and catalogue `catalog/1405.1` (719 tests and 5 programs, 0 files not as recorded), and `kscript-fmt --check` on the converted scripts, on Linux.

Not checked: Windows and macOS.

[Moving from C#](../docs/moving-from-csharp.md) lists the silent differences that are on purpose.

Each test of a gap records how it fails (`fails`), so no other failure passes in its place. The design owner's verdicts are in the rows. Gaps that are on purpose there still hold the C# expectation, and are to be rewritten to the native one.
