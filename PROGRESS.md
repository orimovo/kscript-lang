# KScript implementation progress

**21 December · plan step 11, bounded executor for `parallel` (experimental, `parallel-exec` feature only; no released build changes).** `kscript run` joins entries on up to four threads; anything it cannot prove equal to the sequential order runs in order ([rules and gaps](plans/plan-runtime.md#1-join-independent-expressions-within-one-scope)). Standalone builds stay sequential. Checked on macOS arm64: `cargo test --locked` with and without `--features parallel-exec`. Four 3,000,000-iteration entries took 0.20 s joined and 0.70 s in order (median of 7, shared loaded machine). Default production CLI size is unchanged.

