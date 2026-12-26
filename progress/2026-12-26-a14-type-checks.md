# `check:` on a type

`type Iban with [string] { check: money.isIban else "That IBAN is not right" }`. Parity rows 02-061, 02-062 (done), 02-088, 01-058 (no own tidying step yet). Rules: [language](../docs/language.md#your-own-check).

## How a check is kept from doing more

| Layer | Where |
| --- | --- |
| The build refuses host calls, `echo`, add-on slots and nested checks in every body the check can reach (`KS_CHECK`) | `src/compiler/checks.rs` |
| Checks run on a copy of the program that holds only those bodies (VM and `--fast`) | `Program::link_checks`, `src/vm.rs` |
| The host entry refuses every call while a check runs, also in `--native` | `system::call` |
| 1,000,000 steps a value, counted against the run; no check inside a check | `src/refinement.rs`, `src/vm.rs`, `src/native.rs` |
| A throw refuses the value and its text stays inside | `Check::passes`, `runtime::aside` |
| No check runs while building: no folding, no exported `const`, no settings field | `check_written`, `src/compiler.rs` |

## Checked

| What | Result |
| --- | --- |
| `cargo test --test it -- type_checks:: rule_messages:: diagnostics::` with the full features, macOS | pass |
| Host guard unit test (`src/system/tests.rs`) | pass |
| `money.isIban` and `money.isCard` from kscript-libraries `main`, `run` and `--native`, by hand | pass |
| `cargo clippy --all-targets` with the full features | clean |

Not run here: the other tests, Linux, Windows.
