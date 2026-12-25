# The library tests run in three jobs, and each test is named

`libraries / ecosystem` was stopped at its 15 minute limit on two branches ([51765659909](https://github.com/orimovo/kscript-lang/actions/runs/51765659909), [51766812724](https://github.com/orimovo/kscript-lang/actions/runs/51766812724)). Nothing hung. kscript-libraries 173 added `tests/worker_deaths.py`, which was still running both times.

| On the Linux runner | Seconds |
| --- | ---: |
| The step before libraries 173 | 633 |
| `tests/worker_deaths.py` in the libraries' own run | 538 |
| `tests/worker_deaths.py` in a [run with a 60 minute job limit](https://github.com/orimovo/kscript-lang/actions/runs/51765656908) | 632 |
| Limit of the job | 900 |

In that last run the limit of 600 s for one test stopped only the program that starts the Redis server. The test went on beside the later tests, passed in all three stores 32 s later, and was still reported as a timeout. A stopped test is now ended with all that it started.

- [ecosystem.py](../tools/ecosystem.py) names each test when it starts and again with its time when it ends.
- `--part` runs one of `deaths`, `queues` and `rest`. `rest` takes what the two others do not name, so a new test is never left out. A part that runs nothing fails.
- CI runs the three as separate jobs on Linux.

Two limits are higher, as a stopgap until `worker_deaths.py` is shorter:

| Limit | Was | Is | Why |
| --- | ---: | ---: | --- |
| One test | 600 s | 900 s | It takes up to 632 s |
| The job before a merge | 15 min | 25 min | A test that failed once runs again |

Checks: `python3 -B tools/test_ecosystem.py` (the four new tests failed before the change), `python3 -B tools/check.py`, `actionlint`. The time of each new job is not measured here; the run of the pull request shows it.
