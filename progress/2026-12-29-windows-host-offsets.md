# Reserve time for the Windows offline host tests

Milestone 0, [test run time](../docs/ci-cd.md#test-run-time). Each Windows
host worker runs its offline catalogue partition before its weighted
partition. Reserve its median offline wall time in the eight-way planner.
Leave the offline filters, test commands, fallback and JUnit checks intact.

Replayed the Windows host logs from
[52500968956](https://github.com/orimovo/kscript-lang/actions/runs/52500968956),
[52504053902](https://github.com/orimovo/kscript-lang/actions/runs/52504053902)
and [52507753259](https://github.com/orimovo/kscript-lang/actions/runs/52507753259).
For each worker, round the first nextest summary to seconds. For the host
suite after that summary, sum PASS milliseconds by name across binaries.
Take the median of each across the three pushes. Keep a host timing when
the median is at least two seconds and the previous estimate was missing or
differed by more than four seconds. Other entries stay unchanged.

The old planner reproduced every recorded partition. The new one kept
all 3,115, 3,126 and 3,126 host cases respectively, counting by binary and
name. Each shard still fit one Windows command. Dividing recorded PASS
times by four slots and adding each worker's measured offline seconds
gave estimated longest partitions of 117 to 104, 116 to 113 and 124 to
109 seconds. These are replays on the calibration data. Verify actual
elapsed time, including setup, on hosted Windows.

The allocation regression failed before the change. Both focused suites
passed with `python3 -B -m unittest discover -s tools -p test_host_shards.py`
and `python3 -B -m unittest discover -s tools -p test_archives.py`.
