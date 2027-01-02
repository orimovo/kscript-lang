# Fixes on a diagnostic

The first part of row B-15, in the shape the design owner ruled.

- A diagnostic that has a correction carries `fixes`: a list of `title`, `certain` and `edits` (`file`, `start`, `end`, `text`). `--json` and the editor's quick fix show the same title.
- A mistyped enum member or argument label says which one is near and offers it. Neither is `certain`.
- The unowned sample rows are sorted: A-7, A-13 and A-136 are on purpose, and 24 rows wait until after the move, which `samples.py inventory` counts apart.

Checks: `tests/diagnostics.rs`, the sample runner on the VM and `python3 -B tools/check.py`, on Linux.

Still open: the older `edits`, `certain`, `suggestion` and `replacement` fields are still written beside the list; a fix is not yet checked before it is attached; `check --fix --dry-run` is not built; the other fixes of the ruling.
