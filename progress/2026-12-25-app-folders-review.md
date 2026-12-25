# Folders of an application, second reading

A security and correctness reading of `--app-data` and `io.app` by somebody who did not write them.

| Found | Now | Regression |
| --- | --- | --- |
| Of 400 starts of one script, 16 at a time on one folder, 308 stopped with `KS_GRANT` or `KS_EXISTS`: another start replaced or created the file between the check and the use. The same held for `--read`, `--write` and `--edit` | The call looks again, at most 1,000 times, and then gives `KS_FILE_CHANGED`. A link or a second name in that place is refused as before | `disk::tests::a_file_that_is_replaced_at_that_moment_is_looked_at_again`, `disk::tests::programs_that_share_a_folder_do_not_stop_each_other` |
| `io.app("confg")` was found only when that line ran | `io.app` takes one of five names, and the build refuses another one | `kinds` in `tests/app_folders.py` of kscript-libraries |
| The debugger named no flag for a refused `io.app` | It names `--app-data` | `debug::tests::a_right_without_a_value_has_a_flag_too` |
| `KS_APP_FOLDER` did not say what helps when a backup lost the marker, and the guides said that a script without a project has a folder | Both corrected. A script needs a project to import `kscript/io` at all | |

Tried without a finding, in the VM and in a built program: names that leave the folder, links and markers at each step, pipes and devices, another program's files, a package that is given the folder or a function for it, `kscript test` with a home of its own, four workers, and a log of 600 MB, which took 3.3 MB of memory in a built program.

Left:

- Windows: a roaming `%APPDATA%` on a network share was not tried.
- A package cannot call a function of the application that uses `kscript/io`. This is older than `--app-data`.
