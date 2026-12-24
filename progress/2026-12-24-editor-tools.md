# Every mistake at once, projects in the editor, formatting in place, and the debugger

Rows 14-056, 14-057, 14-058, 14-091, 14-092 and 14-093 of [the old KScript table](../plans/parity/devtools.md), first half of the editor tools. [The debugger](#the-debugger) is the second.

| Row | Now | Test |
| --- | --- | --- |
| 14-058 | Every command that compiles, the production one included, and the editor [list every mistake](../docs/formatting.md#find-mistakes) | [mistakes.rs](../tests/mistakes.rs) |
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
| Production command, `x86_64-unknown-linux-musl` | 2,711,680 bytes, from 2,624,224 without this branch: [87,456 more](../docs/performance.md#production-cli-size-changes), 288,320 below the limit |
| Every `.kscript` file of both repositories and a program for each library, main against the branch | 205 compile to the same program. 274 fail, all with the same first mistake and exit code |
| One random edit each in 7,000 copies of the programs of both repositories | 2,697 still compile. 4,053 list one mistake. 250 list more, all where the edit broke another place, such as each use of a renamed function. No mistake at the edit itself brought a second one |
| The editor against `kscript check`, 800 broken copies with one to three edits | The same code, file and line each time. The editor shows a mistake without a place on an import or the first line |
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
- Owed: a run in a real VS Code window, and Windows.

## The debugger

Rows 14-043 to 14-051. [How to use it](../docs/debugging.md), [what guards it](../docs/security.md#rights-while-debugging). Every test speaks the debug protocol to the real command, in [debug.rs](../tests/debug.rs).

| Row | Now | Test |
| --- | --- | --- |
| 14-043 | Rights on the command line of `kscript debug`. Files, a service program and web requests | `protocol::host`, eight tests |
| 14-044 | Conditions and hit counts | `conditions_and_hit_counts_choose_when_to_stop`, `a_condition_that_cannot_be_asked_says_why` |
| 14-045 | Log messages | `log_points_write_and_never_stop`, `log_points_end_after_a_megabyte` |
| 14-046 | A breakpoint moves to the next statement | `a_breakpoint_on_an_empty_line_moves_to_the_next_statement` |
| 14-047, partly | Hover, watch and console, with [functions that only read](#second-round) | `a_paused_program_answers_what_a_person_asks`, `nothing_that_acts_is_worked_out_while_paused`, `a_hidden_value_stays_hidden_everywhere` |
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
| performance | 3,038,592 bytes in the production build of the runner | The search left that build, and came back when the trim of 24 December had made room |
| The three packages | `tools/dist.py` expected `kscript-fmt FILE` to print | It asks with `--stdout` |
| Library tests | A test of the extension on main formats its own file | Merge the branch of kscript-libraries first. Its extension check passes with the compiler of main and of this branch |

Owed: the library tests with this branch, Windows, Linux, a real VS Code window, and a new catalogue with the extension.

## Independent review

By an agent that wrote none of it, on `6aea26f1`. Each test failed before its fix.

| Found | Now | Test |
| --- | --- | --- |
| No developer installer worked: it formats one line to check itself, and `kscript-fmt FILE` no longer prints only that | It asks with `--stdout`, as `tools/dist.py` does | `upgrade_requires_the_matching_older_installation` in `tools/setup.rs` |
| A program that prints went on for ever when the editor left without reading, though the limit was two seconds | It ends within them | `an_editor_that_stopped_reading_leaves_no_program_behind` |
| `kscript fmt LINK` followed a link to a folder and rewrote the files behind it | Refused, as a link to a file is | `a_link_is_never_followed_and_rights_are_kept` |
| `kscript fmt .env` and other files that are no script were rewritten | Refused with exit code 2, as the old command did | `a_file_that_is_no_script_is_left_alone` |
| A file that ends its lines with `\r\n` came back with both endings, and `--check` failed on every such file | It keeps them | `a_file_keeps_the_line_ending_it_uses_throughout` |
| A wrong `throw` in `if a == null { throw totl }` also reported `a` as null after it | Only the first is listed | `what_follows_from_a_mistake_is_not_listed` |
| The editor checked every key by itself. With 2,000 lines and 200 mistakes one check takes 4.5 seconds in an optimised build, so typing ran far ahead | Keys that came during a check are checked together | `keys_typed_during_a_check_are_checked_once` |
| The new text was readable by others for a moment, also for a file of mode 600 | Only its owner reads it until it has its rights | Read only |
| A test paused before the first call and failed on a fast runner | It pauses again until it is inside | `a_loop_without_statements_pauses_and_a_client_that_leaves_ends_it` |
| Rows 14-047 and 14-058 said Works | Partly | |

| Tried without a fault | How |
| --- | --- |
| 100 questions about hidden values, changes, host calls and endless work, and every variable, watch and error text of a program with a secret | Real adapter |
| 23 launches that ask for rights, folders, links, programs and variables | Real adapter |
| Broken, huge and half messages, a client that leaves at each point | Real adapter and server |
| Links, `..`, a project above the folder, events for foreign files | Real server |
| 2,300 programs with one or three unknown names | `kscript check` |
| Formatter on links, pipes, read-only files and folders, broken text, 4 MiB | Real command |

The review changed nothing in the production command. The full run on `6aea26f1` measured 2,998,832 bytes on the Linux runner and 2,849,184 for musl.

## Second round

24 December, on `feat/typed-forms` and main.

| Row | Now | Test |
| --- | --- | --- |
| 14-058 | The production command lists the same mistakes, in the same JSON. That includes mistakes in doc comments, which it did not know | [mistakes.rs](../tests/mistakes.rs), in both builds |
| 14-091 to 14-093 | `kscript fmt` formats a folder that `kscript.json` names with `path`, and never an installed library, which has a `pin` ([rule](../docs/formatting.md)) | `an_installed_library_is_left_alone_and_a_folder_of_your_own_is_not` |
| Speed | 6,000 lines with 50 mistakes: 1.72 s to 0.07 s ([measured](../docs/performance.md#what-a-list-of-every-mistake-costs)) | `a_large_file_with_many_mistakes_takes_a_few_readings` |
| 14-047, partly | A question calls a function when nothing it can reach acts ([rule](../docs/debugging.md#ask-while-paused)) | `a_function_that_only_reads_is_called_while_paused` |
| 14-052 | [`kscript debug FILE`](../docs/debugging.md#step-through-in-the-terminal), a client of the server that editors use | `terminal::` in [debug.rs](../tests/debug.rs) |
| 15-106 | JSON carries `edits` and `certain`, and [`kscript check --fix`](../docs/formatting.md#correct-mistakes) writes the certain ones | `a_mistake_carries_the_edit_that_puts_it_right`, `fix::` |

| Before | Now |
| --- | --- |
| `kscript debug` needed `--env dev` | It takes `dev` when no environment is given. `prod` and `ci` are refused as before |
| The first wrong `ask` line hid the others | Each is listed |
| A misspelt variable or field had no suggestion | `Did you mean total?`, with a quick fix |
| `kscript check` of the production command passed a wrong doc comment | It fails, as the developer command does |

| Question | Chosen | Why |
| --- | --- | --- |
| When is an edit certain | Another word for the same method, `T[]`, a property with brackets, a name that one import offers | A similar name is a guess, and a guess is never written |
| Which files does `--fix` write | Those of the project of the program | A shared or installed file has other users |
| `--fix` in the production command | Refused (`KS_FIX_UNAVAILABLE`) | It never writes source |
| Is there a second engine for the terminal | No | Rights, limits and hidden values have one place |

| Compared | Result |
| --- | --- |
| Production against developer command, 1,300 randomly broken programs, 627 with several mistakes | The same JSON, but for projects with `service` or `Self.queues`, which a build without the host refuses |
| The new search against the old, 4,000 randomly broken programs | No invented mistake. Two miss one that the old search told |

Left: a function inside another one and a function value cannot be called in a question. One mistake is told for each struct, `ask` lines aside.

## Second independent review

By another agent that wrote none of it, on `2c7bdac7` with `feat/typed-forms` merged in. Each test failed before its fix.

| Found | Now | Test |
| --- | --- | --- |
| `kscript fmt` rewrote installed libraries when a `kscript.json` below or above the started folder could not be read, such as one with conflict markers | It stops with `KS_MANIFEST` | `nothing_is_formatted_while_kscript_json_cannot_be_read` |
| At an uncaught error, `print other()` that threw replaced the error of the program: the wrong message and line at the end | Each keeps its own | `a_question_leaves_the_error_of_the_program_alone` |
| `--fix` wrote `web.html` for any unknown `html`, also for a variable that was never declared | Only for a call, `html.page(..)` | `only_a_call_of_a_member_is_corrected_without_asking` |
| `--fix` called these certain: `->strip("/")` to `->trim("/")`, `->str(2)`, `len(track)` where the record has a field `length`, and an edit that removed a comment | Only suggested | `a_change_that_could_mean_something_else_is_left_to_the_person` |
| `--fix` wrote at the old place when the file was saved during the check | It writes only to the text that was checked | `a_file_that_changes_during_the_check_is_corrected_where_it_is_wrong` |
| `--fix LINK` wrote the file behind the link, wherever that is | Refused, as `kscript fmt` does | `a_link_and_a_locked_file_are_left_as_they_are` |
| 5,000 wrong signatures took 18 seconds in the production command, 5,000 wrong constants 7 | 0.2 and 0.1 seconds. The search has a budget, and `more` is then a lower bound | `thousands_of_mistakes_do_not_take_longer_and_longer` |
| A value with U+202E could turn a line of the debugger or a diagnostic around | Shown as `\u{fffd}` | `a_value_cannot_turn_the_line_around` |
| `names` listed the variables of the script inside a function, and `print` did not know them | `print` finds them | `a_variable_of_the_script_is_known_inside_its_functions` |
| `kscript debug FILE` without the library said only `KS_DEBUG_IO` | The diagnostic of the catalogue, with what to install | `without_its_library_it_says_which_one_to_install` |
| `kscript debug FILE \| head -1` panicked | It ends | `nobody_who_reads_is_no_panic` |
| 14-052 had no way to start at a line, or to see the code around it, as the old debugger did | `--break 9`, `list` | `a_line_to_stop_at_can_come_with_the_command` |

| Row | Correction |
| --- | --- |
| 02-107 | Works: it is the same as 14-091 |
| 14-101, 01-117 | Said that there is no `--fix`. Partly: a deprecated function is only suggested |

| Tried without a fault | How |
| --- | --- |
| About 30 questions that pass a hidden value to a function, or call one that changes, captures, loops or grows | `kscript debug FILE` |
| The four merges of the branch, against what each side had | Read, `git show --remerge-diff` |
| 6,836 pairs of independent changes in 103 programs: each list with an entry that neither change alone gave. Every one looked at was a real mistake | Production command |
| 500 programs with three changes, production against developer command | The same JSON |
| 28 hostile sources: deep, long, broken and with thousands of names | Production command, at most 56 MB, exit code 0 or 3 |

Left: 2,000 structs that each need the one before take two seconds to list, and hundreds of files with syntax mistakes a second. A typed line over 64 KiB counts as two. A question that is not UTF-8 ends the session.
