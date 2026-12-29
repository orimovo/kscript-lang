# Balance the default native tests on current pushes

Milestone 0, [test run time](../docs/ci-cd.md#test-run-time). Full CI uses
16 default workers on each of macOS and Windows. The Mac workers still
wait for their producer. The last worker still runs examples and formatter
tests and the second runs the meter suite. Archive and local fallback use
the same partition. Individual native probes on main stay separate.

For each default shard log, take the nextest PASS records between
`tools/host_shards.py --default` and its verified count. Sum milliseconds
by name across binaries, then round the median for names present in at
least three of the first four runs below. Replace push estimates when the
median differs by at least 7 seconds from `tools/default_times.tsv`
(100 ms for an unknown name). Keep other push estimates from
[macOS](2026-12-29-macos-push-times.md) and
[Windows](2026-12-29-windows-push-times.md). A zero in
`tools/default_push_times.tsv` leaves the base estimate in effect.

Replaying `partition` at 8f116e3b and with this change preserved each
binary and test name with the same multiplicity. Every Windows shard fit
one command. Each estimate sums the recorded test time per shard,
divides by three Mac or four Windows slots, adds the existing meter and
formatter allowances and takes the maximum, rounded to seconds.

| Main run | Mac tests | Mac before / after | Windows tests | Windows before / after |
| --- | ---: | ---: | ---: | ---: |
| 52548529399 | 1,454 | 133 / 89 | 1,437 | 117 / 98 |
| 52551302555 | 1,454 | 118 / 87 | 1,437 | 114 / 94 |
| 52554910324 | 1,455 | 153 / 93 | 1,438 | 114 / 104 |
| 52559647790 | 1,455 | 118 / 91 | 1,438 | 116 / 102 |
| 52562981019 (held out) | 1,455 | 116 / 90 | 1,438 | 116 / 101 |

These estimates exclude setup, teardown and scheduling delays. The three
extra Mac jobs cost setup time. Run 52562981019 peaked at 30 simultaneous
Mac jobs and 52538426619 at 35, counting Intel. Check actual occupancy
and elapsed time on the next hosted push.

On [Windows lint](https://github.com/orimovo/kscript-lang/actions/runs/52562981019/job/162634898761)
the dependency restore spent 25 seconds resolving Rust and found no
cache. It omitted the pinned archive toolchain environment variable.
Hosted Windows lint now installs that compiler with rustfmt and Clippy
before cache lookup, without foreign targets. Formatting and all-target,
all-feature Clippy still run on every full check. Verify cache use on
hosted Windows.

The scheduling and setup regressions failed before the change. All 35
focused checks passed with the following commands, and actionlint passed.

```sh
python3 -B -m unittest discover -s tools -p test_archives.py
python3 -B -m unittest discover -s tools -p test_host_shards.py
actionlint .github/workflows/tests.yml
```
