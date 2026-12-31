# Taking over a stopped setup waits for a held file

The Windows arm64 release tests failed once with "Access is denied" in
`a_stopped_setup_is_taken_over_at_every_step`. Which step did it was not proved.
It is one of two kinds, and both are changed: the removals of a take-over in
`tools/setup.rs` and the test's own rename now wait as the other renames and
removals do. A file that stays held still ends in an error, and nothing more is
removed than before.

Regression, Windows only:
`taking_over_waits_for_a_held_file_and_fails_if_it_stays`, run by
`tools/dist.py` when it packages a setup.
