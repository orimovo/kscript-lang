# Overlap Windows preparation and check macOS handoffs sooner

Milestone 0, [test run time](../docs/ci-cd.md#test-run-time).
In [main CI](https://github.com/orimovo/kscript-lang/actions/runs/52525226072)
the Windows host producer finished at 50 seconds. Ten consumers began
at 52 to 54 seconds. On ordinary main pushes, prepare the same workers
alongside their producer. Keep cold queue and release workers ordered.
On a main cache miss, early workers may spend extra time waiting.
Compare total runner time and last completion in both cases.

The macOS host upload completed at 12:56:58 UTC, between 20.5 and 28.1
seconds after the workers began polling. A 30-second interval catches this
case before 45 seconds. A cold build can require extra requests. Keep
Linux at 45 seconds and preserve both early probes. The last Mac worker
finished at 203 seconds and the separate verifier at 221 seconds. Retain
the verifier after every worker for exact receipt and history checks.

Run `python3 -B -m unittest discover -s tools -p test_archives.py` and
`actionlint .github/workflows/tests.yml`. All 18 archive tests and lint
passed locally. Check the main and branch matrices on hosted runners.
