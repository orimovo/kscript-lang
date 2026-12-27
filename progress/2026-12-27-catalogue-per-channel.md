# A library catalogue for each release channel

The installers kept one catalogue pin, which every cut moved. With `version=` back on the final release, a plain developer install of 0.17.1 with `catalog/1023.4` stopped at `--verify-libraries`. A final release and the newest candidate now each keep their own pin, and `--rc` uses the candidate's. [Rules](../docs/ci-cd.md). The final pin is `catalog/755.1`, the one 0.17.1 was cut with.

Also repaired: the installer test replaced nothing on Windows and inserted its lines twice on Unix, and the `mcp` menu test failed in a build without `ide`.

Checked on Linux: `python3 -B tools/check.py`, the `test_*release.py` tests, and the real `install.sh --developer` with and without `--rc` into an empty folder, which stop only at the missing VS Code. Windows, PowerShell and the installer smoke suite are left to full CI.
