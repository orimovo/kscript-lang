**28 December · Catalogue compatibility scheduling.** Sunday and default manual
runs build six nextest archives. Scurry schedules 12 default and 8 host workers
per OS. Native programs still use rustc -O. Verified JUnit timings seed the
next run. Manual `catalogue_only` selects the usual weeknight scope.
Linux integration runs all three targets together in a separate job. Windows
and macOS each share one same-run host across their four package lanes.

Checks: `actionlint .github/workflows/compatibility.yml` and
`python3 -B -m unittest discover -s tools -p test_optimised_native.py`.
A local two-test nextest archive passed discovery, scheduling, two worker
runs and verification. Replaying the 13,608 test IDs and durations from
[attempt 1](https://github.com/orimovo/kscript-lang/actions/runs/52326998624/attempts/1)
through Scurry produced each ID exactly once with both cold and warm plans.
This checks scheduling only. Dispatch Catalogue compatibility with defaults
to measure hosted execution and compare the six verified inventories.
