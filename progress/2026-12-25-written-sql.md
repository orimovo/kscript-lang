# SQL is written in the program

Parity row 14-151: SQL that the program builds is a build error.

| Done | |
| --- | --- |
| `written` parameter | `text: written string` and `written list<string>`; `KS_SQL` for anything else |
| Who builds SQL | `kscript/database`, `migration`, `orm`, `sql` by name, and a package the application pins (one place: `src/modules.rs`) |
| Ways round | No function value of such a function; `kscript/service` refuses a `sql.` request from other files, at build or at run (`KS_SQL`) |
| Libraries | kscript-libraries branch `feat/written-sql` marks the parameters; `Statement` is sealed |

Check: `cargo test --features host,debug,ide,mcp,lsp --test it written_sql::` (6 passed).

## Open

- A migration value or a `sql.change` loss list made by hand, or parsed from JSON, still carries any SQL (`docs/security.md`).
- `Model->schema(dialect)` returns built SQL, so an application cannot put it into `sql.migration`. `database.tables` makes the table.
- `written` on an application's own function checks its callers, and gives its body nothing.

## Later

- `written` on a struct field too, so data cannot become a migration value. It works on branch `feat/sql-written-fields` (both repositories): checked while compiling, no seal, no new grant. It is about 175 compiler lines, over the 100 it was to fit in. It also refuses `list->push` and `->map` results of migrations, and needs the package test of `kscript/migration` moved. Its library suites were not run.
