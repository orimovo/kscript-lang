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
- Windows: the turns were written after the last run there, on 25 December, and need a run of CI by hand.
