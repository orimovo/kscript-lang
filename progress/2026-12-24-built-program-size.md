# Built programs carry only what they use

Unreleased; `kscript build --native` and the ready-made runtime for `echo` programs. The limit of 1,100,000 bytes for a built program is unchanged. [Sizes and causes](../docs/performance.md#what-a-native-program-leaves-out).

| Before | Now |
| --- | --- |
| [Script arguments](2026-12-24-script-arguments.md) put the parser of every type into every program: `types` had 1,123,216 bytes, over the limit | 886,096 bytes. Main has 1,061,744 |
| One comparison, or one rule, brought every method of every type | Only the operators that the program uses |

No refusal, limit or exit code changed. One message did: generated Rust without parameters ignores case for ASCII letters only when it looks for the option that was meant. All of KScript's options are ASCII, so only signs such as the Kelvin sign for `k` are not found.

| Checks on macOS arm64 | Result |
| --- | --- |
| 11 scripts, built before and after, each with the same known and random words, also with `kscript FILE` | 5,173 runs, no difference in output, message or exit code |
| 18 operators on every pair of 22 and of 14 values, built before and after | 12,240 pairs, no difference |
| Heap calls and bytes of the 11 gated workloads | Equal to main at `729430ce` |
| [`tests/script_arguments.rs`](../tests/script_arguments.rs), [`tests/native_unreachable.rs`](../tests/native_unreachable.rs) | Passed. New: refusals of generated Rust without parameters, and what the generated program leaves out |
| Independent review: 59 scripts and 175 examples of the docs and tests, built before and after as generated Rust and with the ready-made runtime, and run as `kscript FILE` and `kscript run FILE` | Found that a parameter was no longer suggested for its name in capitals of another alphabet, such as `--ИМЯ` for `имя`. Fixed: `a_name_in_another_case_is_found_in_every_language`. Then 76,756 runs, and no difference but the one above |
| The same review: 42 sessions of two web programs, and 43 command lines with and without a grant | Answers and logs are the same, without a thrown message or a hidden value. Only `--exec PATH` before `--` gives a grant |
| `cargo clippy --workspace --all-targets --all-features`, `python3 -B tools/check.py` | Clean |
| Production CLI, x64 musl with `rust-lld` | 2,721,608 on main, 2,713,928 with script arguments, before and after this change. On GitHub 2,718,080 before and 2,722,176 after |

| Not adopted | Why |
| --- | --- |
| Building the maps of a rule with `BTreeMap::from` | 6,816 bytes smaller with one record, 20,736 larger with records of eight sizes |
