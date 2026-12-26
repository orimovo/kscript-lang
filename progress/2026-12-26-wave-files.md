# Files and the terminal

Rows 05-007, 05-014, 05-027, 05-036, 05-037, 05-040, 05-043 and 05-071 of [plans/parity](../plans/parity/terminal-io-net.md). Approval: Robin, 26 December 17:37.

| Change | Owning text | Test |
| --- | --- | --- |
| `terminal.live()` and `console.progress` | kscript-libraries | `tests/asking.rs` |
| `io.info` and `io.list` give `created` | [Changing files](../docs/security.md#changing-files) | `tests/edit_files.rs` |
| `hostLink`: a link below the `--edit` folder, turned in one step | [Links](../docs/security.md#links-below-the-granted-folder) | `tests/edit_files.rs` |
| `--read known:downloads` | [Folders by name](../docs/security.md#folders-by-name) | `tests/edit_files.rs` |
| `--read NAME=DIR` and `NAME:path` | [More than one folder](../docs/security.md#more-than-one-folder) | `tests/edit_files.rs`, `tests/local_service.rs`, `src/files/tests.rs` |
| `hostKey`: one key press | [Asking a person](../docs/security.md#asking-a-person) | `tests/asking.rs` |
| Shell history file and Tab completion | [Shell](../docs/shell.md#earlier-lines-and-names) | `tests/shell.rs` |
| `->extension()` of a text block | [Language](../docs/language.md#strings) | `tests/fence_extension.rs` |

Each needs kscript-libraries `feat/wave-files` for its library call, except folders, the shell and `->extension()`.

⚠️ Needs an independent security read: `hostLink`, named and `known:` folders, `hostKey`, the history file.

| Gap | Detail |
| --- | --- |
| Full path of a granted folder (05-037) | Not built: it would show the account name. Asked in the group's questions |
| Windows | No `io.link`, no drawn shell line. `known:` and `hostKey` were not run there |
| `->extension()` | Known where the block is written only |

Checks, macOS arm64: `cargo test --locked --features host,lsp,mcp,fmt,debug,ide,fast-build` for `--test it` with `edit_files::`, `asking::`, `shell::`, `fence_extension::`, `local_service::`, `test_grants::`, `native`, and `--bin kscript` for `files::`, `disk::`, `lines::`, `system::`, `process::`, `docs::`, `compiler::scoped`. The full suite runs on GitHub.
