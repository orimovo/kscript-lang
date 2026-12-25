# Scripts joined with commands (#362) and desktop (#366)

Both sides keep what they added and refused. Where they met:

| Where | Rule now |
| --- | --- |
| Step budgets | Scripts took the limit from a run that a person starts. A job, a line of the shell and an event of a window keep their 50,000,000 steps, or `--steps` |
| Waits of a window | The step count and the count for large values both begin again |
| `--deadline` | No ceiling, and a worker gives each job the whole time |
| Guarded calls and caught mistakes | A mistake that nothing in the call catches is the answer of the call, not a catchable value outside it |
| A built program | Names file and line for a handler that failed, as for a run that stopped |

Defect found by the join: a line of the shell did not run the `check` and `tidy` functions of a type (`KS_TYPE`). `tests/shell.rs` `a_line_runs_the_functions_of_a_type` failed without the repair.

`tests/own_program.rs` `a_handler_has_a_budget_although_a_person_started_the_run` covers a window event without `--steps`.

`kscript schedule` rounds are `kscript run`, so they have no step limit, as on the scripts branch before the join. A task that never ends is not stopped by steps.
