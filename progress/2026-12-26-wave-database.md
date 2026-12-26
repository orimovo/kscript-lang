# Variables for a provider, kept connections, named databases, serve --migrate

| Rows | Change | Test |
| --- | --- | --- |
| 15-062, 11-033, 15-127 | The provider gets the variables that its settings and `--read-env` both name | tests/provider_variables.rs |
| 05-058 | `hostTalk` keeps one connection; kscript/net 0.2.0 has `talk` | tests/kept_connection.rs |
| 09-017 (part) | A named database reads in `parallel` and holds a transaction | `only_listed_operations_are_reads`; kscript-libraries tests |
| 15-084 | `serve --migrate` with a named service, `--production` with it | tests/serve_migrate.rs |

| Open | |
| --- | --- |
| kscript-libraries | Branch `feat/wave-database` there: `databaseEnv`, `tokenEnv`, `net.talk`, `atomic(on:)`. Needs a compiler newer than 0.18.0, then `needs-newer-kscript.txt` |
| 09-017 | No model on another database and no `db migrate --database` |
| Security read | Variables to the provider, `hostTalk`, transactions on a named database, `serve --migrate` (the migration runs without `KSCRIPT_ENV`, so `db` commands do not refuse a production server) |
