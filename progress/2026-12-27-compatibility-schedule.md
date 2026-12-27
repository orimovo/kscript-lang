# Catalogue compatibility runs less often

Decided by the user on 27 December, to spend fewer runner minutes.

| Change | Saving (runner minutes) | What is later or lost |
| --- | --- | --- |
| No run on a push to `main` | about 44 per merge | The queue tests the libraries before a merge. A failure it excuses (red on `main` too), the attack suite with a database and sign-in, and the library tests of a hand merge now wait for the nightly run |
| `optimised-native` weekly (Sunday 03:17 UTC), not nightly | about 400 per skipped night | A fault only in an optimised native program can stay up to a week. The compatibility issue closes on a passing weeknight run although that run has no optimised tests |

Nothing else listened to the push run: `compatibility-publish.yml` skips push
runs, so the issue and the catalogue raise come from scheduled and manual runs.
It saved no cache, and `release.yml` calls the workflow itself. No permission or
secret step changed.

Check: `python3 -B -m unittest discover -s tools -p test_check.py` and
`python3 -B tools/check.py`. Not verified until they happen: the two schedules on
`main`.
