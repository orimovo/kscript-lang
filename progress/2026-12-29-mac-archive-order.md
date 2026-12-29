# Let the Mac default archive start before its workers

Milestone 0, [test run time](../docs/ci-cd.md#test-run-time).
In [main CI](https://github.com/orimovo/kscript-lang/actions/runs/52559647790)
all 24 Preflight lookups succeeded, but the
[default Mac archive](https://github.com/orimovo/kscript-lang/actions/runs/52559647790/job/162623304199)
waited 100 seconds for a runner. Its own work took 24 seconds. Thirteen
workers already held Macs and polled for the file.

Run that same matrix once, after the default archive job. Keep all 13 shards,
including archive-free runs, and the separate 10-worker host pool with its
Linux receipt verifier. On an idle fleet the default workers lose a little
setup overlap. Compare the producer queue time and the last worker finish
on the next full push. No change to the test selection or release workflows.

The archive scheduling regression failed before the fix. Reproduce with
`cd tools && python3 -B -m unittest test_archives`.

All 65 focused archive, platform and profile tests passed. The Python
project check ran 440 tests with 37 skips. Actionlint passed.
