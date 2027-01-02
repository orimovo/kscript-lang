# `check` tells what fails on constants

Two parts of the ruled list in [the language chapter](../docs/language.md#what-check-tells), which holds the state of each rule.

- B1: an operation on constants that surely runs and always fails is an error, with the run-time code. ⚠️ Programs that compiled before can now be refused, so this goes in the release note. Tests that raised errors with `1 / 0` or `[1][4]` now write the value so that it is left to run time. The operations that surely run are listed by one walk of the syntax tree (`src/compiler/sure.rs`), which follows only what it names.
- C1: a `.name` read of a key that a `let` map literal does not have is a warning (`KS_KEY`), with the nearest key.
- The value of each constant is kept once made, so a chain of constants is read in a time that grows with its length, and constants that name each other twice do not double it. A chain of 4,000 typed constants and 60 doubling lists is checked in under a second by a debug build.

Not found: a key read with `["name"]`, or through a variable that holds the name.

Checks: `missing_keys::`, `constants_in_functions::`, `language::`, `lint::`, `lsp::`, `caught_mistakes::`, `error_origins::`.
