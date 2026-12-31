# A stopped setup no longer blocks the next one

A stop while setup worked left `.kscript-setup` in the root, and every later setup refused to start.

- One setup holds the folder by a lock on a file in it, so a folder whose lock is free was left by a setup that is gone.
- The next setup takes it over with the steps of the swap itself: the previous installation returns, or the files of others follow it, then the staged files go.
- A folder without the lock file, or with anything else in it, is refused as before.

Checks: the `setup.rs` tests `a_stopped_setup_is_taken_over_at_every_step` and `a_work_folder_that_may_be_in_use_or_holds_more_is_left`.

By hand on 31 December, Linux x64: 120 setups killed at random moments over an installation with a file of its own, 117 with a folder left. The next setup succeeded after all but one, which it refused as "Another setup is working"; the one after that succeeded. The file stayed every time.

Not checked: Windows and macOS locally.
