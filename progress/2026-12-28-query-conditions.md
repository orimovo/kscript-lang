# A condition works its left side out

Parity row 09-045. `where(..)` takes `->lower()`, `->trim()`, `??`, `+`, `-`
and `*` on the left of a test. The library gets a `calc` tree with no `field`,
so an older `kscript/orm` cannot test another thing. Hidden fields, enums and
division are refused.

`kscript/orm` turns the tree into SQL in kscript-libraries, which checks the
rows on SQLite, PostgreSQL, MySQL and MariaDB. Regular expressions are not part
of this.

`tests/model_filters.rs` covers the tree and each refusal. Its case that
refused `.title->lower()` now refuses `.title->upper()`.
