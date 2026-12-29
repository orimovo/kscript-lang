# Weight Linux default workers for individual native builds

Milestone 0, [test run time](../docs/ci-cd.md#test-run-time).
Keep eleven Linux workers, every test and all measurement thresholds.
Ordinary pushes use the Linux column in tools/default_push_times.tsv.
A zero preserves the usual estimate. Batched runs still use the base
table. Archive and local fallback paths choose by the same push event.

For each Linux default worker, take the nextest PASS lines from
tools/host_shards.py --default through its verified count. Sum milliseconds
by test name across binaries. Use the rounded median of the first five
runs below when at least three samples exist and the estimate differs from
tools/default_times.tsv by at least 7000 ms (100 ms for a new case).
Sixteen names met this rule.

Replay tools/host_shards.py partition with the base and updated weights
over each recorded inventory. Check the multiset of binary and name
pairs, divide each worker's recorded total seconds by four, then add two
seconds for the meter on worker two and 19 for the last worker.
All six inventories matched. These estimates exclude queue and setup.

| Main run | Cases | Longest before | Longest after |
| --- | ---: | ---: | ---: |
| 52548529399 | 1457 | 148s | 110s |
| 52551302555 | 1457 | 113s | 103s |
| 52554910324 | 1458 | 134s | 105s |
| 52559647790 | 1458 | 127s | 102s |
| 52562981019 | 1458 | 115s | 101s |
| 52569026156 (held out) | 1458 | 132s | 98s |

The new checks failed on the old schedule. All 14 passed with
`cd tools && python3 -B -m unittest test_host_shards`.
Hosted timing remains unverified.
