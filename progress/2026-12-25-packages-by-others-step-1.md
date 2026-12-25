# Packages by others, step 1: the line in kscript.json

Parity row 15-135. The rules are in [docs/packages.md](../docs/packages.md#a-package-from-github). Nothing fetches yet.

| Done | Where |
| --- | --- |
| Name, folder, whole line, digest, what such a package may hold | `src/modules/publisher.rs` |
| Line parsed; version and digest checked at load | `src/modules.rs` |
| No relative import, no project library, no project blocks | `src/modules.rs`, `src/modules/blocks.rs` |
| No command from its folder | `src/project_command.rs` |
| Its tests are not the project's; `fmt`, `check --fix` and the editor leave it | `src/modules.rs`, `src/in_place.rs` |

A line without a `path` would have passed for the project's own folder in `project_command.rs`, and its folder would have been formatted and test-discovered. Each of those readers now knows the line.

Checks: `cargo test --features ide,host --bin kscript publisher` and `adds_no_command`; the same without features for `publisher`.

| Open | Step |
| --- | --- |
| `lib remove` names the folder as left and does not delete it; `lib why` and `lib list` show no publisher or commit | 3 |
| `LICENSE` is not under `sha256`; `commit` is checked for form only | 2, 4 |
| A project without `eol=lf` in `.gitattributes` can change the bytes on a Windows checkout, as it can for catalogue packages today | 3 |
| Size on Linux: read it from the CI run of this branch | 1 |
