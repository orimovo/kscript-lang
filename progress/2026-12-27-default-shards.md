# Balance nextest default tests by platform

[Full run 52155928296](https://github.com/orimovo/kscript-lang/actions/runs/52155928296)
took 113–149 s for Linux default nextest partitions, 102–163 s on macOS and
102–190 s on Windows, excluding setup and extra test suites. These are the
first nextest summaries of the 20 frontend-default jobs.

For each platform, sum the first run's PASS lines in milliseconds by name.
Store a row in [default_times.tsv](../tools/default_times.tsv) when any
platform takes at least two seconds. The inventory always comes from the
candidate. Missing timings use the same estimate as new host tests.
The last shard reserves time for the examples and formatter build.

Replaying these logs through the planner covered exactly 1,357 Linux,
1,355 macOS and 1,342 Windows binary/name pairs, with no duplicates.
Each Windows batch fit the command line limit. A small local Cargo project
using one archive worker and one local worker ran three active cases and
left one ignored. Run `python3 -B -m unittest discover -s tools -p test_host_shards.py`
to check partitioning, command size and JUnit validation. Full hosted
elapsed time and runner minutes still need measurement.
