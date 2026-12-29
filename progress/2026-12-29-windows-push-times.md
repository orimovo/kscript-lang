# Windows default test timing on main

Milestone 0, [test run time](../docs/ci-cd.md#test-run-time). Ordinary
Windows pushes build individual native probes. Use push costs for both
archive and local fallback workers so one failed transfer cannot change
the partition. Keep the existing estimates for batched runs, other systems
and host tests. No tests, binaries, assertions or workers are removed.

For each of the 16 Windows default logs per run, take nextest PASS records
inside the default shard step through its verified count. Sum milliseconds
per test name across binaries, then take the rounded median across these
four runs for names present in all four. Override only discrepancies of
at least 30 seconds. Replaying partition() on all 64 logs preserved every
(binary, name) count. The heaviest planned worker below sums observed
case seconds plus existing meter and formatter allowances. This is an
estimate of work, not elapsed time.

| Main run | Tests | Previous seconds | Rebalanced seconds |
| --- | ---: | ---: | ---: |
| 52488768892 | 1426 | 507 | 388 |
| 52497281254 | 1426 | 515 | 398 |
| 52500968956 | 1426 | 441 | 380 |
| 52504053902 | 1436 | 534 | 419 |

Run python3 -B -m unittest discover -s tools -p test_host_shards.py.
Nine checks passed including Linux and macOS timing equality. A hosted
Windows push is still needed to measure elapsed time.
