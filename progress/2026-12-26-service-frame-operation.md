# What a call to `kscript/service` begins with

A file that may not send SQL of its own gives a frame that shows what it asks for ([security](../docs/security.md)).

| Frame | Rule |
| --- | --- |
| First field | An operation, `area.name`, outside `sql` |
| A route, `area.on` | The third field is an operation of the same area, not a route |
| Anything else | `KS_SQL`: at build when the source shows it, else at run |

The rule is `sql_free` in `src/values.rs`, used by the build and by both backends.

## Checked

| What | Result |
| --- | --- |
| `cargo test --test it written_sql::` with the full features, macOS | pass |
| The frames that the libraries write, by search of kscript-libraries `main` | each begins with an operation |

Not run here: the library tests, the other tests, Linux, Windows.
