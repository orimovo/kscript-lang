# CI on an accepted merge

Enable Scurry beta 6 for verified test builds on GitHub-hosted main pushes.
Require exact trees and completed same-repository Preflight. Preserve the
fully optimised Linux ARM developer build and release candidate isolation.
Retain merged artifacts until main finishes. Combine two Linux Clippy jobs
without removing feature sets. Read cache records portably on the macOS shell.

Local checks passed with actionlint and python3 -B tools/check.py (366 tests,
36 skipped). The gate rejects an absent Intel result outside release candidates.
Hosted archive hits, cross linking and elapsed times need a matching main run.
