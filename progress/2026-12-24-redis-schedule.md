# `kscript schedule`, and Redis in the libraries

- `kscript schedule [WORDS]` runs the project's `schedule.kscript` as an ordinary run and starts it again after each round (`src/schedule.rs`, developer command only). Rules: [docs/scheduling.md](../docs/scheduling.md#what-the-command-does).
- `kscript make schedule` needs no name and writes that file. The old template, a function that says whether an hour has passed, is gone.
- Tests: `tests/schedule.rs` with words, exit codes, a changed file, a later failure, and Ctrl-C and SIGTERM on Linux and macOS. Not covered: Ctrl-C on Windows.
- In kscript-libraries on the same branch name: `kscript/redis` 0.2.0 with passwords, TLS and host names, jobs and shared state in Redis or Valkey, `schedule.run`, and `kscript-services check`. The language did not change for them, and `hostRedisRead` stays as it is.
- Left for the catalogue raise: `docs/redis.md`, `tests/connect.rs` and the Redis reads in `parallel` tests still describe `kscript/redis` 0.1.
