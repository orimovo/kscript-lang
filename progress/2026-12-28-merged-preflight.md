# CI on an accepted merge

Enable Scurry beta 6 for verified test builds on GitHub-hosted main pushes.
Require exact trees and completed same-repository Preflight. Preserve the
fully optimised Linux ARM developer build and release candidate isolation.
Retain merged artifacts until main finishes. Combine two Linux Clippy jobs
without removing feature sets. Read cache records portably on the macOS shell.

Local checks passed with actionlint and python3 -B tools/check.py (366 tests,
36 skipped). The gate rejects an absent Intel result outside release candidates.
Hosted archive hits, cross linking and elapsed times need a matching main run.

The first dispatch lost one frontend worker to an HTTP 504 fetching nextest.
Retry 502, 503 and 504 twice before the same digest check. Other HTTP errors
remain fatal. All four tests passed with python3 -B tools/test_nextest.py.

Run 52253273027 exceeded the unchanged 10% deployed size limit. Both Linux
GNU host programs used 2,213,296 bytes against 2,005,864. Try the CLI's
existing identical code folding when linking release GNU x86-64 templates
using bundled LLD. Keep the original linker on custom toolchains. Recheck
the deployed gate and Debian application test on hosted Linux.
