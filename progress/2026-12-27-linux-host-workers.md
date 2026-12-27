# Linux host workers

The [host trial](https://github.com/orimovo/kscript-lang/actions/runs/52145443641)
matched 3,022 cases on a shared Linux build with local ThinLTO disabled for
the test CLI. Eight workers preparing during compilation took 3m50s and
29.53 runner minutes, including the producer. Eight starting afterwards took
4m05s and 15.25 runner minutes. These timings cover the host trial alone.

The workflow also runs the offline catalogue pass, starter upgrade, lint,
parallel execution and signature checks. The queue run measures the combined
workload. Check each Linux host log for its verified case count. Reproduce
with the full CI workflow on a branch and compare job start and end times.
Run `python3 -B tools/check.py` to exercise the partition and workflow checks.
