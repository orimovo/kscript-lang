# Manual CI on main, x64 profiles

Milestone 6. In two manual full runs on 9e60bd50, jobs 162448139026 and
162452592690 each rebuilt the Windows developer CLI (241 and 253 seconds).
There is no PR head to restore on this event.

Manual CI on main now caches minimal and developer executables for Linux
and Windows x64, separately. The exact checkout, build identity, platform
and runner image bind the entry. The worker checks a receipt, SHA-256 digest
and exact executable list. Only a local build on a hosted runner saves
after uploading the ordinary package artifacts. A miss takes the old local
build path. All catalogue, package, installation and suite steps remain.
Candidates and the release workflow use no such cache.

New regressions failed before the change. All 19 checks in
`python3 -B -m unittest discover -s tools -p test_ci_profile.py` and
`actionlint .github/workflows/ci-package-x64.yml` passed locally. Compare
two manual main runs on the same revision to check hosted restore, timing
and storage. No hosted improvement is claimed yet.

With loopback enabled for the redirect test, `python3 -B tools/check.py` passed (422 tests including 37 skips, 548 documents and 3 fixture registrations).
