# A model on a further database (09-017)

The compiler checks `database:` in a model and migration header against the application's list and tells a reference where the other model is. The host admits `sql.query` of a listed database as a read, also in `parallel`, and gives `db migrate` the operator's mark behind `sql.on`. The rest is in kscript-libraries.

Checked on Linux with `tests/named_databases.rs`, the unit tests of `service.rs`, and the library tests of the branch. Not run: the full suite, PostgreSQL, MySQL, macOS, Windows.
