# Scripts: repairs after the join

| Changed behaviour | Where | Check |
| --- | --- | --- |
| A built program lends its place table to the log. "body order" and ownKiB are inside their limits | `src/failures.rs` | Linux run 51801043713 |
| The steps and time of a type's function count for the run | `src/vetting.rs` | `tests/budgets.rs` |
| A round of `kscript schedule`, and a built `schedule.kscript`, has 50,000,000 steps or `--steps N`. A round that runs out is followed by the next | `src/schedule.rs`, `src/words.rs` | `tests/schedule.rs` |
| Leaving a `finally` no longer drops a mistake | `src/compiler/exceptions.rs` | `tests/caught_mistakes.rs` |
| A round ends after a function has run, so each starts with all the steps. The next look starts with the functions that had no turn | `kscript/schedule` | `tests/schedule.py` in kscript-libraries |
| A built `schedule.kscript` begins the next round after 75 or 76 once its library has named a task, and `once` remembers a failure. An older library is started again from outside, as before | `src/words.rs`, `src/schedule.rs` | `tests/schedule.rs` |
| `hostRunning(name)` names a scheduler's task, and a run with no steps left logs it | `src/system.rs`, `src/log.rs` | `tests/budgets.rs` |

A task that only waits uses no steps, and the others wait for it. It needs a time limit, which is not decided. A task whose `lease` is shorter than its time to run out of steps can run again in the same `once`, at most 65 times.

The step budget is for a round, not for each task. A number for one task needs a new step primitive, which is not decided.

Narrow tests with `--features host,mcp,fmt,lsp,debug,ide,fast-build` on macOS. The full run is on GitHub.
