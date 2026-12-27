# Preflight package profiles

Milestone 0. Prepare the native binaries for package tests at the PR head. Keep the static Linux x64 target separate, preserve the Debian linker and Linux and Windows x64 ThinLTO, and build the release candidate independently. The queue validates Intel macOS and Windows ARM64 packages in addition to the existing native checks. See [CI/CD](../docs/ci-cd.md) for the scope.

Local checks include `python3 -B -m unittest tools.test_ci_profile tools.test_archives tools.test_check` (34 passed), `actionlint` and `python3 -B tools/check.py`. Hosted validation must compare the exact profile hit counts, installer and compatibility checks and total runner minutes including the 11 PR profile builds. No release was attempted.

The soak CLI and pinned libraries service also reuse matching builds. An invalid profile bundle forces a local build. Local actionlint and tools/check.py passed. Hosted timings pending.
