# The installer smoke test waits before it removes its folder

The 0.24.1-rc.1 cut stopped on Windows arm64: every check of
`test_active_bin_during_upgrade` passed, then removing the test's folder failed
with `WinError 32` on `bin\kscript.exe`.

No process of ours is known to outlive the test. Setup waits for every program
it starts, and the runner's cleanup of that job found only MSVC's `vctip`
running. The file had just been written and run, the pattern of
[the earlier flaky test](2026-12-26-flaky-windows-tests.md). The folder of
every test of `tests/installer/smoke.py` now gets the wait that server programs
had: 50 tries of 0.2 s, then the failure.

Regression: `test_smoke_waits_for_a_held_file_and_fails_if_it_stays` in
`tools/test_ci_overlap.py`. Which program held the file was not observed.
