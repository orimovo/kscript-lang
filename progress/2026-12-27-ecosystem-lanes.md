# Full CI library compatibility

The [previous queue run](https://github.com/orimovo/kscript-lang/actions/runs/52038698771) spent 12m12s on the longest ecosystem job. The Linux jobs split each library list between two isolated runners. A new script runs in the default lane. Each lane also runs its own base comparison if needed. The standalone workflow builds the Linux developer tools once, alongside the service, and jobs keep the producing attempt on retries.

Run `python3 -B tools/test_ecosystem.py` for selection, empty lanes, failed checks, retries and base comparisons. All 33 passed locally. Run `actionlint .github/workflows/compatibility.yml` and `python3 -B tools/check.py`. For the hosted comparison, dispatch `ci.yml` on this branch and compare the union of checks in the eight Linux reports with the four original lists on the same libraries revision. Sum actual job durations separately from elapsed time. The nightly platform matrix needs its own run.
