# The library tests run in three jobs, and each test is named

`libraries / ecosystem` was stopped at its 15 minute limit on two branches ([51765659909](https://github.com/orimovo/kscript-lang/actions/runs/51765659909), [51766812724](https://github.com/orimovo/kscript-lang/actions/runs/51766812724)). Nothing hung. kscript-libraries 173 added `tests/worker_deaths.py`, which was still running both times.

| On the Linux runner | Seconds |
| --- | ---: |
| The step before libraries 173 | 633 |
| `tests/worker_deaths.py`, from the libraries' own run | 538 |
| Limit of the job | 900 |

- [ecosystem.py](../tools/ecosystem.py) names each test when it starts and again with its time when it ends.
- `--part` runs one of `deaths`, `queues` and `rest`. `rest` takes what the two others do not name, so a new test is never left out. A part that runs nothing fails.
- CI runs the three as separate jobs on Linux.

Two limits are higher, as a stopgap until `worker_deaths.py` is shorter:

| Limit | Was | Is | Why |
| --- | ---: | ---: | --- |
| One test | 600 s | 900 s | 538 s is too close |
| The job before a merge | 15 min | 20 min | A test that failed once runs again |

Checks: `python3 -B tools/test_ecosystem.py` (the three new tests failed before the change), `python3 -B tools/check.py`, `actionlint`. The time of each new job is not measured here; the run of the pull request shows it.
