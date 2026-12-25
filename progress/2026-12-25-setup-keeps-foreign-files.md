# Setup keeps files of others in its bin folder

**25 December.** Upgrading failed with "Refusing to replace unmanaged files" when `kscript-services` stood beside `kscript`, where [queues](../docs/queues.md#set-up) says to put it. The [rules for that folder](../docs/install.md) are in the install chapter.

Line for the change list:

> Upgrading works with `kscript-services` (or another file of yours) beside `kscript`.

| Case | Test |
| --- | --- |
| Update, second update, installer again | `upgrades_keep_files_of_others` in [setup.rs](../tools/setup.rs) |
| Failure in the middle and rollback | `a_failure_in_the_middle_keeps_files_of_others` |
| Link, junction or folder beside | `links_and_folders_beside_are_refused_by_name` |
| No marker | `unmanaged_files_are_never_replaced` |
| A file that arrives during the swap, then a rollback: kept in `.kscript-setup/failed` | `a_failure_in_the_middle_keeps_files_of_others` |
| A move never replaces a file that arrives meanwhile | `a_move_never_replaces_a_file_that_arrives_meanwhile`, `a_move_by_rename_takes_only_a_free_name` |
| Deleting the old installation spares everything else | `deleting_the_old_installation_spares_everything_else` |
| Removal | `test_removal_names_what_it_leaves` in [uninstall.py](../tests/installer/uninstall.py) |
| A program running from the folder | `test_upgrade_keeps_files_of_others_and_a_running_program` in [smoke.py](../tests/installer/smoke.py) |

Open:

- After an uninstall the marker is gone, so a new install refuses the files that were left. The uninstall says so.
- Not covered by a test: a hard stop between the folder swap and the move of the files. They stay in `.kscript-setup/previous`, and the next setup refuses to run and names that folder.
