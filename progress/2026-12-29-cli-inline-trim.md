# Less inlining of unmarked functions in the production command

**Change.** The Linux x64 production command, the CI build that rehearses it and the performance job now pass `-Cllvm-args=--inline-threshold=25` with the hint threshold. No source changes. Sizes, speed and the rejected settings are in [the performance chapter](../docs/performance.md#less-inlining-in-the-linux-x64-production-command).

`cli_bytes` goes from 2,988,000 to 2,942,368, what the budgets job of CI measured for glibc ([run](https://github.com/orimovo/kscript-lang/actions/runs/52535621707)). The same run measured 2,892,408 for static musl.

**Checks.** `tools/performance.py` in that job, on glibc and static musl. `tools/check.py`.

**Not measured.** Developer and test builds, macOS, Windows and Linux ARM64 do not take the setting. Request throughput: the production command has no `serve`.
