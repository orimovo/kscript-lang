# Settings, grants and package versions (15-062, 15-063, 09-017, 15-084, 05-040, 15-135, 15-131)

| Row | What | Test |
| --- | --- | --- |
| 15-084 | `kscript serve --migrate` and `KSCRIPT_SERVE_MIGRATE=1`, off by default | `tests/serve_migrate.rs` |
| 15-062, 15-063 | Addresses from a variable that the provider settings name (the code is in kscript-libraries) | `services/src/address.rs` there |
| 15-135, 15-131 | `lib add owner/repository@` a version, series, `latest` or tag, pinned as a commit | `src/published.rs` |
| 09-017 | `"databases"` beside `kscript/sql`, checked by the lock, compiler and host | `tests/named_databases.rs` |
| 05-040 | `--read`, `--write` and `--edit` with `NAME=DIR`, reached as `NAME:file` | `tests/named_folders.rs` |

Release note: a program that uses `sql.on(..)` now has to list its databases beside `kscript/sql` in `kscript.json`, then run `kscript lock`.

Not done: a model on a named database (rest of 09-017), and older versions of `kscript/` libraries (rest of 15-131).

Checked on Linux, as root in a container, with `cargo test --features host,ide` on the unit tests and on the integration modules that the change touches, `cargo clippy` and `python3 -B tools/check.py`. Failing there for reasons of the machine: one disk test that needs a user without root, a `wget` installer test, tests that need the `fast-build` feature, and `local_service` tests that sometimes meet "Text file busy" when run side by side. Not run: the full suite, macOS and Windows.
