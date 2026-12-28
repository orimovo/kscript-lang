# A condition may name two fields

Parity row 09-045, in part. `Book->where(.sold > .stock)` gives the library `{field, op, other}`. Both fields must hold the same kind of value; IDs the same model; not money, hidden, a list or a map. This is in the compiler because conditions are checked and lowered there.

Check: `cargo test --test it model_filters`, and `tests/storage-compared.test.kscript` in kscript-libraries on SQLite. PostgreSQL runs in CI. Arithmetic, `??`, `->lower()`, `->trim()` and regular expressions are still refused.
