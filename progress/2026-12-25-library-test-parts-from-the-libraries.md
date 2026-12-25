# The libraries name the parts of their tests

[kscript-libraries 176](https://github.com/orimovo/kscript-libraries/pull/176) runs the parts of `tests/worker_deaths.py` side by side, and [177](https://github.com/orimovo/kscript-libraries/pull/177) gives `tools/test_list.sh` the one list of the parts `deaths`, `queues` and `rest`. So this side changes:

- [ecosystem.py](../tools/ecosystem.py) has no list of its own. It passes `--part` to the services list as `KSCRIPT_TEST_PART`.
- The packages list is a job of its own, `packages`. macOS and Windows run only that one, as before.
- A run ends with the ten slowest tests, and a test above 120 s is a warning.
- The limits are back: 600 s for one test and 15 minutes for the job before a merge.

This needs 177 on the main of kscript-libraries. Without it every part runs the whole services list, and the jobs stop at their limit.

Checks: `python3 -B tools/test_ecosystem.py` (20 tests), `actionlint`, `python3 -B tools/check.py`, and the runner with the real `test_list.sh` on made-up tests: each part ran only its own, and a failure was reported once. The times of the jobs are not measured here.
