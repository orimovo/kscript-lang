# Ctrl+C on Windows has a test

`tests/ctrl_c_windows.rs`: a PowerShell helper with its own console sends Ctrl+C to a script and a built program. It holds that each `finally` runs with exit 130, and that one that does not end is stopped. Test only. It runs in CI on Windows; it was type-checked for Windows here, not run.
