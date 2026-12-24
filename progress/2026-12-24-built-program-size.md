# Built programs carry only what they use

Unreleased; `kscript build --native` and the ready-made runtime for `echo` programs. The limit of 1,100,000 bytes for a built program is unchanged. [Sizes and causes](../docs/performance.md#what-a-native-program-leaves-out).

| Before | Now |
| --- | --- |
| [Script arguments](2026-12-24-script-arguments.md) put the parser of every type into every program: `types` had 1,123,216 bytes, over the limit | 886,096 bytes. Main has 1,061,744 |
| One comparison, or one rule, brought every method of every type | Only the operators that the program uses |

No refusal, message, limit or exit code changed.

| Checks on macOS arm64 | Result |
| --- | --- |
| 11 scripts, built before and after, each with the same known and random words, also with `kscript FILE` | 5,173 runs, no difference in output, message or exit code |
| 18 operators on every pair of 22 and of 14 values, built before and after | 12,240 pairs, no difference |
| Heap calls and bytes of the 11 gated workloads | Equal to main at `729430ce` |
| [`tests/script_arguments.rs`](../tests/script_arguments.rs), [`tests/native_unreachable.rs`](../tests/native_unreachable.rs) | Passed. New: refusals of generated Rust without parameters, and what the generated program leaves out |
| `cargo clippy --workspace --all-targets --all-features`, `python3 -B tools/check.py` | Clean |
| Production CLI, x64 musl with `rust-lld` | 2,721,608 on main, 2,713,928 with script arguments, before and after this change. On GitHub 2,718,080 before and 2,722,176 after |

| Not adopted | Why |
| --- | --- |
| Building the maps of a rule with `BTreeMap::from` | 6,816 bytes smaller with one record, 20,736 larger with records of eight sizes |
