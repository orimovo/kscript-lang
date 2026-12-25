# A request in pieces waits no longer, and a request takes fewer instructions

## The wait

Since workers wake the reactor less, a request sent in two pieces waited up to a millisecond for somebody to read its second piece. A worker left it alone after 3 ms, and woke the reactor for it once in a millisecond.

Now a worker reads such a request itself, between two whole ones, at most once in 100 µs. That is how often a busy reactor looks. A small body in pieces is read the same way. The rest of a body above 8 KiB stays with the reactor.

| p95 of a head in two pieces 6 ms apart, beside 8 on `/health` | 9d2ec0e | main bb9d4dc | f35bd9f |
| --- | ---: | ---: | ---: |
| One worker | 0.35–0.81 ms | 1.11–1.30 ms | 0.32–0.80 ms |
| Four workers | 0.41–0.62 ms | 0.81–1.05 ms | 0.38–0.58 ms |

GitHub run 51793828511: the built app, Neoverse N2, EPYC 9V74 twice and Xeon 6973P-C, eight trials each. A body in pieces has tests, but no measurement of its wait.

| Also in that run | main bb9d4dc → f35bd9f |
| --- | --- |
| Requests a second to Go, one worker, eight clients, built app | −9.7% to +2.7% → −8.2% to +3.9% |
| The same for `kscript run` | −15.6% to −5.3% → −13.5% to −4.7% |
| Small requests beside 32 slow clients, time for one | −0.9% to +6.9% |
| Time limits of slow and silent clients, smuggled requests, half-closed connections | Answers as before, each limit after 5.0 s |

The second to last row is the price: a worker then looks at up to eight slow requests once in 100 µs. In seven of eight comparisons they are still 3% to 30% faster than on 9d2ec0e, and 2% slower in one.

## Instructions

Counted on Linux ARM64 in Docker with Callgrind, the main thread of a built app, 200 requests of `/health`. The count repeats exactly.

| Change | Instructions a request |
| --- | ---: |
| Before | 188,272 |
| A method call cuts only what it compares out of the table of methods | 185,072 |
| `lower` and `upper` of up to 22 ASCII bytes use no heap | 183,916 |

The rest is mostly the VM running the library that reads the request and writes the answer: the loop, copies and drops of values, and the check of the memory budget. No cut of more than 1% was found outside the VM. The gain is too small to show in requests a second.

## Limits

No time limit, limit of an address, size limit or memory budget changed. A worker that looks at a slow request applies the same deadline, and excuses a pause of the host first.

## Tests

| Test | What it shows |
| --- | --- |
| `heads::a_worker_reads_a_request_in_pieces_between_whole_ones` | A head and a small body, with no reactor thread. Failed before |
| `heads::a_worker_looks_at_a_slow_request_once_in_a_while` | Not before each request. Failed before |
| `heads::a_worker_that_looks_after_a_pause_turns_no_slow_client_away` | Failed before |
| `values::upper_and_lower_are_the_same_for_short_and_long_text` | Both ways give the same text |

## Still open

| What | |
| --- | --- |
| Independent security review of the change to the host | Not done |
| Windows and macOS | Only the CI run of the pull request |
