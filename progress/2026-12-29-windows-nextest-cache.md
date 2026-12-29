# Windows nextest archive reuse

The Windows host producer rebuilt the archive on the repeat of eaacd19b
(run 52502099914). Hosted main builds now try an exact archive after a
Preflight miss. The cache is split by suite, revision (including wrapper and
workflow), runner image, architecture, build flags, tools and absolute paths.
Only an archive compiled locally on a main push or main dispatch can seed
the cache. Missing, corrupt or mismatched entries use the normal build.
The wrapper tests, per-attempt handoff, worker layout checks and full
shard inventories are unchanged.

The new tests failed before implementation. All 16 archive tests passed
with python3 -B -m unittest discover -s tools -p test_archives.py.
actionlint .github/workflows/tests.yml and python3 -B tools/check.py
passed (412 tests including 37 skips). Windows cache timings and the real
hosted restore still need a main run and a repeat on the same revision.
