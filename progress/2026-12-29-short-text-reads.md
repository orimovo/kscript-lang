# Short texts are read without checking their UTF-8 again

**Change.** A short text is stored in place, and reading it as `str` checks its UTF-8. `len` and the character count of a `Text`, the `local` and `domain` of an email and the `name` of a handle now use the stored bytes. The Linux x64 production command also inlines a little less (`--inline-threshold=20`). Results are unchanged. Sizes and instruction counts are in [the performance chapter](../docs/performance.md#less-inlining-in-the-linux-x64-production-command).

**Checks.** `counts_and_address_parts_of_short_and_long_text` in `src/values/tests.rs`. `values` and `refinement` unit tests, and the `native`, `interpolation` and `language` tests. The budgets job of CI. `tools/check.py`.

**Not measured.** macOS, Windows and Linux ARM64. They have the source change but not the compiler setting.
