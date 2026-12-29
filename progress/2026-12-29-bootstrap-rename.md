# Rename in a project with a bootstrap block

- Rename was refused in every project whose main file has `bootstrap { … }`. The check before a rename parsed each file again, which drops the files the block lists. It now loads the program again over the text that is held, and refuses when that names a file the held program did not. Test: `lsp::protocol::a_bootstrap_project_renames_across_its_listed_files`.
- The `KS_IMPORT` reports on opening such a project, noted with it, no longer happen with `kscript make app --fullstack` and catalogue `catalog/1299.2`.
- `--locked` out of last place was already accepted by `run`, `serve`, `build` and `deploy`. `kscript help serve` no longer asks for it last, and `cli::serve_checks_locks_and_grants_before_listening` holds the reported line.

Not checked: completion in such a project, Windows and macOS.

## ECHO-1 closed

`echo::a_service_goes_on_when_nobody_reads_its_log` was a real wait, not load. Both failing runs (Branch tests 51617092001 and 51605384846) ran code without the repair of the start lines in [server waits](2026-12-24-server-waits.md), which names this test. With the repair it passed 72 runs, six at a time, on a four-core Linux machine.

## LANE-1 closed

The queue was right and the test was not: a worker killed after it counted its job holds that job until its lease ends, and the run that failed did not wait for it. `tests/queue_insight.py` on kscript-libraries main now ends the leases and lets one more worker remove such a job. With that pass taken out again, a `ks-lane-imports` row of this kind came back. No change to kscript-libraries.
