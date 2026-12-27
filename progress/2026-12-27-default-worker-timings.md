# Default frontend worker timing refresh

Milestone 0. Full CI now uses 8 Linux, 10 macOS and 12 Windows default workers. The branch counts, host suites, meter, examples, formatter and archive fallback are unchanged. A stale time changes placement only. JUnit must still match every worker's exact inventory.

For runs 52157509268, 52159805483 and 52163113557, read the first nextest summary of every successful frontend-default job. Sum PASS milliseconds across binaries sharing a name on each platform per run. Average the three measurements and keep names averaging at least two seconds on any platform. Reserve the median additional job overhead for worker two and the final worker, including Cargo cache restores, in equivalent test slots.

Replaying the latest run through the planner assigned all 1,357 Linux, 1,355 macOS and 1,342 Windows cases exactly once. Local checks passed with `actionlint .github/workflows/tests.yml` and `cd tools && python3 -B -m unittest test_archives test_host_shards` (18 tests). The ten extra jobs can increase runner time and queue pressure. Check actual hosted start delays and completion times before assessing the three-minute goal.
