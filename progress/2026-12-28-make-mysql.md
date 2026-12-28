# MySQL and MariaDB in `make app` (15-163)

28 December 2026. `kscript make app DIR --api --database mysql|mariadb`. The
project's environment provides `mySql` or `mariaDb`, `.env` has
`DATABASE_PASSWORD` and `DATABASE_ROOT_PASSWORD`, and `make docker` and
`make deploy` name the database by its own scheme. `--service local` now also
takes a `mysql://` or `mariadb://` address of `.env`, on this machine only and
without options, under the rules that a PostgreSQL address has.

It needs a catalogue with libs #362 (`kscript/orm`, catalog/1159.1) and, for
Docker and deployment, kscript-libraries #367 (`kscript/server`). The compiler
still pins catalog/1128.1, so this waits for the pin to be raised.

Checked on Linux with a catalogue built from libs `01d466b2` and MariaDB 10.11:
the tests of the new project pass, `--service local` ran the migration, and sign
up, token, add and list a note worked through HTTP with the row in MariaDB. The
Docker and server plans build for both. Not checked: a MySQL server, a container.

## Left

| Item | State |
| --- | --- |
| The catalogue pin | The compatibility job raises it |
| Parity row 15-163 | Mark it done when the pin is raised |
