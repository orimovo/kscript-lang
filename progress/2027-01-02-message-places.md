# A message points at what has to change

Milestone: diagnostics parity (gap B-14, ruled by the design owner). Rule and table: [errors.md](../docs/errors.md#where-a-message-points).

## Changed

- `check` and the editor report these at the ruled text: an unknown type (its name), an import that cannot be used (the quoted path; a cycle names the file and line that import it), a name declared twice (the second, with the line of the first), a missing member of an import (the member), `foreach`, `print` and `switch` (the word, with `for`, `echo` or `match` as the fix), `if`, `while` and `for` with nothing before `{` (the brace), a `match` without arms or an arm without `=>`, a number or text that cannot be read (its start), `try` without `catch`, `=>` before a block, and a function that can end without a value (its name).
- Gap B-14 is closed as on purpose for the extra argument, the flag after `not`, the null receiver, the old method's name, `+=` without `let` and the rows above where C# points elsewhere.
- B-70 (on purpose): an unknown unit such as `5q` is reported over the whole number, and the message names the part that is not a unit. C# points at the unit.
- B-71 (gap, moved from B-14): `elif` after `else` and `elements/no-content` report another mistake first.

## Checks

- `tests/message_places.rs`: one test per row, with the column, through `check --json`.
- `python3 -B tools/samples.py native` with a catalogue fetched with `--services`: no file differs from its record.

## Not checked

- macOS, Windows and musl.
- A file that is one part of a package library keeps the place of the whole statement for a type name.

## Size

Linux x64 production command with both changes of this branch, against main at `bfff24d0`: static profile-guided 3,220,832 bytes (main 3,211,968), ordinary release 3,218,184 (main 3,208,016).

⚠️ The static build is 832 bytes over the budget of 3,220,000. The coordinator asks the owner for a higher ceiling, as this and other open changes do not fit together. `benchmarks/budgets.json` is not changed here.
