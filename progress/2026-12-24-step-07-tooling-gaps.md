# Plan step 07: the remaining editor gaps

Unreleased; editor and completion only, no language change. Follows the "Left" list of the 21 December entry in [earlier progress](../PROGRESS.md).

| Surface | Now |
| --- | --- |
| Hover | `struct`, `json`, `strict`, `error`, `private`, `set` and `can` say what they do |
| Hover, definition, rename | The error after `throw` and `catch`, and the struct after `json … for` |
| Hover | `catch Name as e` shows the error it binds |
| Hover, completion detail | Fields of a `parallel` result show their types |
| Completion | `throw Name` offers its unused fields, in both forms |
| Outline, workspace search | A struct is listed once |
| TextMate grammar | [kscript-libraries#141](https://github.com/orimovo/kscript-libraries/pull/141) |

Completion inside a typed route literal already works in the editor ([step 17](../docs/language.md#typed-route-literals)). `kscript complete` still offers nothing there.

Gaps: hovering a field of a nested `parallel` result from its completion list shows `…`; `e.field` after `catch Name as e` has no hover.

Size, aarch64 macOS release CLI built locally: 2,460,272 to 2,460,288 bytes (+16). x64 musl is left to CI. The cap stays 3,000,000.

Checks: `cargo test --locked --features host,lsp,mcp,fmt,debug,ide,fast-build --bins --tests`, `python3 -B tools/check.py`. `cargo clippy --all-features --all-targets` fails on macOS in `tests/stylesheets.rs` (unused code), which this change does not touch. Not run on Linux or Windows.
