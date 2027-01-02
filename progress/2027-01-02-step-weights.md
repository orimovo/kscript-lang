# A step is about the same work

Before this, a step was one instruction, and a built-in method was one instruction whatever it did: 10,000 `contains` over 30,000 numbers took under 100,000 steps and 1.75 s. Work under 1 MiB was free. [The security chapter](../docs/security.md#what-a-step-is) has the weights, which were measured and reviewed.

⚠️ For the release note: a program under a step limit (a request, a job, a test, or `--steps N`) now counts the work of its built-ins, and one that was far over its time can end with `KS_STEP_LIMIT`. `--steps N` sets the limit. Text well above 1 MiB now costs fewer steps to copy or compare than on main, which counted a step for each 16 bytes above the first MiB.

Step budgets of tests that moved, each to about twice what the test now takes:

| Test | Took on main | Takes now | Old budget | New budget |
| --- | ---: | ---: | ---: | ---: |
| `planner.test.kscript`, stays quick joining many machines | 81,969 | 338,671 | 170,000 | 700,000 |
| `samples/scripts/tests/performance/cache.test.kscript` | 196,000 | 798,948 | 392,000 | 1,000,000 |
| `warehouse.test.kscript`, stays quick spreading a spill over a big floor | 1,948,241 | 9,722,656 | 3,800,000 | 19,000,000 |

No default limit was raised, and no sample trips one.

`large_values::work_on_a_large_value_counts_as_steps` compares 8 MB texts 2,000 times, not 1,000: a comparison is now a step for each 512 bytes.

Measured in `kscript-libraries`, on Linux, main and this change:

| Test | Main | This change | Limit |
| --- | ---: | ---: | ---: |
| `kscript/markdown`, `testAPageThatExtrasChangeWithoutAddingStaysInAReply` | 36.5 million | 42.0 million | 50,000,000, the default |
| `kscript/cache`, 500 new keys on a full store of 32 | 145,873 | 214,843 | `tests/cache_cost.py` |
| the same on a full store of 256 | 181,883 | 780,535 | `tests/cache_cost.py`, 500,000 before, 1,000,000 now |

The cache budget is raised in `kscript-libraries`. Its repair of the full scan on a put will bring the count down.

Not done:

- A run that ends out of steps names joining and comparing text, with counts, when that took 10,000,000 of them. One built-in on one large value does not name itself.
- `window`, `split` and the like count their input, not the items they make. A typed list counts its items, not the fields inside them. A regular expression is counted after a match as before. A long map key costs nothing. Typed decoding of requests and forms is as before.
- Work that is not yet settled when a program ends is not added to its count.

Instructions of a release run against main, `tools/pr_profile.py`: `run mixed` +2.00%, `run types` +1.70%, checks unchanged. An earlier head added 12% to `run mixed` by reading each joined text twice.

After review: a list or map converted to a built-in type is two steps an item (it ran over 20 s for 10 million steps, now 1.3 to 3.8 s, `list<float>` the slowest); a negative end of `slice` counts; lists inside lists are counted by items when compared, searched or looked for; windows are counted as made; a hidden value weighs nothing and is refused before anything is counted; and what a built-in may still take is set from what remains each time steps are counted. Near or over 200 ns a step and left so: `"{floats}"` 268, `map->keys()` 261, `->values()` 226, a list of a pattern type 207. In built programs the heavy rows take within 1.2 times what they take interpreted.

A first repair charged every item of such a list, also a list of lists that was already converted, and `kscript/graph`'s `testReadsFullDrawings` ran out of the default. Only an item that is really converted costs two steps; one that is looked at costs as one looked at. `tests/library_examples.py`: 365 tests and examples pass.

The `benchmarks / performance` job prints nanoseconds for a charged step, one loop per weight, and fails nothing by them. Its first run on the CI machine, beside two builds on one Linux machine:

| Work | CI, static | Local, dynamic | Local, static |
| --- | ---: | ---: | ---: |
| text copied, 1 MiB | 510 | 56 | 152 |
| text walked | 54 | 75 | 54 |
| text searched | 4 | 3 | 3 |
| text changed | 136 | 120 | 127 |
| JSON read | 146 | 113 | 99 |
| items looked at | 46 | 45 | 37 |
| items made | 70 | 31 | 89 |
| list converted | 242 | 175 | 294 |

**Known limit (decided 2 January 2027).** A budget spent wholly on copying large text can take about 25 s on a slow machine. The weights stay: they count work, and one row on one machine does not move them. The job now times copies of 64 KiB, 1 MiB three times and 16 MiB, to tell the size from the machine.

A converted list of lists counts one step for 8 inner lists. Counting each would make `kscript/graph`'s `testReadsFullDrawings` exceed the default (19.5 million steps on main, 25.8 million here, 49.7 million at a step for 2 lists); remembering a conversion already done is its own change.

Checks: `step_weights::`, `budgets::`, `large_values::`, `language::`, `methods::`, `regex::`, the converted samples on the VM.
