# Keep an installed Windows service during a direct upgrade

Windows installer job 161684166760 failed when the developer setup copied a
running service and then tried to delete the original executable. A setup
without a new service now checks the installed file and moves it through the
same swap as the user's files. It keeps the original permissions. Only staging
a replacement gives setup permission to remove the previous service. Rollback
uses the same list of managed names.

The file identity regression failed before the fix. The Rust installer tests
in `tools/setup.rs` passed on macOS ARM64 with the 0.18.0 release executables
and `rustc --edition=2024 -Dwarnings --test` as in `tools/dist.py` (20 signed
developer, 17 production). They check the original file survives the swap, a
collision keeps both files and a downloaded service still replaces an old one.
The unchanged `test_upgrade_keeps_files_of_others_and_a_running_program`
in `tests/installer/smoke.py` passed locally on macOS. Run it on Windows to
exercise the Windows lock and both profiles.
