# The download of nextest waits longer

A queue run failed before any test: `tools/nextest.py` got HTTP 502 three times within 3 seconds. It now tries four times, with 2, 5 and 15 seconds between, on a server error, a time-out or a cut-off answer. Other answers still fail at once, and the archive must still match its pinned digest.

```sh
cd tools && python3 -B -m unittest test_nextest
```
