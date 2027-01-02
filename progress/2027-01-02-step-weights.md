# A step is about the same work

Before this, a step was one instruction, and a built-in method was one instruction whatever it did: 10,000 `contains` over 30,000 numbers took under 100,000 steps and 1.75 s. Work under 1 MiB was free. The weights are Maren's, accepted by Fable; [the security chapter](../docs/security.md#what-a-step-is) has them.

⚠️ For the release note: a program under a step limit (a request, a job, a test, or `--steps N`) now counts the work of its built-ins, and one that was far over its time can end with `KS_STEP_LIMIT`. `--steps N` sets the limit.

Step budgets of tests that moved, each to about twice what the test now takes:

| Test | Took on main | Takes now | Old budget | New budget |
| --- | ---: | ---: | ---: | ---: |
| `planner.test.kscript`, stays quick joining many machines | 81,969 | 174,316 | 170,000 | 350,000 |
| `warehouse.test.kscript`, stays quick spreading a spill over a big floor | 1,948,241 | 9,500,000 | 3,800,000 | 19,000,000 |

No default limit was raised, and no sample trips one.

Not done:

- `KS_STEP_LIMIT` from one large value does not yet name the operation and its size (Fable's first condition), with no size where the value is hidden (Maren's).
- `window`, `split` and the like count their input, not the items they make. A typed list counts its items, not the fields inside them. A regular expression is counted after a match as before. A long map key costs nothing. Typed decoding of requests and forms is as before.
- Work that is not yet settled when a program ends is not added to its count.

Checks: `step_weights::`, `budgets::`, `large_values::`, `language::`, `methods::`, `regex::`, the converted samples on the VM.
