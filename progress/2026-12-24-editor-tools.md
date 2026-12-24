# Every mistake at once, projects in the editor, and formatting in place

Rows 14-056, 14-057, 14-058, 14-091, 14-092 and 14-093 of [the old KScript table](../plans/parity/devtools.md), first half of the editor tools. The debugger rows follow.

| Row | Now | Test |
| --- | --- | --- |
| 14-058 | Every command that compiles and the editor [list every mistake](../docs/formatting.md#find-mistakes) | [mistakes.rs](../tests/mistakes.rs) |
| 14-056 | A trusted window is read by itself, and each file shows its own mistakes | [projects.rs](../tests/lsp/protocol/projects.rs) |
| 14-057 | New, renamed, deleted and changed files are followed without a restart | `files_that_come_and_go_are_followed` |
| 14-091 | One blank line stays, none at the edge of a file or a block | `one_blank_line_parts_two_things_and_none_opens_or_closes_a_block` |
| 14-092, 14-093 | `kscript fmt [PATH ...]` writes in place, `--check` fails CI | [formatter.rs](../tests/formatter.rs) |

## Behaviour changes

| Before | Now |
| --- | --- |
| `kscript fmt FILE` printed the file | It writes the file. `--stdout` prints it |
| `kscript fmt` needed `--env dev` | It works without `--env`. Only `--env prod` is refused |
| `kscript check` told one mistake in full on a terminal | Several are a list with a count. One alone looks as before |
| JSON `diagnostics` held one mistake | The same one first, then the others. `more` counts what the limit cut |
| The extension read closed files only after **Select Project for Navigation** | It reads the folders of a trusted window. `kscript.project.auto` turns that off |
| An import of a closed file without a folder hid every problem | It is one information line, and the rest is checked |

An older extension still formats: `kscript fmt FILE --env dev --json` keeps `result.formatted`, and it gives a copy of the buffer.

## Decisions

| Question | Chosen | Why |
| --- | --- | --- |
| Collect inside the compiler, or compile again without the failed statement | Compile again ([rules](../docs/compiler.md#how-every-mistake-is-found)) | A correct program takes the same path as before |
| When it is not clear whether a mistake follows from another | Say nothing | A false mistake costs more than a late one |
| A library file with mistakes when checked alone | Take a program that uses it | A route name or a slot is only right there |
| A chosen folder that is closed | Open files only, not the other folders | A choice never widens |
| A server that refuses the folders | Check the open files, and say so in the log | The editor keeps working with an older command |

## Measured

| What | Result |
| --- | --- |
| Production command, `x86_64-unknown-linux-musl` | 2,880,008 bytes, from 2,839,368 on `31582ea1`: 40,640 more, 119,992 below the limit |
| Every `.kscript` file of both repositories and a program for each library, main against the branch | 205 compile to the same program. 274 fail, all with the same first mistake and exit code |
| One random edit each in 7,000 copies of 79 programs | FUZZ |
| `kscript fmt` over all 419 files, on a copy | 264 changed, 98 were tidy, 57 refused: old C# samples and templates. A second run changed none |
| The same files compiled before and after | The same program, spans aside. One differs: the host trusts the file adapter by its digest, so a formatted copy of `kscript/io` is not that adapter |

```sh
cargo test --locked --features ide,host --test it -- mistakes:: lsp:: formatter::
```

## Limits

- A file with syntax mistakes lists no type mistakes until they are corrected.
- After a bracket or a text that stays open, the rest of a file is not read.
- An editor without file watching sees a change on disk when a file is opened or saved.
- The extension change is on the branch `feat/editor-tools` of kscript-libraries and needs a new catalogue.
- Owed: the independent security review ([scratch pad](../SCRATCHPAD.md#editor-1--folders-of-a-trusted-window-and-formatting-in-place--review-owed)), a run in a real VS Code window, and Windows.
