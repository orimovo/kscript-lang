# The rulings on the sample rows are written into the rows

- The design owner's rulings of 2 January are in `tests/samples/gaps/` and [the decisions](../plans/sample-decisions.md): 29 rows on purpose, 22 until after the move (each with why a site that moves does not need it), and the repairs and missing things that are due before the move. B-73 and A-141 are on purpose by their parity rows.
- The differences on purpose that give no error have a line on [the moving page](../docs/moving-from-csharp.md).
- R-8 and R-9 are closed: the samples use `min`, `max` and a list as a sort key. B-78 is closed: a model of another file works with `database.tables`, and the models no longer make their own tables.
- Not done: the design owner asked for one sentence in the owning chapter where a decision has no line to cite yet. The decisions page and the moving page are the record so far.

Checks: `python3 -B tools/samples.py native` on the VM with catalog/1430.1 (1378 tests, 10 programs, 436 other files, 0 not as recorded) and `python3 -B tools/check.py`, on Linux.
