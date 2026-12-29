# A sorting test that asks again while the server is busy

`a_visitor_who_leaves_while_a_set_is_sorted_ends_only_that_request` failed in
release runs: no "sorting" note within 30 seconds.

Cause: a race in the test, not a hang in the server. A long request holds its
place until its worker is done, which can be after its client has the answer.
The next `/sort` could be asked while the last round's `/probe` still held the
place. The server rightly answered 503, the test threw that log line away and
waited for a note that could not come. #719 made the list smaller, which did
not touch this.

The test now reads the answer: a refusal with `Retry-After` is asked again for
up to five seconds, as the other long requests already are. Every earlier
assertion is kept.

Checks, on a four core machine with twelve busy processes, a debug host build
and `KSCRIPT_TEST_NO_OPT=1`:

- before: 3 of 30 runs failed, each after a 503 "request failed" line.
- after: 63 runs, none failed.

A version of 0.20.0 does not change the outcome.
