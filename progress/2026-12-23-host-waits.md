# Waits of the host end in time

**23 December.** Follow-ups from the review of the connection host (#267).

| Changed | Check |
| --- | --- |
| A `send` without room ends with its run, and keeps the limit of its socket | `a_send_without_room_ends_with_its_run`, `a_socket_has_its_limit_after_a_wait_too` |
| Replies that wait for their file are counted by size, end in time and give way | `src/sockets/tests/heads.rs` |
| A request waits at most 5 s for a worker, whether the host is at rest or was paused | `a_host_at_rest_does_not_stretch_a_wait`, `a_pause_of_the_host_is_not_a_wait_for_a_worker` |
| When waits for memory hold all workers but one, the youngest leaves after a second, and only that one | `a_wait_for_memory_does_not_keep_the_last_worker`, `one_wait_for_memory_is_enough_to_free_a_worker`, `a_worker_is_only_asked_for_when_waits_for_memory_hold_them` |
| Deep calls take a sixteenth of the budget for all workers, 1 to 8 MiB each | `calls_without_end_fail_only_their_request` |

After failing deep calls, one `--native` worker with 16 MB keeps 4.4 MiB resident (before 11.1). Measured on Linux arm64 with glibc. In 128 MB, small requests beside greedy ones take at most 1.1 s (before 5.0).

Run `cargo test --locked --features host,fast-build --bin kscript --test memory`.
