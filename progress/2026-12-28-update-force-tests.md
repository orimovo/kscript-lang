# Tests of `update --force` (15-176)

Nothing ran what `--force` does. Its decision is now one function, tested with a stand-in computer and setup: it installs the release in use again only when none is newer and that release is the one in use. The installer test runs the real update script with `--again` against its mocked release: a damaged command is put back, and a download that does not match its sum is refused. No switch was added to the command, and no check changed.

The command itself is not run against a release: it clears its environment and fetches from fixed addresses, so nothing outside can stand in for them. The test of the script fails when it drops `--again`.

## Checks

`cargo test --bin kscript -- update`, `tests/installer/smoke.py::test_managed_update` with a locally built production package on Linux x64, `python3 -B tools/check.py` and clippy. CI runs the installer test with both packages.
