**28 December · Standalone compatibility hosts.** The standalone Linux, Windows
and macOS hosts now share the fast CI release settings used for native CI.
This changes the compiler executable built for these jobs only. Retain the
same feature set, embedded image profile, package builds and native tests.
Verified with `actionlint .github/workflows/compatibility.yml` and
`python3 -B -m unittest discover -s tools -p test_check.py` (23 tests).
Measure the three producers and downstream checks with Catalogue compatibility
and the catalogue_only input. Hosted timings pending.
