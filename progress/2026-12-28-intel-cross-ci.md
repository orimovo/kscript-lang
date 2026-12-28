# Cross-compile Intel package checks

The read-only Intel workflow builds both profiles on Apple Silicon, with the same features and optimisation as the Intel CI recipe. A native Intel runner packages and exercises the actual executables. A missing same-attempt bundle triggers a local build. The release workflow keeps its own native build.

Passed locally with `python3 -B -m unittest tools/test_ci_profile.py` (8 tests) and `actionlint .github/workflows/{prebuild,ci,intel}.yml`. The tests cover the target, flags, SDK fingerprint, executable set and native install destination. Hosted runners must verify the cross-link, package checks and timings.
