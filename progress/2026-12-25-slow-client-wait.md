# A slow reader is judged beside twelve that read

`a_slow_client_holds_no_worker` failed once in `package-macos` on `71d3d589` (the same commit passed on a second attempt): beside twelve unread replies of 12 MiB, a visitor waited more than 1 second.

## Is it the server's latest change?

No. The case's waits on one Mac (arm64, 15 processors), VM, site `main`, sixty tries of each compiler in turn. The longest wait beside the unread replies, per try, in ms:

| machine | compiler | median | p90 | max | tries over 1 s |
| --- | --- | --- | --- | --- | --- |
| load 7 to 10 | `71d3d589` | 3.35 | 4.56 | 5.39 | 0 |
| load 7 to 10 | `55283bd7` (before 388) | 3.56 | 4.26 | 5.21 | 0 |
| 30 busy loops | `71d3d589` | 356 | 908 | 1124 | 4 |
| 30 busy loops | `55283bd7` (before 388) | 420 | 895 | 1413 | 4 |

Only the first of the five waits is long (under load, median 464 ms against 1 to 3 ms for the other four): it is the work of the twelve replies themselves, not a held worker.

## Change

The case first takes the same visitor's wait beside twelve clients that read the file. The limit stays 1 second and is now on what the unread replies add to that wait. At most 1 second is forgiven.

The cap is needed. With a build that hands every reply back to its worker (`if true ||` in `Sockets::reply`), the wait beside readers was 5.7 s and beside unread replies 5.7 s: without the cap the difference passes. With it the case fails.

The other two holds (unfinished head, unfinished body) are unchanged.

## Checks

The new case, `--only a_slow_client_holds_no_worker` in a loop on the VM target.

Same build (`71d3d589`), 30 busy loops, old and new case in turn:

| case | failed |
| --- | --- |
| old, `serving() < 1` | 2 of 60 |
| new | 0 of 60 |

The new case against the broken build above failed 2 of 2 tries, on the wait itself. `python3 -B tools/check.py` passed.

## Open

- Not run on the hosted macOS runner, Linux or Windows: the branch's runs do that.
- Preparing twelve 12 MiB replies takes up to 1.4 s on a busy machine, before and after 388. Not looked into.
