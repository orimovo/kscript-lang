# PR dependency cache keys and Intel package checks

Milestone 0. In [Preflight 52266271486](https://github.com/orimovo/kscript-lang/actions/runs/52266271486/job/161631971743), the Windows developer build asked for the `package-debian-12-profile` cache. Main had `package-debian-12-package` with the same platform, Rust and lockfile hashes. Cargo rebuilt the dependencies and spent 251 seconds compiling. The host test archive already had a full cache hit and still took 207 seconds to compile.

Use main's job names for read-only package, soak and site Cargo cache lookups. Leave binary fingerprints, compiler flags, installer tests and releases unchanged. The Intel production build finished at 108 seconds and developer build at 192 seconds. Start checking production during this gap, preserving one verifier, both profile checks, exact attempt IDs and local fallback.

Passed `python3 -B -m unittest tools.test_ci_profile tools.test_archives` (21 tests), `actionlint` and `python3 -B tools/check.py` (370 tests, 36 skipped). Confirm cache hits and measure the complete workflow and total runner minutes on GitHub. The overlap can increase Intel runner time while waiting.

The read-only PR archive, soak and site save steps follow Scurry @latest.
Shared release and cleanup workflows retain their existing numbered tags.
