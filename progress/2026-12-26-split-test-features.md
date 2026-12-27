# Build each test configuration on fewer runners

[The previous full run](https://github.com/orimovo/kscript-lang/actions/runs/52008534229) built the default and host test binaries on each of eight runners per OS. The full run now has four runners per configuration, with the same eight runners in total. Each group still partitions its entire suite. The Linux branch run goes from five mixed jobs to three per configuration. Filtered runs keep one host job.

Use `python3 -B tools/check.py` and `actionlint .github/workflows/{tests,ci,branch}.yml`. Compare test names per suite across all shards, elapsed time through ci-ok, and the sum of job durations. The distribution of expensive tests and runner load can affect the slowest job.
