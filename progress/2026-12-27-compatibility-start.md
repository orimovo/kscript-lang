# Start compatibility when its Linux host is ready

In [the previous run](https://github.com/orimovo/kscript-lang/actions/runs/52096937854) the Linux developer CLI took 180 seconds and the Windows developer CLI 239 seconds. Compatibility and growth now wait for just the Linux developer build among the package jobs. The build shares its steps with the remaining matrix. Installation, attack tests and the final gate still require both producers.

Moved the accounts and report scripts to the shorter of the two remaining-service jobs. The eight Linux lists still select all 151 commands from libraries d81bf25f once across the jobs. The default job still picks up new scripts. The test recorder, retries, base comparison and libraries revision checks are unchanged.

Verified locally with `actionlint .github/workflows/ci.yml` and `python3 -B tools/check.py` (303 tests, 37 skips). To check the hosted result, dispatch full CI, compare the ecosystem commands including arguments to the previous run, check the package matrix and sum job durations. See the PR for hosted timings.
