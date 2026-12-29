# Temporary folder names that no other process takes

The folder where `make` prepares its copy, and the folders of a `lib add` from git, were named by the process id and a number. A process id is unique only among the processes that run together in one process namespace. Containers that share one temporary folder give out the same ids, so a command could take the name of a folder that another command was still removing, and `make` stopped with "The folder for temporary files does not work" or with a later failure to read or write.

Both names now also hold the time when the process first made such a folder.

Checked on Linux:

- `make::plan::tests::a_name_of_a_copy_is_not_taken_again` and `modules::commands::git::tests::a_process_with_the_same_id_has_other_folders` failed before the change.
- 1800 runs of `kscript make type Note title:string --dry-run --json`, twelve at a time, one shared `TMPDIR`, each in its own process namespace (`unshare -fp`): 44 failed before the change. Without namespaces none of 1800 failed.

Gap: the failure that was seen in a library test run could not be tied to shared temporary folders, because that run was not inspected.
