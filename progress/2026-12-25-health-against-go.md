# `/health` against Go

Goal: one worker, eight clients, and both the built app and `kscript run` faster than Go on two kinds of Linux processor. **Not reached.** Both are ahead on one kind (EPYC 9V45), the built app also on a second (EPYC 9V74). With one client both are now ahead on all kinds measured.

Go's server uses all four processors of the machine. The one worker of KScript uses one, beside two helper threads.

## One worker, eight clients

GitHub runners, Go in the same job, a new connection for each request, 24 trials of 2,048 requests. The share is the median over the trials, and behind it stand the trials that beat Go.

| Processor | Run | Go, requests/s | Built app, main → now | To Go | `kscript run`, main → now | To Go |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| EPYC 9V45 | 51746133121 | 24,374 | 23,483 → 27,326 | −2.8% → +12.9% (24 of 24) | 22,395 → 25,456 | −8.9% → +4.9% (22 of 24) |
| EPYC 9V74 | 51748144347 | 18,142 | 15,797 → 18,832 | −13.0% → +4.5% (22 of 24) | 15,048 → 18,033 | −16.3% → −0.1% (10 of 24) |
| EPYC 9V74, another machine | 51748144347 | 17,975 | 15,964 → 18,884 | −11.6% → +4.7% (21 of 24) | 15,039 → 17,434 | −16.2% → −2.6% (3 of 24) |
| EPYC 7763 | 51742233286 | 12,206 | 10,400 → 11,934 | −14.9% → −2.1% (5 of 24) | 9,886 → 11,117 | −18.9% → −8.3% (0 of 24) |
| Xeon 6973P-C | 51738872561 | 30,910 | 24,634 → 29,378 | −22.2% → −4.9% (0 of 24) | 23,268 → 27,804 | −23.9% → −11.2% (0 of 24) |
| Xeon 8573C | 51748144347 | 24,849 | 19,292 → 22,950 | −22.5% → −7.2% (0 of 24) | 18,790 → 22,047 | −24.0% → −11.4% (0 of 24) |
| ARM64 | 51748144347 | 16,461 | 12,882 → 15,626 | −22.2% → −4.9% (8 of 24) | 12,040 → 15,138 | −26.4% → −8.3% (1 of 24) |

The middle half of the trials lies within about 5% of the median. All of the gain from main to now is outside of it: 10% to 26%.

## Steps

The gain over the step before it, built app and `kscript run`, in all jobs that had both. "Clear" is the number of comparisons in which the middle halves of the trials do not touch.

| Step | What | Gain | Clear | |
| --- | --- | ---: | ---: | --- |
| 1 | The end of a request wakes the reactor only when a connection waits for its address | +0.6% to +7.5% | | kept |
| 2 | Workers are woken only when one rests, and after the lock | with 1: +1.9% to +7.0% | 7 of 8 | kept |
| 3 | The same for those that wait for memory. A worker ends one request and takes the next under one lock | +0.4% to +3.3% | 1 of 8 | kept: less work, but no gain above the spread |
| 4 | The accept thread waits up to 50 µs for the request before it wakes others | +1.6% to +8.1% | 4 of 8 | kept |
| 5 | A whole request leaves its connection as the host made it: two calls fewer | 0% to +2.0% | 0 of 8 | kept with step 8 |
| 6 | The reactor sends small replies while another request waits | −1.1% to −5.0% | | taken back |
| 7 | A worker reads the requests that came while it worked, and wakes nobody | −0.9% to +6.7% | 6 of 8 | kept |
| 8 | A small reply with two calls of the system fewer | +0.6% to +3.2% | 1 of 8 | kept with step 5 |
| 9 | The reactor is woken for a body on its way, and looks soon after each wake | a repair | | kept |
| 10 | It does not rest beside a client that sends 32 KB or takes 64 KB at a time | a repair | | kept |
| 11 | A worker wakes the reactor for a request in pieces, once in a millisecond | a repair | | kept |
| 12 | After a silent client the accept thread waits for nobody during a millisecond | a repair | | kept |
| 5 and 8 | Measured together, run 51742233286 | 0% to +4.7% | 3 of 8 | 3% to 5% less processor time for a request in all four jobs |

Steps 1 to 5 are runs 51722467452 and 51724652952, step 6 is 51733582808, step 7 is 51736789271, step 8 is 51738872561, step 9 is 51746133121 and step 10 is 51748144347. Step 9 changed `/health` by less than the spread. Step 10 was not beside step 9 in one job. Against main it gains 16% to 26% there.

Not tried: a worker that takes connections itself. It has to wait for a connection and for the events of sockets at once. That needs `poll`, so unsafe code or a new dependency.

## What is left

A request costs KScript less processor time than Go: 47 against 59 µs on the Xeon 8573C, 91 against 119 on the EPYC 7763. But 40 and 75 of these are on the one worker, which is hardly ever idle (0.05 sleeps for a request). Go spreads its work over four processors. So the rest of the way is fewer instructions in the worker, 183,262 for `/health` on x64, and a system that is quicker at closing a connection. The first was not part of this work.

