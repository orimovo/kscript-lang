# Share verified macOS test downloads

In the [main run](https://github.com/orimovo/kscript-lang/actions/runs/52551302555),
26 catalogue fetches and 28 nextest installs in macOS compiler test jobs
took 719 and 254 runner-seconds respectively. The [failed install](https://github.com/orimovo/kscript-lang/actions/runs/52551302555/job/162594199146)
took 103 seconds. The same steps in the [earlier run](https://github.com/orimovo/kscript-lang/actions/runs/52548529399)
took 37 and 22 runner-seconds. These totals include simultaneous jobs.

A hosted Mac can now reuse raw downloads from a main push. In offline
fixtures, a warm signed catalogue needs one request instead of five and a
warm nextest archive needs zero instead of one. Across the observed 26 and
28 calls that would avoid 132 of 158 release requests on complete hits,
before cache transfers and retries. Check the first hosted save, the next
restore and overall elapsed time after merge. All test partitions remain.

Reproduce the 40 targeted checks with
`cd tools && python3 -B -m unittest test_archives test_catalogue test_nextest`.
Run `actionlint .github/workflows/tests.yml` from the repository root.

The targeted checks and Actionlint passed. The sandbox blocked local
fixtures on the first full run. With loopback available,
`python3 -B tools/check.py` passed with 440 tests discovered and 37
skipped. The optional reference executable was not supplied.
