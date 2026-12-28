# Native Preflight package groups

Milestone 0. Group the four Linux and Windows platforms in a reusable workflow. Keep nine native builds, separate artifact receipts, the Linux static profile and both Windows ARM packaging checks. No producer waits for a different profile. The caller remains `prebuild.yml` with the same run name, head checkout and cancellation policy. The called workflow repeats the compiler warning settings explicitly.

Passed `actionlint` and `python3 -B -m unittest tools.test_ci_profile tools.test_archives tools.test_check` (44 tests). Run `python3 -B tools/check.py` and confirm all four groups and same-head reuse on GitHub. The regrouping changes the job names and introduces no expected timing improvement.
