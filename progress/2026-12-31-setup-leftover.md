# A stopped setup no longer blocks the next one

A stop while setup worked left `.kscript-setup` in the root, and every later setup refused to start.

- A setup holds a lock on `.kscript-setup.lock` in the root, which stays for good, and marks its folder. A marked folder whose lock is free was left by a setup that is gone.
- The next setup takes it over with the steps of the swap itself.
- Anything it does not recognise, a folder without the mark, and a disk without file locks behave as before: refused, naming the folder.

Checks: the `setup.rs` tests `a_stopped_setup_is_taken_over_at_every_step`, `a_work_folder_that_may_be_in_use_or_holds_more_is_left` and `a_setup_that_works_is_not_taken_over`.

Not checked: Windows and macOS locally, a disk without file locks, a stop during the move of a file on Windows.
