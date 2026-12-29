# Balance Linux partial Clippy checks

Milestone 0, [CI checks](../docs/ci-cd.md). Keep all eight feature sets
and the signed catalogue check on the existing Linux jobs. The catalogue
test runs first, with its temporary key scoped to its own Cargo subprocess.
Clippy checks the empty feature set afterwards even on a test failure.
Move fmt to lint-tools. Keep the same toolchain and flags.

The two columns compare the longest of lint-fast, lint-tools and signed
in seconds. For the estimate, move the first and third Clippy durations
from lint-fast to signed and lint-tools respectively. This assumes unchanged
cache and execution costs. Only a hosted run can verify the new wall time.

| Run | Measured | Estimated |
| --- | ---: | ---: |
| 52500968956 | 177 | 157 |
| 52504053902 | 158 | 125 |
| 52507753259 | 132 | 143 |
| 52508515520 | 138 | 129 |
| 52509823249 | 190 | 151 |
| 52512357528 | 148 | 119 |
| 52513241062 | 137 | 148 |
| 52515114133 | 183 | 155 |
| 52515134099 | 185 | 156 |

The regression failed before the change. All 17 checks passed with
python3 -B -m unittest discover -s tools -p test_archives.py.
actionlint .github/workflows/tests.yml passed. A Bash replay with a
recording Cargo stub saw the exact eight argument lists, each once.

The [#776 Linux benchmark jobs](https://github.com/orimovo/kscript-lang/actions/runs/52515114133)
took 174 seconds for host and 184 for musl. CI opts into concurrent builds
of production and stats_alloc in separate directories with the original
150-second deadline for each. Both compilations must finish before any
timed workload runs. The ordinary local invocation stays serial.

Run `python3 -B -m unittest discover -s tools -p test_performance.py` to
check both target commands, overlap, failure propagation on each build and
the boundary before sampling. All seven tests passed. The full local check
passed with 426 tests including 37 skips. Compare hosted run times and
contention on both targets. No benchmark budget changed.
