# Frontend scheduling

Milestone 0, [test run time](../docs/ci-cd.md#test-run-time). Keep all test
names and all four inventories. GitHub-hosted archive, frontend and Scurry
workers install the repository's pinned Rust version with its minimal
profile and the Linux musl target on Linux. Lint jobs still install Clippy
and rustfmt. The Windows layout step in job 161717048009 spent 16 seconds
including an automatic seven-component Rust installation.

Replayed the PASS records from [52284308063](https://github.com/orimovo/kscript-lang/actions/runs/52284308063),
[52289876533](https://github.com/orimovo/kscript-lang/actions/runs/52289876533)
and [52291810627](https://github.com/orimovo/kscript-lang/actions/runs/52291810627).
For each invocation of tools/host_shards.py, sum milliseconds per name
through its first nextest summary. Average across these three runs. For
cases averaging at least two seconds on any platform, refresh the whole
row when missing or off by over four seconds on any platform.

Each replay preserved the 1,407 Linux, 1,404 macOS and 1,389 Windows default
cases and 2,997 Windows host cases, comparing binary and name with repeats.
In the last run, the estimated longest default shards went from 136 to 119,
154 to 124 and 136 to 116 seconds respectively, and Windows host from 102
to 96. These estimates divide recorded times by the platform slot count
and add the existing meter and formatter reservations. Hosted timing,
including toolchain setup and actual test contention, remains unverified.

Run `python3 -B -m unittest discover -s tools -p 'test_host_shards.py'`
and `python3 -B -m unittest discover -s tools -p 'test_archives.py'`.
All 21 tests passed locally, including the shell fixture for CRLF checkouts
and each hosted OS. Workflow lint passed.

`python3 -B tools/check.py` ran 381 checks with 36 skips and no failures.
