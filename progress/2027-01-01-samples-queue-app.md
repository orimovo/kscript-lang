# C# samples: queue-app

`samples/queue-app` is converted. Its 3 tests pass with `--service local`. Rows C-36 to C-41 in `tests/samples/gaps/c.json`.

Checked: the sample runner and `tools/check.py`, on Linux x64. `signup.kscript` was run by hand once.

Not checked: no worker was run, so the queued jobs, the retry waits and `failed` were never exercised.
