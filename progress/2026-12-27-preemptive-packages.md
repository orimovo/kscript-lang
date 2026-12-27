# Pre-emptive package workers

Milestone 0, mandatory queue checks. Package workers prepare dependencies while their producers build. They wait for specific same-run artifacts and verify successful producer jobs on retries. Apple Silicon production and developer builds now support Preflight reuse. Native package tests and release builds remain separate.

Local checks passed with `actionlint`, `git diff --check` and `PYTHONPATH=tools python3 -B -m unittest tools.test_check tools.test_ci_profile tools.test_macos_cross tools.test_ci_platforms tools.test_publish_release` (75 tests, 17 skipped). Hosted retries, queue coverage, Preflight hits and timings still need verification.
