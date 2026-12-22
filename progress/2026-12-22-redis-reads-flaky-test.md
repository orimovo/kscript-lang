# Redis reads: a test took an empty connection for a write

**22 December · plan step 11 (tests and one line of docs, no runtime change).** `redis_reads_agree_on_every_backend_and_need_the_same_grant` failed once on Ubuntu CI ([run](https://github.com/orimovo/kscript-lang/actions/runs/51180712941)). A failing block stops its helpers. One stopped after it connects and before it writes closes a connection that carried no bytes, and the test required `PING` in every connection.

| Checked | Result |
| --- | --- |
| Executor unchanged, last entry delayed by a loop so its read meets the failure (macOS arm64, debug, VM) | 72 of 600 runs recorded one empty connection. Every other connection was the exact `PING` request |
| Default timing, same machine | 0 of 6,300 runs |
| CI log | Does not show what was recorded, so the cause there is inferred |

The tests now accept the exact bytes of a listed read, or none, where they accepted anything containing `PING` or `GET`. `a_failure_is_the_first_in_the_order_written` had the same fault. New: `a_helper_stopped_before_it_writes_sends_nothing`.
