# Overlap the Windows installer lock checks

On [main run 52512357528](https://github.com/orimovo/kscript-lang/actions/runs/52512357528/job/162461099516)
the Windows installer smoke step took 70 seconds. One case ran for 53.496
seconds. The three existing workers now start the two cases that can
wait for a locked directory in the first batch. Each has its own temporary
installation and runs production then development. The home-directory case
still tries both modes in sequence. The eight combinations retain the real
provider, waits and file preservation checks. After every recovery reinstall,
verify the restored CLI and marker and recheck the provider and settings.
Isolating the two cases adds
four initial setup calls, including on serial runs.

Run `python3 -B -m unittest discover -s tools -p 'test_ci_*.py'` for the
case inventory and related CI checks. All 51 passed on macOS. Running only
these eight combinations through `run_isolated` with three workers against
local macOS ARM64 0.18.0 installer fixtures took 10.76 seconds before and
5.53 seconds after in one pair. A repeat with the extra recovery assertions
took 5.71 seconds. This exercises the harness only. Measure
the Windows result with current assets in the hosted job using
`python -B tests/installer/smoke.py --dist dist --workers 3`.
