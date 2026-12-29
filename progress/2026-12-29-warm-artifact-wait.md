# Check for warm test archives earlier

[Main 52507753259](https://github.com/orimovo/kscript-lang/actions/runs/52507753259)
restored all six test archives from Preflight. The macOS host archive was
available about 50 seconds into the run. All ten workers spent about 46
seconds waiting, and the last worker finished 219 seconds into the run.

Opt in to Scurry's extra checks at 10 and 20 seconds for the 30 and 45
second waits. Keep the cold interval, producer and attempt checks, test
selection, platform matrix and full verification jobs. Leave the ARM64
15 second wait alone.

The scheduling regression failed before enabling the option. Check with
`python3 -B -m unittest discover -s tools -p test_archives.py` and
`python3 -B tools/check.py`. Compare the macOS host worker wait times
and matching named test counts on the next main push.
