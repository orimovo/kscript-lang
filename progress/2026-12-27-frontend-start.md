# Start frontend workers with archive producers

Milestone 0. All six frontend matrices prepare their checkout, required tools, catalogue, path metadata and assigned meter checks while their nextest or Scurry producer builds. Producers remain mandatory. The wait and download use one attempt-specific artifact name. A partial rerun tries that attempt directly. A missing or incompatible build still runs the same local test partitions.

Checked with `python3 -B -m unittest tools.test_archives tools.test_host_shards` (19 passed) and `actionlint .github/workflows/tests.yml .github/workflows/artifact-cleanup.yml`. Verify actual worker start times, runner minutes and the complete test inventory on hosted Linux, macOS and Windows before claiming a speedup.
