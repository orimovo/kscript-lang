# macOS native test scheduling

The unbatched macOS default suite took 174 seconds on worker 8 of push
52512357528. A repeat build in a manual or queue run uses batching and
retains its existing timing data.

For pushes 52500968956, 52504053902 and 52507753259, sum nextest PASS
milliseconds by test name through the first default suite summary per
worker. Use the median across pushes for cases differing by at least ten
seconds from the prior weights. Preserve all 13 workers, offline checks,
flags, JUnit validation and local fallback.

Replay the new partition on the first three runs and then 52512357528,
which was outside the calibration sample. Sum each worker's recorded test
milliseconds divided by three slots and add the existing meter and
formatter allowances. The estimated longest worker changed from 129, 129,
135 and 162 seconds to 119, 119, 116 and 117. All four test inventories
matched. The estimates omit setup and runner noise. Verify elapsed time on
the next hosted main run.

Run `python3 -B -m unittest discover -s tools -p test_host_shards.py`.
