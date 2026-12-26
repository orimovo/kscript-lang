# Parity rows for file storage and calls to other services

Bunch A11. The code is in [kscript-libraries#209](https://github.com/orimovo/kscript-libraries/pull/209). ⚠️ Land this only after it, and after the catalogue is raised.

| Rows | State |
| --- | --- |
| 05-048, 05-051, 06-057, 06-059, 06-060, 10-097, 10-098, 10-103 | Ticked |
| 10-099 | Partly: not tried against a RustFS server |
| 06-060 | Worked on main already. Checked with `tests/client_waits.py` and `tests/client_files.py` |

| Found on the way | Reproduce, `kscript` 0.17.0 |
| --- | --- |
| A method named `get` of a struct from another file is not called. `value->get("k")` gives the built-in map `get`, here null | `export struct Box { name: string  fn get(key: string): string => "mine {key}" }` with `export fn open(): Box => Box(name: "a")`, then `echo lib.open()->get("k")` in the importing file. The same code in one file is right |
