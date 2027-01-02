# The C# samples on native: the proof and its base

The 579 `.kscript` files of `samples/` in orimovo/kscript at `86248ad2` are the check that native behaves as C# 0.72.0 does.

| Added | What |
| --- | --- |
| [tools/samples.py](../tools/samples.py) | `baseline` records what C# does, `inventory` writes the table, `native` compares the converted samples on the VM and built |
| [plans/samples.md](../plans/samples.md) | One row for each sample, counted by the tool |
| [gaps](../tests/samples/gaps/batch-1.json), one file a batch, `csharp.json` beside them | Each difference with its files, and what C# did |
| [examples/samples](../examples/samples/README.md) | The converted samples |
| `tests/sample_parity.rs` | Runs `native` in CI, where the released catalogue is |

C# passes all 127 `.kscript` test files (1,378 tests). The 5 XML test files beside them (`samples/xml/tests/*.test.ks.xml`, 20 tests) pass on C# too and are left out, since native has no XML script dialect. The 207 files it refuses are mistakes kept on purpose under `mistakes/`.

Converted: the `diff`, `ledger`, `planner`, `sudoku` and `warehouse` programs and their tests.

## Found

| Id | Difference |
| --- | --- |
| S-1 | Gap: a fenced text block keeps the indentation of its lines. C# takes off that of the closing fence. The runner also looks past it in a scratch copy, where everything converted so far agrees with C# |
| S-2 | Gap: an imported interface cannot use `set<T>`, as a field or inside a method |
| 02-021, 15-115 | Decided: money prints as `GBP12.50`, and a test limits steps, not milliseconds |

Spelled differently, with the same behaviour: operators are `plus` on a struct (02-095), several sort keys take one stable `sortBy` each, and `scan`, `group_by` and `to_map` are loops. Each thing a conversion had to write another way has a row (`L-1`, `R-1` and on) in [gaps](../tests/samples/gaps/batch-1.json).

## Fixed on the way

`kscript fmt` never broke a long line in a file with a `set<T>`: the type is named after its position, so its "same program?" check failed. Test: `a_set_type_is_the_same_program_wherever_it_stands`.

## Checked

`python3 -B tools/check.py`, `python3 -B tools/samples.py native` with the 0.24.1 release, and `cargo test --test it -- sample_parity` on Linux (4 s).

Not checked: Windows and macOS. The runner test is Linux only.
