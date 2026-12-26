# `tidy:` and `check:` on a type

`type Phone with [string] { tidy: digits, check: isPhone else "That number is not right" }`. Parity rows 02-061, 02-062, 02-088, 01-058. Rules: [language](../docs/language.md#your-own-tidying-and-check).

Order: `trim` and `lower`, `tidy:`, the length, list and pattern rules, `check:`.

## How they are kept from doing more

| Layer | Where |
| --- | --- |
| The build refuses host calls, `echo`, add-on slots and types that run code in every body a function can reach (`KS_CHECK`) | `src/compiler/checks.rs` |
| They run on a copy of the program that holds only those bodies (VM and `--fast`) | `Program::link_checks`, `src/vm.rs` |
| The host entry refuses every call while one runs, also in `--native` | `system::call` |
| 1,000,000 steps a call, counted against the run; none inside another | `src/refinement.rs`, `src/vm.rs`, `src/native.rs` |
| A throw refuses the value and its text stays inside; a runtime error keeps its own code | `Hook::call`, `runtime::aside` |
| Neither runs while building: no folding, no exported `const`, no settings field | `check_written`, `src/compiler.rs` |

## Checked

| What | Result |
| --- | --- |
| `cargo test --test it -- type_checks:: rule_messages:: diagnostics:: refinements::` with the full features, macOS | pass |
| Host guard unit test (`src/system/tests.rs`) | pass |
| `money.isIban` and `money.isCard` from kscript-libraries `main`, `run` and `--native`, by hand | pass |

Not run here: the other tests, Linux, Windows.
