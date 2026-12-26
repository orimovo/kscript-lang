# Text read as a date or a time

`string->toDate()` and `string->toDateTime()`, for text whose type is only known at run time. `kscript/orm` needs them: a library has to compile on a release without `date` and `datetime`, so it cannot name the types.

| Item | Detail |
| --- | --- |
| Rule | The same as a `date` or `datetime` literal (`Domain::parse`). A date with a time is no date. A time without an offset is no time |
| Failure | `KS_TYPE`, caught as `Type`, as `toInt()` |
| `null` | `?->` keeps it |
| Owning chapter | [docs/native-types.md](../docs/native-types.md) |
| Approval | Robin, 26 December, group row A1 09-005 |

Check: `cargo test --locked --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -- native::text_reads_as_a_date`. It failed with `KS_METHOD` before the change.

⚠️ This reads input. It needs an independent security read.
