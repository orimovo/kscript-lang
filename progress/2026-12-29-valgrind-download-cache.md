# Retain completed Valgrind downloads

Milestone 0, [CI profiling and growth checks](../docs/ci-cd.md#active-checks).
In job 161334599420 APT downloaded Valgrind (14.9 MB) before libc6-dbg
returned HTTP 404. A refreshed plan needed just 20.6 MB of 35.5 MB. The
cache writer only saw this second plan, so later jobs restored the same
incomplete v1 archive.

Across 23 sampled Language runs from 52500968956 to 52569026156, all 69
profile and growth logs restored apt-v1-X64-20261129.29.1-valgrind and
reported another 14.9 MB transfer. APT reported 270 seconds in aggregate,
2 seconds median, 35 seconds worst and 29 seconds in the profile job of
52562981019. These are transfer times, not guaranteed end-to-end savings.
Index refresh and installation still run when needed.

Valgrind now uses v2. If a dependency download fails, keep the completed
requested package from the original plan and propagate the failure to the
existing refresh logic. Restore still requires the precise name, version,
architecture and SHA-256 from the runner's authenticated package indexes.
No change to the final APT install.

Run python3 -B -m unittest discover -s tools -p test_ci_apt.py. The
partial download regression failed before the fix. All nine tests passed
afterwards using temporary directories and mocked APT. Verify a hosted
v2 save and subsequent hit against the download totals on the same image.
