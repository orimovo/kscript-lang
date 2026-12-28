# Editor and formatter rows of parity cluster K2

27 December, branch `feat/k2-editor` here and in kscript-libraries.

## Changes

| Rows | Change |
| --- | --- |
| 02-108, 02-109, 14-094, 14-095, 14-096, 15-110 | The formatter wraps lines over 100 characters, keeps marked parts and takes `fmt` from kscript.json ([rules](../docs/formatting.md#long-lines)) |
| 03-107, 07-079, 09-117, 14-071 | Drawing warnings and symbols, stylesheet checks, names in migrations, moving a type to its own file |
| 15-178 | `kscript ide install --vsix` |
| 02-110, 07-079, 14-075, 14-082, 14-088, 14-097, 14-148, 14-150 | The VS Code extension, in kscript-libraries |

Why some of this is in the compiler and not a library: the formatter is the compiler's own grammar, the language server's answers need its parser and project files, and a drawing is checked while compiling, where no library code runs.

## Checks

`cargo test --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -- formatter docs_drift lsp manifest lint commands debug`, the unit tests of the same features, `python3 -B tools/check.py`, and in kscript-libraries `tests/ide/check.py --editor`, `tests/ide/grammar.py` and `tests/builds.py`.

Two tests fail here and are not from this change: `every_environment_variable_in_the_source_is_documented_and_the_reverse` (a variable of the warnings gate) and `a_replacement_keeps_permissions_and_leaves_nothing_behind` (this container runs as root).

## Follow-ups

- Nothing was tried in a VS Code host. No Windows or macOS run.
- Moving a type works after a catalogue raise brings kscript/lsp 0.3.2, and only for a type that is not exported.
- The formatter does not split text or comments behind code, and formats again after each round of breaks, so a large file with many long lines is slow.
- Rows 14-047 (calling function values while paused) and 14-077 (Zed) are not built.
- Migration names ignore the order of migrations.
