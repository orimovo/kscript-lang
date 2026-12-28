# Development reload with two workers

The previous program must still answer after a bad save (docs/http.md).
In Libraries jobs 161610057282 and 161619334386, tests/reload.py lost
the listener at line 172. Two workers could report the same broken turn
on either side of the watcher taking the first report. A second rollback
could then stop the server. Track the failing turn and discard old reports
before taking the fallback program. Preserve the first reason for that turn.

The regression failed on the stale rollback before this change. All four
tests passed with cargo test --locked --features host,ide,fast-build --bin
kscript -- reload::. The original CLI could pass a single unforced run.
With the fix, python3 -B tests/reload.py /path/to/kscript in Libraries
passed its one-worker, two-worker, socket and unchanged-program cases
locally. Repeat on hosted Linux. Keep every request assertion and timeout.
