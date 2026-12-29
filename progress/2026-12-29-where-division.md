# `/` in a `where` condition

The left side of a test may divide: `.sold / .stock > 0.5` (parity 09-045). The tree holds `{div: [..]}`, the result is a `float`, and a whole number may divide one with decimals, as `/` does outside a condition. `kscript/orm` 0.1.0-rc.46 casts the left side and reads a divisor of zero as no value, where the language stops with `KS_DIV_ZERO`: a database cannot stop for one row the same way on every system. A regular expression stays out, by the owner's choice.

Checked on Linux: `model_filters`, and `tests/storage-divided.test.kscript` of kscript-libraries on SQLite and PostgreSQL 16. MySQL and MariaDB were not run. The test is skipped on 0.20.0, which refuses `/`.
