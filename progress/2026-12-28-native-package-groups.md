# Preflight groups by target platform

Milestone 0. Group all 25 jobs under six target platforms. Keep nine native Linux and Windows builds, eight test archives, three Linux tool and service builds, two Apple Silicon cross-builds and the existing three Intel jobs. The caller remains `prebuild.yml` with the same run name, head checkout and cancellation policy. Each reusable build workflow keeps its own compiler warning settings. The grouping adds no dependencies or runners.

Passed `actionlint` and `python3 -B -m unittest tools.test_ci_profile tools.test_archives tools.test_check tools.test_ci_overlap` (47 tests). `python3 -B tools/check.py` passed (371 tests, 36 skips, 392 documents, no reference execution). Confirm all six groups and same-head reuse on GitHub. The regrouping changes display names and introduces no expected timing improvement.
