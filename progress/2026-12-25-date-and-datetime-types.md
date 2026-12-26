# `date` and `datetime` are types

25 December 2026. Bunch A1: rows 02-035 and 09-005, with the rows that kscript-libraries covers (01-084, 01-104, 01-110, 02-047, 02-049, 09-026, 09-029, 15-069).

| Change | Where |
| --- | --- |
| `date` (`YYYY-MM-DD`) and `datetime` (any offset in, `2026-12-25T10:00:00Z` out), `KS_DATE`, `KS_DATETIME` | src/domain.rs |
| Members `year`, `month`, `day`, `hour`, `minute`, `second`, `date` | src/values.rs |
| `where` compares them with `<` and `>` | src/compiler/filters.rs |
| `make model` writes them | src/make |

A fraction of a second is left out, so text order is time order.

## Checked

`cargo test --test it -- native:: language:: diagnostics::`, `python3 -B tools/check.py` and `cargo fmt --check`, on macOS arm64. The stored form on SQLite and PostgreSQL 17 by the branch `feat/a1-date-columns` of kscript-libraries.

## Open

| Item | State |
| --- | --- |
| 02-115, years and months as a length of time | Stays open: a calendar function, not a `duration` |
| An orm time of `with [orm.Timestamps]` | Still text. A refinement cannot stand on `datetime` yet |
| A field that `with [..]` brings in | The library gets a rule number, not the type name |
