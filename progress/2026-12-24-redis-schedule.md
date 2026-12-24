# `kscript schedule`, and Redis in the libraries

- `kscript schedule [WORDS]` runs the project's `schedule.kscript` as an ordinary run and starts it again after each round (`src/schedule.rs`, developer command only). Rules: [docs/scheduling.md](../docs/scheduling.md#what-the-command-does).
- `kscript make schedule` needs no name and writes that file. The old template, a function that says whether an hour has passed, is gone.
- Tests: `tests/schedule.rs` with words, exit codes, a changed file, a later failure, and Ctrl-C and SIGTERM on Linux and macOS. Not covered: Ctrl-C on Windows.
- In kscript-libraries on the same branch name: `kscript/redis` 0.2.0 with passwords, TLS and host names, jobs and shared state in Redis or Valkey, `schedule.run`, and `kscript-services check`. The language did not change for them, and `hostRedisRead` stays as it is.
- Left for the catalogue raise: `docs/redis.md`, `tests/connect.rs` and the Redis reads in `parallel` tests still describe `kscript/redis` 0.1.

## Security and correctness review

Tried with programs of its own: 12 crashes of Redis with `appendfsync always` and 372 killed providers under 12,002 accepted jobs, a fenced counter and a limit; two real `kscript schedule` beside each other for 18 minutes; hostile, slow, full and read-only servers. No job was lost or ran after its acknowledgement, no tick was missed or used twice, no lock was held twice and no limit was passed.

| Found and fixed in kscript-libraries | Test |
| --- | --- |
| A full Redis let nobody take, retry or stop jobs, nor connect again, so the queue could never empty | `tests/redis.py`, `DRAIN` |
| A hostile server could make the provider use 2.7 GB with one reply | `a_reply_of_many_lines_has_a_limit_too` |
| What a server sent too much became the answer to the next call | `a_reply_is_read_by_its_lengths` |
| On Redis 6.2 a read-only or full server inside a script was `storage`, and the connection to an old primary was kept | `an_error_of_the_server_becomes_a_code` |
| A missing right that only the script needs was `storage` instead of `permission` | the same, and `tests/redis.py` |
| A wait for a lock and a silent server together took up to 6 seconds, longer than the host waits | `a_wait_for_a_lock_leaves_no_time_for_a_silent_server` |
| `valkey://` and `valkeys://` were refused | `an_address_says_where_and_who` |
| The systemd unit had no `RestartSec`: systemd gives up on it after five quick ends | Documentation only |

| Found and fixed here | Test |
| --- | --- |
| `kscript --verify-libraries` refused every catalogue with the new `kscript/redis`, so the installer and `tools/dist.py` would have too. It has no host call left, so it needs no review | `a_redis_library_needs_a_review_only_for_host_calls_of_its_own` |
| `tests/connect.rs` expected `kscript/redis` to use `--connect`, and failed on the new package | The same test, which now passes with the pinned and the new catalogue |

A `shared.put` that failed once while the work was built is the documented `limit`: one write pushes out at most about 8,000 values, in a file as in Redis, and a later try succeeds.
