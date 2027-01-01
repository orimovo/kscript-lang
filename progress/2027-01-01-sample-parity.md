# The C# samples on native: the proof and its base

The 579 `.kscript` files of `samples/` in orimovo/kscript at `86248ad2` are the check that native behaves as C# 0.72.0 does.

| Added | What |
| --- | --- |
| [tools/samples.py](../tools/samples.py) | `baseline` records what C# does, `inventory` writes the table, `native` compares the converted samples on the VM and built |
| [plans/samples.md](../plans/samples.md) | One row for each sample, counted by the tool |
| [gaps.json](../tests/samples/gaps.json), `csharp.json` beside it | Each difference with its files, and what C# did |
| [examples/samples](../examples/samples/README.md) | The converted samples |
| `tests/sample_parity.rs` | Runs `native` in CI, where the released catalogue is |

C# passes all 127 test files (1,378 tests). The 207 files it refuses are mistakes kept on purpose under `mistakes/`.

Converted: the `diff`, `ledger` and `planner` programs and their tests.

## Found

| Id | Difference |
| --- | --- |
| S-1 | Gap: a fenced text block keeps the indentation of its lines. C# takes off that of the closing fence. The runner also looks past it in a scratch copy, where everything converted so far agrees with C# |
| 02-021, 15-115 | Decided: money prints as `GBP12.50`, and a test limits steps, not milliseconds |

Spelled differently, with the same behaviour: operators are `plus` on a struct (02-095), a method that changes its record works on a `var` and on its own line (17-003), several sort keys take one stable `sortBy` each, and `scan`, `group_by` and `to_map` are loops.

## Checked

`python3 -B tools/check.py`, `python3 -B tools/samples.py native` with the 0.24.1 release, and `cargo test --test it -- sample_parity` on Linux (4 s).

Not checked: Windows and macOS. The runner test is Linux only.
