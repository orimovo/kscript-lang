# Scripts: repairs after the join

| Changed behaviour | Where | Check |
| --- | --- | --- |
| A built program lends its place table to the log. "body order" and ownKiB are inside their limits | `src/failures.rs` | Linux run 51801043713 |
| The steps and time of a type's function count for the run | `src/vetting.rs` | `tests/budgets.rs` |
| A round of `kscript schedule`, and a built `schedule.kscript`, has 50,000,000 steps or `--steps N`. A round that runs out is followed by the next | `src/schedule.rs`, `src/words.rs` | `tests/schedule.rs` |
| Leaving a `finally` no longer drops a mistake | `src/compiler/exceptions.rs` | `tests/caught_mistakes.rs` |

The step budget is for a round, not for each task. A number for one task needs a new step primitive, which is not decided.

Narrow tests with `--features host,mcp,fmt,lsp,debug,ide,fast-build` on macOS. The full run is on GitHub.
