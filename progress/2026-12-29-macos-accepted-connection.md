# A program started on macOS held a client's connection

`provider_messages::a_site_serves_and_stops_while_its_provider_is_asked` failed now and then on macOS: one of 32 clients saw no end of its answer. A program that started while the host took a connection got that connection too, and kept it open. macOS cannot mark it private in one step ([rule](../docs/processes.md#programs-started-at-the-same-moment)).

`serve` and the HTTPS front now take a connection under the turn that program starts hold. A thread that waits for one waits without the turn, and accepts without blocking.

| Check | Result |
| --- | --- |
| `process::tests::a_program_started_as_a_connection_is_taken_does_not_hold_it` on a macOS 15 runner, plain `accept` | Fails: a connection is held |
| The same with the turn | Passes, 6 runs of 6. `provider_messages::` and `sockets::` pass 8 times |

Not covered: the listeners of `kscript mcp --http`, `kscript docs` and the test runner take connections as before.
