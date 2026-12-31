# The installer's smoke test runs on a build of the released kind

0.24.0-rc.1 stopped in `tests/installer/smoke.py`: it expected the folder that `lib add` writes into a project. A build with the publisher's key writes a line without `path`, and the package jobs of the full run build without the key, so they never saw it.

- The test takes either form by what the build is, and runs a program that imports the added library.
- The fresh-install workflow builds both setups with the key and runs the smoke test; the full run calls its Linux job (`release-smoke`, about 7 runner-minutes, beside the other jobs).

Checked by hand on 31 December, Linux x64, keyed archives: `smoke.py` 24 passed and one Windows test skipped, and the steps of `debian12.sh` without its glibc checks.
