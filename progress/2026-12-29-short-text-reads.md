# Short texts are read without checking their UTF-8 again

**Change.** A short text is stored in place, and reading it as `str` checks its UTF-8. `len` and the character count of a `Text`, the `local` and `domain` of an email and the `name` of a handle now use the stored bytes. The Linux x64 production command also inlines a little less (`--inline-threshold=20`). Results are unchanged. Sizes and instruction counts are in [the performance chapter](../docs/performance.md#less-inlining-in-the-linux-x64-production-command).

`cli_bytes` goes from 2,942,368 to 2,927,912, what the budgets job of CI measured for glibc after merging main at `d79d289` ([run](https://github.com/orimovo/kscript-lang/actions/runs/52550385587)). The same run measured 2,877,944 for static musl.

**Checks.** `counts_and_address_parts_of_short_and_long_text` in `src/values/tests.rs`. `values` and `refinement` unit tests, and the `native`, `interpolation` and `language` tests. The budgets job of CI. `tools/check.py`.

**Not measured.** macOS, Windows and Linux ARM64. They have the source change but not the compiler setting.
