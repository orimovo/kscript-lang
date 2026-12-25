# `/health` against Go

Goal: one worker, eight clients, and both the built app and `kscript run` faster than Go on two kinds of Linux processor. **Not reached.** Both are ahead on one kind (EPYC 9V45), the built app also on a second (EPYC 9V74). With one client both are now ahead on all kinds measured.

Go's server uses all four processors of the machine. The one worker of KScript uses one, beside two helper threads.

## One worker, eight clients

GitHub runners, Go in the same job, a new connection for each request, 24 trials of 2,048 requests. The share is the median over the trials, and behind it stand the trials that beat Go.

| Processor | Run | Go, requests/s | Built app, main → now | To Go | `kscript run`, main → now | To Go |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| EPYC 9V45 | 51736789271, without step 8 | 26,308 | 24,498 → 28,974 | −6.0% → +10.5% (24 of 24) | 23,059 → 27,481 | −11.6% → +3.7% (20 of 24) |
| EPYC 9V74 | 51736789271, without step 8 | 18,288 | 16,020 → 18,665 | −11.0% → +2.3% (17 of 24) | 15,263 → 17,718 | −16.5% → −3.6% (7 of 24) |
| EPYC 7763 | 51742233286 | 12,206 | 10,400 → 11,934 | −14.9% → −2.1% (5 of 24) | 9,886 → 11,117 | −18.9% → −8.3% |
| Xeon 6973P-C | 51738872561 | 30,910 | 24,634 → 29,378 | −22.2% → −4.9% | 23,268 → 27,804 | −23.9% → −11.2% |
| Xeon 8573C | 51742233286 | 25,394 | 19,335 → 23,225 | −23.1% → −9.5% | 19,207 → 22,119 | −24.8% → −13.1% |
| ARM64 | 51742233286 | 17,778 | 13,301 → 16,586 | −24.5% → −7.0% (3 of 24) | 13,111 → 15,837 | −25.8% → −11.7% |

The middle half of the trials lies within about 5% of the median. All of the gain from main to now is outside of it: 12% to 25%.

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
| 5 and 8 | Measured together, run 51742233286 | 0% to +4.7% | 3 of 8 | 3% to 5% less processor time for a request in all four jobs |

Steps 1 to 5 are runs 51722467452 and 51724652952, step 6 is 51733582808, step 7 is 51736789271 and step 8 is 51738872561.

Not tried: a worker that takes connections itself. It has to wait for a connection and for the events of sockets at once. That needs `poll`, so unsafe code or a new dependency.

## What is left

A request costs KScript less processor time than Go: 47 against 59 µs on the Xeon 8573C, 91 against 119 on the EPYC 7763. But 40 and 75 of these are on the one worker, which is hardly ever idle (0.05 sleeps for a request). Go spreads its work over four processors. So the rest of the way is fewer instructions in the worker, 183,262 for `/health` on x64, and a system that is quicker at closing a connection. The first was not part of this work.

## Other loads

| Load | Result |
| --- | --- |
| One client, one worker | Built app −35.0% to 0% → **+8.1% to +29.5%** to Go. `kscript run` −36.3% to −3.0% → **+7.2% to +25.1%**. Each of the 8 trials in 12 jobs beats Go |
| Four workers, eight clients | Built app −9.7% to +3.0% → −6.6% to +9.1% to Go. `kscript run` −13.4% to −1.7% → −11.3% to +3.5% |
| Bodies, long replies, WebSockets, slow clients | LOADS |

## Limits

All time limits, limits for an address and the memory budget are as before. `slow` and `waiting` clients still end at the same moment while the reactor sleeps: two tests for it were written before the first change. A silent client costs the accept thread 50 µs at most, and only while a worker rests.

## Size

| Linux x64 command, musl | Bytes |
| --- | ---: |
| Main `7805aa90` | 4,096,472 |
| With all steps | 4,102,456 |
| With the sources of the host packed | 3,937,656 |

4,032 of the 5,984 bytes were the text of `sockets.rs` and `system.rs`, which the command carried unpacked for `kscript build`. They are now packed as the other sources are, which takes 158,816 bytes out of it altogether.

## Checks

| Check | Result |
| --- | --- |
| Unit tests `sockets:: system:: memory::`, macOS arm64 | 156 passed, REPEAT |
| Integration tests `io:: sockets:: echo:: service_workers:: mcp_http:: memory:: budgets:: host_guards:: connect:: native_` | 85 passed with the features of CI, 36 without |
| Windows | Not run by hand |
