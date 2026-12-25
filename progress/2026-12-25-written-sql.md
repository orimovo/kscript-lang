# Written SQL

Parity row 14-151: built SQL text passed to `kscript/sql` or a `migration` block is a build error. Migration values made by hand are not checked (`docs/security.md`).

| Done | |
| --- | --- |
| `written` parameter | `text: written string` and `written list<string>`; `KS_SQL` for anything else |
| Who builds SQL | `kscript/database`, `migration`, `orm`, `sql` by name, and the entry of a package the application pins (one place: `Graph::builds_sql` in `src/modules.rs`) |
| Ways round | No function value of such a function; `kscript/service` refuses a `sql.` request from other files, at build or at run (`KS_SQL`) |
| Libraries | kscript-libraries branch `feat/written-sql` marks the parameters; `Statement` is sealed |

Check: `cargo test --features host,debug,ide,mcp,lsp --test it written_sql::` (9 passed).

## Open

- Migration values: see `docs/security.md`.
- `Model->schema(dialect)` returns built SQL, so an application cannot put it into `sql.migration`. `database.tables` makes the table.
- `written` on an application's own function checks its callers, and gives its body nothing.

## Later

- `written` on a struct field too. It works on branch `feat/sql-written-fields` (both repositories): checked while compiling, no seal, no new grant. It is about 175 compiler lines, over the 100 it was to fit in. It also refuses `list->push` and `->map` results of migrations, and needs the package test of `kscript/migration` moved. Its library suites were not run.
