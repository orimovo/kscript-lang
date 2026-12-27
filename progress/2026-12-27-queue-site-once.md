# The queue builds the documentation site once

`docs.yml` built the site on the merge queue's draft PR while `ci.yml` built the
same candidate with the same called workflow under `ci-ok`. The `docs.yml` job
now skips head branches under `mergify/`. It takes about 6 runner minutes per
queue candidate (mean of four queue runs of each on 27 December).

Real PRs, `main`, release tags and deployment are unchanged, and no permission or
secret changed.

Check: `python3 -B -m unittest discover -s tools -p test_quick_tests.py`, and
`python3 -B tools/check.py`. Not verified until this PR is queued: the skip on a
real queue draft PR.
