# Start Windows host shards when their archive is ready

The eight Windows host workers spent 1,732 seconds polling in
[the push run](https://github.com/orimovo/kscript-lang/actions/runs/52500968956)
and 1,978 seconds in
[the dispatch](https://github.com/orimovo/kscript-lang/actions/runs/52502099914).
They now depend on their archive job and go directly to the current attempt's
download. Keep the local fallback for missing files, incompatible layouts,
partial reruns and filtered tests. Other groups still prepare in parallel.

The new scheduling assertions failed before the change.
`python3 -B -m unittest discover -s tools -p test_archives.py` passed 13 tests.
`actionlint .github/workflows/tests.yml` and `python3 -B tools/check.py`
passed locally. A hosted run must confirm all eight shard receipts and
measure queue delay and startup against the removed polling. Setup averaged
25 seconds per worker in both baselines and can now extend the critical path.
