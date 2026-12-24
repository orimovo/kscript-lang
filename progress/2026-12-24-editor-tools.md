# Every mistake at once, projects in the editor, formatting in place, and the debugger

Rows 14-056, 14-057, 14-058, 14-091, 14-092 and 14-093 of [the old KScript table](../plans/parity/devtools.md), first half of the editor tools. [The debugger](#the-debugger) is the second.

| Row | Now | Test |
| --- | --- | --- |
| 14-058 | Every command of the developer build that compiles, and the editor, [list every mistake](../docs/formatting.md#find-mistakes) | [mistakes.rs](../tests/mistakes.rs) |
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
| A lock to review, and mistakes in the source | Both, the lock first and in full | It used to hide them in the command, and not in the editor |
| Collect inside the compiler, or compile again without the failed statement | Compile again ([rules](../docs/compiler.md#how-every-mistake-is-found)) | A correct program takes the same path as before |
| When it is not clear whether a mistake follows from another | Say nothing | A false mistake costs more than a late one |
| A library file with mistakes when checked alone | Take a program that uses it | A route name or a slot is only right there |
| A chosen folder that is closed | Open files only, not the other folders | A choice never widens |
| A server that refuses the folders | Check the open files, and say so in the log | The editor keeps working with an older command |

## Measured

| What | Result |
| --- | --- |
| Production command, `x86_64-unknown-linux-musl`, both halves | 2,841,800 bytes, from 2,840,392 on `45845f40`: 1,408 more, 158,200 below the limit. It was 41,088 more until the search for every mistake left this build |
| Every `.kscript` file of both repositories and a program for each library, main against the branch | 205 compile to the same program. 274 fail, all with the same first mistake and exit code |
| One random edit each in 7,000 copies of the programs of both repositories | 2,697 still compile. 4,053 list one mistake. 250 list more, all where the edit broke another place, such as each use of a renamed function. No mistake at the edit itself brought a second one |
| The editor against `kscript check`, 800 broken copies with one to three edits | The same code, file and line each time. The editor shows a mistake without a place on an import or the first line |
| `kscript fmt` over all 419 files, on a copy | 264 changed, 98 were tidy, 57 refused: old C# samples and templates. A second run changed none |
| The same files compiled before and after | The same program, spans aside. One differs: the host trusts the file adapter by its digest, so a formatted copy of `kscript/io` is not that adapter |

```sh
cargo test --locked --features ide,host --test it -- mistakes:: lsp:: formatter::
```

## Limits

- The small production command tells the first mistake only. The Linux build of the release check has 2,520 bytes left on main, and the search takes about 40,000.
- A file with syntax mistakes lists no type mistakes until they are corrected.
- After a bracket or a text that stays open, the rest of a file is not read.
- An editor without file watching sees a change on disk when a file is opened or saved.
- The extension change is on the branch `feat/editor-tools` of kscript-libraries and needs a new catalogue.
- Owed: the independent security review ([scratch pad](../SCRATCHPAD.md#editor-1--folders-of-a-trusted-window-and-formatting-in-place--review-owed)), a run in a real VS Code window, and Windows.

## The debugger

Rows 14-043 to 14-051. [How to use it](../docs/debugging.md), [what guards it](../docs/security.md#rights-while-debugging). Every test speaks the debug protocol to the real command, in [debug.rs](../tests/debug.rs).

| Row | Now | Test |
| --- | --- | --- |
| 14-043 | Rights on the command line of `kscript debug`. Files, a service program and web requests | `protocol::host`, eight tests |
| 14-044 | Conditions and hit counts | `conditions_and_hit_counts_choose_when_to_stop`, `a_condition_that_cannot_be_asked_says_why` |
| 14-045 | Log messages | `log_points_write_and_never_stop`, `log_points_end_after_a_megabyte` |
| 14-046 | A breakpoint moves to the next statement | `a_breakpoint_on_an_empty_line_moves_to_the_next_statement` |
| 14-047 | Hover, watch and console | `a_paused_program_answers_what_a_person_asks`, `nothing_that_acts_is_worked_out_while_paused`, `a_hidden_value_stays_hidden_everywhere` |
| 14-048 | Pause at an error, thrown or of the language | `thrown_errors_pause_where_they_are_thrown`, `a_failure_of_the_language_pauses_with_its_help` |
| 14-049 | Pause, and new breakpoints, while it runs | `a_running_script_pauses_and_takes_new_breakpoints`, `a_program_that_waits_for_a_request_still_hears_the_editor` |
| 14-050 | Locals and Globals | `locals_and_globals_are_apart` |
| 14-051 | `args`, `cwd`, `env`, `environment`, `stopOnEntry`, `locked`, `grants` | `a_launch_names_only_what_the_adapter_was_given`, `variables_of_a_launch_need_the_right_to_be_read`, `tests/ide/check.js` in kscript-libraries |

| Before | Now |
| --- | --- |
| A program with a host operation was refused (`KS_DEBUG_HOST`) | It starts, and pauses at a call without a right (`KS_GRANT`) |
| Output came when the program stopped, at most 1 MiB | It comes as it is printed, without a limit |
| A breakpoint on a line without a statement was refused | It moves. Only after the last statement is it refused |
| `launch` ignored `cwd`, `env` and rights | A right, or a `cwd` that differs, is refused |
| The extension debugged the open file only | Any script of the project |
| The extension started in the workspace folder | In the folder of the nearest `kscript.json` |
| `${env:NAME}` in a launch configuration was filled in | Refused, with `--read-env` as the way |

| Question | Chosen | Why |
| --- | --- | --- |
| Interpret a question, or compile it | Compile the program again with one more body | One set of rules for names, types and hidden values |
| A value that may be null, in a condition | Checked as declared, then as if it were there. When it runs, its real value decides | `limit > 2` works on an `int?` that has a value |
| `environment: ci` | Refused | The debugger never runs in CI |
| A listener for a program without pages | Refused at launch | It would start a program that nobody can reach |

The first full run of the branch failed. Its causes, and what was done:

| Job | Cause | Now |
| --- | --- | --- |
| performance | 3,038,592 bytes in the production build of the runner | The search for every mistake is in the developer build only |
| The three packages | `tools/dist.py` expected `kscript-fmt FILE` to print | It asks with `--stdout` |
| Library tests | A test of the extension on main formats its own file | Merge the branch of kscript-libraries first. Its extension check passes with the compiler of main and of this branch |

Owed: the [security review](../SCRATCHPAD.md#editor-2--rights-and-questions-of-the-debugger--review-owed), the library tests with this branch, Windows, Linux, a real VS Code window, and a new catalogue with the extension.
