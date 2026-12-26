# Minus, checks in list searches, ignoreCase and typed text (A15)

| Row | Now | Before |
| --- | --- | --- |
| 02-018 | `-2 ** 2` is `-4` | `4` |
| 02-122 | `-5->abs()` is `5` | `-5` |
| 02-030 | `GBP9.50 + "GBP 0.50"` is `GBP10.00`; `<` and `>` read the text | the texts were joined; `>` stopped the script |
| 02-075 | `folder + "may"` is `reports/may` for a `filePath` | `reportsmay` |
| 03-056 | `countOf`, `indexOf`, `split` of a list run a check | `0`, `-1` or one group |
| 03-003 | `ignoreCase` folds as `lower()` does, letter by letter | A to Z only |

## Behaviour that changes

| Change | What to write for the old answer |
| --- | --- |
| Money or a duration with text on the right adds instead of joining | `"{price}{text}"` |
| A `filePath` with text that starts with a letter or digit gets a `/` | `"{folder}{text}"` |
| Text added to a `filePath` that would add a `..` part is `KS_ARGUMENT` | `"{folder}{text}"` |
| A function held in an `any` value is refused by `countOf`, `indexOf`, `split` (`KS_ARGUMENT`) | give the check itself |

## Not covered

- A database query with `ignoreCase` (`kscript/orm`) folds A to Z only.
- Text `split` with a check is still refused. A pattern does it: `->split(/\d/)`.
- `.field` as a check works on maps. On a list of structs it is `KS_IMPORT`, on main too.
- The library rows ticked here need kscript-libraries PR 270.

## Checks

`cargo test --features host,lsp,mcp,fmt,debug,ide,fast-build --test it everyday_values`: 8 passed (macOS ARM64). The new doc examples were run. Linux and Windows: Branch tests.
