# Two waits of the server that a visitor could lose

Unreleased, every profile that serves; runtime change, security-relevant. Two tests had failed once each on GitHub. Both had found a fault of the server.

| Test that failed | Order of events | Who loses what | Now |
| --- | --- | --- | --- |
| `a_client_does_not_pay_for_time_the_host_did_not_read` | Memory for requests is short, so one body is read at a time. Its client is silent for more than 100 ms and loses its turn. Workers are slow, so the host reads nobody. From then on the client paid for that time, and after a second it had a 408 | A visitor with a slow or distant connection who sends a body while the server is busy. A WebSocket message the same way, with close code 1013 | Time in which the host leaves its bytes unread is not the client's, also after a lost turn |
| `a_service_goes_on_when_nobody_reads_its_log` | `kscript serve` writes its address, the pipe of standard error fills up, and the second line at the start waits for it with no end. Every worker waits for the same place | Everybody: the service has a port and never answers. It takes a pipe that others fill too, because the lines at the start are short | These lines go through the thread that writes the log |

The run on GitHub does not show why a client was silent on Windows. The rest was made to happen with a clock that the test moves.

**What still ends a client.** After a lost turn, bytes count as waiting only when there are 4 KiB of them or when they end the request or message. A few bytes do not keep a place, and nothing does once the room for turns is full. The 30 s, the 5 s for a body and all totals are as before.

| Also repaired, the same fault | Check in `src/sockets/tests/heads.rs` |
| --- | --- |
| A worker that looked at the clock during a pause of the host made part of the pause the client's | `a_pause_that_workers_see_ends_no_turn` |
| Up to 100 ms since the last look counted against a client when all room was full | `a_slow_pass_costs_a_client_nothing_when_there_is_no_room` |
| A pause of the host counted against the total time of a reply | `a_pause_of_the_host_cuts_no_reply` |

| Only the test | Why | Now |
| --- | --- | --- |
| `a_reply_is_sent_without_a_worker_and_keeps_its_place_until_then` | It expected a client that reads nothing to leave bytes with the host. macOS took all 4 MiB in 3 of 120 runs | Looks after each pass |
| `a_client_that_reads_nothing_gives_way_when_there_is_no_room` | The same, 2 of 60 runs | No pass sends anything |

Each repair was taken out again, and its test failed. With the old start lines, and a pause between them, the test from GitHub failed at the same check.

**Seen, not changed**

| Wait | What happens |
| --- | --- |
| Silence and an unfinished frame on a WebSocket | A pause of the host longer than the limit (300 s and 30 s, or a shorter one the app chose) closes the socket before the host reads what is there |
| A connection that waits for its address | A pause counts towards its 5 s. It gets 503 with `Retry-After`, and `a_parked_connection_past_its_time_is_not_let_in` wants that |
| A large body on its way into a file (`src/bodies.rs`) | Time that the disk takes counts against the client: 5 s and one more for each 16 KiB |
| Replies when room has been short for more than a second | Whoever is 100 ms behind gives way, which a distant client can be between two answers |
| A built service that cannot start, such as on a port in use, while its log is full | It writes its error straight to standard error, and does not end. Tried on macOS. `kscript serve` ends |

```sh
cargo test --locked --features host,debug,ide,mcp,fast-build --bin kscript sockets::
cargo test --locked --features host,debug,ide,mcp,fast-build --test it -- echo::
```

Run on macOS arm64. Linux and Windows only in CI. An independent security review is owed.
