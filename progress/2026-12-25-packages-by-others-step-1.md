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

Size on Linux x64, CI run 51767734739: the production command went from 2,617,936 to 2,621,616 bytes, 3,680 more. The limit stays at 3,000,000.

Checks: `cargo test --features ide,host --bin kscript publisher` and `adds_no_command`; the same without features for `publisher`.

Security review (Edda, same day):

| Found | Now |
| --- | --- |
| After `lib remove` the folder stayed without its line. Its examples ran with `kscript test`, and `kscript fmt` took it for the project's | The locked files go with the line. `src/lib_change.rs`, `src/install.rs` |
| Nothing tested that `kscript help` leaves its commands out | `tests/publishers.rs`, seen failing without the guard |

With each guard switched off once, its own test failed. By hand, with a debug build: run, `--locked`, `build`, `test`, `fmt`, CRLF, imports in another case, a nested `kscript/html`, and control characters in the manifest and source.

| Open | Step |
| --- | --- |
| `lib why` and `lib list` show no publisher or commit | 3 |
| `LICENSE` is not under `sha256`; `commit` is checked for form only | 2, 4 |
| A project without `eol=lf` in `.gitattributes` can change the bytes on a Windows checkout, as it can for catalogue packages today | 3 |
