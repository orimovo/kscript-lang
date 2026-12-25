# Several programs, one file

What each of two programs gets when both use one name at the same moment. The three faults came from red jobs on GitHub, the others from trying every pair of calls.

| Found | Cause | Now | Regression |
| --- | --- | --- | --- |
| One of twelve starts ended with `KS_GRANT` (Linux) | A file that is just being replaced has no name for a moment, and a new one has two while it gets its name. Only threads of one program waited for that | A look without a name is repeated. A new file's second name says which file it belongs to, so nobody waits for it. Any other second name is refused at once | `a_file_without_a_name_is_looked_at_again`, `a_file_that_gets_its_name_right_now_is_not_refused` |
| A text cut short (Windows) | The size came from the look at the name, the text from the file that was opened, and Windows does not tell the two apart | `opened` in `src/system.rs` gives the file with its own size, age and rights, and no caller sees the look any more | `a_file_that_is_replaced_at_that_moment_is_looked_at_again` |
| A lost line of a log | Who creates the file wrote from its start, over what another one had added | A new file is opened to append too | `two_that_create_a_file_to_add_to_it_keep_both_lines` |
| Two long texts that were added at once mixed | They were written in pieces of 64 KiB | One write | `long_texts_that_are_added_at_once_stay_whole` |
| `writeText` and `copy` showed an empty file, then a part of it | They filled the file under its own name, against [the rule](../docs/security.md#changing-files) | Both work as an upload does | `two_calls_at_once_end_like_one_after_the_other` |
| `move` replaced a file that took the name at that moment | The system replaces without a question | The name is held first | `a_name_that_is_taken_at_that_moment_is_never_replaced` |
| `KS_IO`, `KS_CLEANUP` or `KS_FILE_MISSING` from `delete`, `move`, `copy` and `createFolder` when something was gone since the look | The code of the system was not asked | They look again and say what is there now | `what_is_gone_at_that_moment_is_missing` |
| `readTextOrNull` ended with `KS_FILE_MISSING` | It looked first and read then | One call, `hostReadOrNull` | The same |
| A list counted a file that was just deleted as `skipped` | No difference to a link | Left out | The same |
| Two programs that deleted one file both got `true` (macOS and Windows), and two that moved one folder (Windows) | The system tells both that they did it. macOS: 420 of 500 tries with two small programs in Python | On macOS the file is renamed first, which only one can do. On Windows they take turns | `two_calls_at_once_end_like_one_after_the_other` |
| A page got a file of `--public` cut short, or `404`, when a new version took its place | The time of the last change counted, and that changes with the name | Only size and age count while it is sent | `a_file_replaced_while_it_is_sent_arrives_whole` |

## Two calls at once

`name` is the same for both. Each pair ends as if one had come after the other, in one order or the other.

| | A file is replaced | Appended to | Created | Moved away | Deleted |
| --- | --- | --- | --- | --- | --- |
| `read`, `readOrNull`, bytes | All old or all new | With or without the new text, or with the start of it | Missing or all of it | All of it or missing | All of it or missing |
| `exists`, `info` | True, old or new size | Size before, after or between | Either | Either | Either |
| `lines`, later parts | `KS_FILE_CHANGED` | Ends where it ended at first | | `KS_FILE_CHANGED` | `KS_FILE_CHANGED` |
| `list` | Always in it | In it | Either | ⚠️ Can show both names or none: it looks at one name after the other | Either |
| `copy` from it | All old or all new | With or without the new text, or with the start of it | Missing or all of it | All of it or `KS_FILE_MISSING` | The same |
| `write` | `KS_EXISTS`, or first and then replaced | `KS_EXISTS`, or first | One wins, the other `KS_EXISTS` | Either | Either |
| `replace` | The last one wins | The added text stays or goes with the old file | Both are told that they did it, and the replacement stays | Both files are there, or only the moved one | Either |
| `append` | See `replace` | Both, in one piece each | Both | The text is in the moved file or in a new one | Either |
| `move` to it | `KS_EXISTS`, or first and then replaced | The same | One wins, the other `KS_EXISTS` | Either | Either |
| `move` of it | The old or the new file | With or without the text | Either | One wins, the other `KS_FILE_MISSING` | One wins. `delete` gives `false` when it comes second |
| `delete` | Either | Either | Either | See `move` | One gets `true`, the other `false` |
| `createFolder` | `KS_EXISTS`, or the folder is first and `replace` is `KS_GRANT` | The same | `KS_EXISTS` for the second | Either | Either |

"Missing" is `KS_FILE_MISSING`, or null for `readOrNull` and `info`. `KS_GRANT` is left only where the name is a folder, a link or a file with a second name for good.

## Checked

| Where | What |
| --- | --- |
| Linux, twelve starts at a time | Append, replace and read one file. Before: 3 of 1,800 ended with `KS_GRANT` and one line was lost. After: none of 2,400 |
| Linux, twenty scripts at a time for 60 seconds | Every call of `kscript/io` on four names. Before: `KS_GRANT`, `KS_IO` and files that a list called skipped. After: only `KS_EXISTS` and `KS_FILE_MISSING` where they belong, and no unfinished file left |
| `tests/app_folders.py` and `tests/io_files.py` of kscript-libraries | The first is red in 10 of 10 runs with the compiler before, the second in 7 of 20 |

## Left

- Reading and then replacing are two steps, so two programs that count can lose a number. A lock would be a call of its own.
- Windows: `lines` knows another file only by the time it was made and by the 64 bytes before a part. Windows can give a new file the time of the old one.
- macOS: two programs that delete one folder at once can both get `true`.
- A folder that is moved while another program creates a file in it can keep a `.kscript-*.tmp`. That program gets `KS_FILE_MISSING`.
- A network disk was not tried.
- Windows: a program that is killed while it moves a file, or a folder that is moved at that moment, can keep the empty file that held the new name. It gives `KS_FILE_CHANGED` until somebody deletes it.

## Security review

By somebody who built none of it, with a thread that swaps things as fast as it can, 200 calls at a time.

| Attack | Before | Now | Regression |
| --- | --- | --- | --- |
| A second name of a file outside, moved to and fro between the name and `.kscript-NUMBER.tmp` (new with this repair) | Linux: read, copied, moved and written to outside in 574 of 7,925 copies and 744 of 6,128 `append` | Refused. Two names count only when they are found with one time of change that is over | `a_second_name_that_moves_is_not_one_of_the_host` |
| A pipe takes the place of a file between the look and the opening (also before this repair) | The call waits without an end, past every deadline, on Linux and macOS | Files are opened without waiting and without following a link | `a_pipe_that_takes_the_place_of_a_checked_file_stops_nobody` |
| A folder on the way is swapped for a link (a known limit before) | Outside was read, changed, moved and deleted, up to 210 of 7,424 calls | Each folder below the granted one is opened, and the path starts there: `/proc/self/fd` on Linux, `/.vol` on macOS | `a_folder_that_is_swapped_for_a_link_leads_nowhere_else` |
| Names that never settle | 2 seconds for a call, and 5 names stopped a listing with `KS_TIMEOUT` | 1 second for each, also for a listing in all | `many_names_that_never_settle_do_not_stop_a_listing` |
| What a killed program left | Its second name stayed after `delete`, with the contents | It goes with the file | `a_name_that_a_killed_program_left_goes_with_the_file` |

Run 51754665129 on `3f4ef319` was red in two jobs, and `ci-ok` because of them:

| Job | Cause | Now | Regression |
| --- | --- | --- | --- |
| Windows 4 | `write` into a folder that is moved at that moment gave `KS_FILE_MISSING` and left an empty file in it. A hard link that failed for any reason was taken for a disk without them | Only a disk without them holds the name first | `a_file_whose_folder_is_gone_does_not_hold_its_name`, and the pairs on Windows |
| macOS 8 | `write` into a folder that is being deleted gave `KS_IO`. Read, not seen here in 34,675 tries: macOS 15 gives a code that was not in the list | A code without a known reason is asked about three more times | `a_code_without_a_known_reason_is_not_the_last_word` |

Windows, found by reading: a file could be opened while its name was held for another, and read as empty. Regression `a_name_that_is_held_after_the_look_is_not_read_as_empty`, which runs only there.

After: 609,000 tries on Linux and 173,000 on macOS, nothing outside read or changed. Sixteen processes that replace, add, copy and read: every text whole by its own length and checksum, no line lost, the longest call 105 ms with them all at work.

## Second security review

By somebody who built none of it and did not write the first review. Four threads swap names, second names, links, pipes and folders while four others make all calls.

| Attack | Before | Now | Regression |
| --- | --- | --- | --- |
| A second name of a file outside is opened, and taken away or renamed to `.kscript-NUMBER.tmp` before the open file is looked at. The file then has one name, or seems to have one of the host | Linux: outside was read in 2 of 1,875,870 calls. In the test `copy` took it too, and `append` wrote to it | An open file counts only when the name of the call still belongs to it | `a_second_name_that_goes_once_the_file_is_open_is_noticed` |
| The host stands still for 50 ms between its look and the question how old that is. Read, not seen | The name that was renamed counts as one of the host | Both names are looked at after that question | `a_look_that_took_long_does_not_count_a_name_that_moved` |
| `.kscript-app` written with the Kelvin sign or a long s | On APFS, the disk of every Mac, a script could read, change and delete files of the host in its folder. HFS+ passes over characters that nobody sees | `KS_GRANT` | `no_other_spelling_reaches_a_file_of_the_host` |
| A folder takes the place of a file that is being deleted, on macOS | The folder kept a hidden name, and `delete` said false | It gets its name back | `a_folder_that_takes_the_place_of_a_deleted_file_keeps_its_name` |
| A folder that this user may not list | `KS_IO` for the whole listing, on Linux always and on macOS when it may be entered | Counted in `skipped` | `a_folder_that_may_not_be_entered_does_not_stop_a_listing` |

After: 1,619,730 calls on Linux and 162,900 on macOS, nothing outside read or changed.

Also run by hand: the host rules on HFS+, exFAT and FAT images on macOS, and on Linux without `/proc`. There a swapped folder leads outside, as docs/security.md says. HFS+ opens a folder by its number, exFAT and FAT do not. CI 51763852310 on `38dd6141`, before these repairs, passed all Windows jobs.