## Other loads

| Load | Result |
| --- | --- |
| One client, one worker, to Go | Built app −35.6% to −0.0% → **+8.1% to +33.9%**. `kscript run` −36.6% to −2.3% → **+7.2% to +27.9%**. Each trial of the 20 jobs since step 7 beats Go |
| Four workers, eight clients, to Go | Built app −9.8% to +4.7% → **−6.6% to +11.8%**. `kscript run` −13.4% to +0.1% → **−11.3% to +8.0%** |

Time for one, built app, now against main, in the four jobs of run 51748144347. Less is better:

| Load | One worker | Four workers |
| --- | ---: | ---: |
| One 900 KB body | −46% to −44% | −45% to −44% |
| One 900 KB reply | −46% to −32% | −51% to −42% |
| 8 clients, 900 KB bodies | −33% to −26% | −46% to −38% |
| 8 clients, 900 KB replies | −18% to +33% | −16% to −10% |
| 100 messages on a WebSocket | −0% to +0% | +0% to +0% |
| 8 WebSockets, 100 messages | −17% to −2% | −6% to +3% |
| Small, beside 32 slow clients | −23% to −12% | −40% to −18% |

The one figure above main, eight long replies with one worker, is from one job of four. There the times fall into two groups, for main too: 533 to 1,189 µs against 627 to 1,333. The other three jobs are 13% to 18% faster.

Steps 1 to 8 had made bodies and long replies 5% to 28% slower with one worker (run 51743782803). Nobody woke the reactor by chance any more, and it slept up to 5 ms beside a body that was on its way. Steps 9 and 10 repair the cause.

### Measured again after the review

Runs 51758966210 (step 11) and 51764905886 (step 12), eight jobs on six kinds of processor. Neither step changes `/health` by more than the spread. To Go, one worker and eight clients, the built app has −8.5% to +14.1% and `kscript run` −12.4% to +8.7%.

- One 900 KB reply with one worker takes 22% to 51% less time than main, not 32% to 46%.
- Eight clients with 900 KB replies and one worker: −40% to +43% in eight jobs, and three of them are above main. The times of main itself differ by a factor of two, so this shows neither a gain nor a loss.

## Found in the review

| Load | Main | Before the repair | Now |
| --- | ---: | ---: | ---: |
| A request in two pieces beside 8 clients that compute, 4 workers, slowest 5% | 8.3 to 16.7 ms | 46.0 to 54.4 ms | 8.3 to 19.6 ms |
| 16 clients that compute, 4 workers, slowest 5% | 21 to 44 ms | 37 to 61 ms | 22 to 44 ms |
| Silent connections of one address above its limit, turned away in a second | 21,000 to 49,000 | 10,800 to 14,500 | 25,300 to 68,600 |

- The first two: nobody woke the reactor while each worker always found another request. So it slept its full 50 ms.
- The third: each silent connection cost the accept thread its 50 µs. One address could hold up all others with a fifth to a half of the connections that main needs.
- What is left: a request in two pieces, 6 ms apart, beside eight clients on `/health` has 0.7 to 1.5 ms in its slowest 5%. Main has 0.2 to 0.9 ms.
- Not from this work: with many long replies at once, the slowest readers are cut off when their replies fill the share of the memory budget. On Linux with 64 MB these are 122 to 127 of 400, on main too, and none with 256 MB.

## Limits

All time limits, limits for an address and the memory budget are as before. Slow clients, and those that wait for their address, still end at the same moment while the reactor sleeps: two tests for it were written before the first change. A silent client costs the accept thread 50 µs at most, only while a worker rests, and once in a millisecond for all of them together.

## Size

| Linux x64 command, musl, against main `9d2ec0e4` | Main | Now |
| --- | ---: | ---: |
| Production (`--no-default-features`) | 2,616,480 | 2,616,416 |
| With `--features host` | 3,804,688 | 3,645,680 |

The command with a host carried the text of `sockets.rs` and `system.rs` unpacked for `kscript build`: 4,032 of the 5,984 bytes that steps 1 to 8 added were such text. Both are now packed as the other sources are, which saves 158,816 bytes.

## Checks

| Check | Result |
| --- | --- |
| Unit tests `sockets:: system:: memory::`, macOS arm64 | 156 passed, and 50 of 50 repeats |
| All tests with `sockets`, `io::`, `echo`, `service_workers`, `mcp_http`, `memory`, `budgets`, `host_guards`, `connect::`, `native`, `fast_build`, `docs_drift`, `types_in_documentation` or `script_arguments` in the name | 285 passed with the features of CI, 86 without, 141 without a catalogue |
| The same unit tests after the review | 158 passed, and 50 of 50 repeats |
| Attacks on a running server, Linux, one and four workers, beside main: slow heads and bodies, half-closed, silent, smuggled and second requests, bursts, clients that never read | Same answers, and the same moment for each time limit |
| Windows | Only on GitHub. Run 51753041887 was red there: a test helper took a line end of Windows for a text over two lines. Repaired |
