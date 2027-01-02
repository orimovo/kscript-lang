# C# samples: data

`samples/data` is converted. Its 6 tests pass with `--service local`. Rows C-29 to C-33 in `tests/samples/gaps/c.json`.

Checked: the sample runner and `tools/check.py`, on Linux x64. `shop.kscript` was run by hand once.

Not checked: its output is not compared with C#, which the runner does not do for this file. `database/seeders` was checked but not run with `kscript db seed`. The index on `orders` was not read back from a database.
