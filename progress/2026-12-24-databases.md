# Models that save, filter and join by themselves

What `kscript/orm` 0.1.0-rc.20 needs from the compiler. Rules: [query fields](../docs/language.md#query-fields), [conditions](../docs/language.md#conditions), [new records](../docs/language.md#a-record-before-it-is-saved), [security](../docs/security.md#records-given-to-a-model-library).

| Parity row | New in the compiler |
| --- | --- |
| 09-045 filters | `Self.Filter`: `Book->where(.pages > 300 and .title->startsWith("The"))`, checked against the model and given to the library as data |
| 09-002, 09-003 create, numbered IDs | `Self.New` and `enum Filled { Id }`: a record without what the database fills in |
| 09-027 rules between fields | A model block takes `rule` lines. A library that exports `rules` receives them as data |
| 09-075 the record a field points to | `orm.BelongsTo<Author>` is described like the other relations |
| 09-082 foreign keys | `FieldType.references` names the other table and key. `cascade` and `setNull` are ordinary flags of the library |

A verb called in a file that does not import its library, `shop.Book()->find(1)`, says which import is missing. It was "Model has no method find", or a message about argument labels.

⚠️ Fixed before release: `update(id, read: 500)` with `rule read <= pages` saved the row, then failed on reading it back, and no later read of that row worked. The compiler checks a rule only when a call names all its fields. The library now adds the rule to the `UPDATE` itself, with the stored value on the other side.

| ⚠️ Changed for programs that ran before | |
| --- | --- |
| None | `Self.Filter` and `Self.New` are new names. `rule a < b` in a block was a syntax error |

| Design said | Built | Why |
| --- | --- | --- |
| `create(values: Self)` | `create(values: Self.New)` | `Self` needs every field, so `create(title: "Dune")` would ask for the ID that the database makes |
| A failed save throws `Type` with 422 | `Validation` | `kscript/routes` answers 422 for `Validation` and 500 for `Type` |

| Not built | Why |
| --- | --- |
| A field compared with another field, `.starts < .ends` | Refused with a clear message. Row 09-045 asks for it and stays open |
| Completion after `rule` in a model block | It works in a struct |

| Measured by CI, in bytes | main at `e005d736` | This branch |
| --- | ---: | ---: |
| Production CLI, Linux musl | 2,565,488 | 2,596,240 (+30,752) |
| Production CLI, Linux glibc | 2,521,368 | 2,552,080 (+30,712) |

The limit is 3,000,000. The largest built program stays at 887,144.

Checks: `cargo test --locked --features host,ide --test it -- model_filters::` on the VM and as built programs. The library's own tests run on SQLite and PostgreSQL.

# Transactions, migrations and old SQLite files

What `kscript/sql` 0.1.0-rc.10, `kscript/migration` 0.1.0-rc.4 and `kscript/database` 0.1.0-rc.1 need from the compiler and the host. Rules: [a command that works in the project](../docs/packages.md#a-command-that-works-in-the-project), [a transaction that stays open](../docs/processes.md#a-transaction-that-stays-open).

| Parity row | New here |
| --- | --- |
| 09-092 | The host marks `sql.begin` with `held` and sends `done` when a run or a request ends |
| 09-110, 09-112, 09-113 | `projectBlocks(..)`: a library finds the models and migration files of the project |
| 09-110, 15-121 | `"commands": {"db": {"program": "command"}}`: a library command runs as a program with the rights it is given, and may write new files into its own folders |
| 09-110 | `"folders": ["database/migrations"]`: a folder inside another one |

| ⚠️ Changed for programs that ran before | |
| --- | --- |
| None | `projectBlocks` is a new name, and only a library may use it. The help of `KS_GRANT` names `--service` too |

| Decided here | Why |
| --- | --- |
| `kscript/service` stays as it is | Its source is pinned by digest. The host does the marking |
| `db` checks the lock of the main program | It runs the same packages |
| A library without a pin may offer such a command | It runs as the project's own code, with no right by itself |
| `kscript lib add` gives a library with such a command no labels | Programs import it too. With `dev` labels a normal build refused the import |
| One call may take 15 minutes in a command | A change of a large table takes longer than a query. A program keeps its five seconds |

Checks: `cargo test --locked --features host,ide --test it -- project_blocks:: bootstrap_folders:: commands::` and `cargo test --features host --bin kscript service::`. The libraries run `tests/atomic.py`, `tests/database_command.py` and `tests/migration.py` on SQLite and PostgreSQL.

## Security review

24 December, by someone who wrote none of it, on macOS with SQLite and PostgreSQL 17. Each problem was seen in a run first. Its test fails on the code before the fix. Tests are in kscript-libraries.

| Fixed in the libraries | Test |
| --- | --- |
| ⚠️ SQLite: dropping `authors` with `--lose authors` also deleted every row of `books` | `a_dropped_table_takes_no_rows_of_another_one`, `tests/database_command.py` |
| ⚠️ SQLite: changing a column dropped another column that a `statement()` had added, with its values | `a_rebuilt_table_keeps_what_a_statement_made`, `tests/database_command.py` |
| ⚠️ SQLite: a filter or delete on a column that was not migrated yet matched every row | `a_name_without_a_column_is_never_a_text` |
| SQLite: changing a column lost indexes that a `statement()` had made, and failed when a view read the table | `a_rebuilt_table_keeps_what_a_statement_made`, `a_file_with_tables_is_adopted..` in `tests_change.rs` |
| Two `rollback` commands at once undid more than each had shown | `services/src/storage/tests_change.rs`, both databases |
| `where({})` and `findBy({})` matched every row | `tests/storage-where.test.kscript` |
| `make --rename books.note=authors.bio` renamed inside `books`. A wrong `--fill` or `--drop` was taken or ignored | `tests/database_command.py` |
| `check` passed when only the type of a field or the key had changed | `tests/database_command.py` |
| A NUL in a text gave different results on the two databases | `tests/storage-where.test.kscript`, `tests_change.rs` |
| One rebuild in the history switched foreign keys off for every later run | `tests_change.rs` |

| Left, and written down | |
| --- | --- |
| `kscript db adopt` refuses a file with virtual tables | After its copy. No table is changed |
| SQLite: a trigger on a table stops a change of its columns | Nothing is changed |
| SQLite does not check `length` | The model does |
| PostgreSQL: a value written after the check for losses is not seen | Stop the program first |
| A web request or a file inside `atomic` is not undone | |
| `where(code: "x")` and `create(code: "x")` can name another file's `private` field. A condition cannot | Older than this work. RECORDS-1 in [the scratch pad](../SCRATCHPAD.md) waits for a decision |
