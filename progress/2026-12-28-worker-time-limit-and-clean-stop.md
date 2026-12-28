# A job's time limit, `failed`, and a worker that stops cleanly

Parity rows 10-044, 14-135, 10-047, 10-064, 10-101, 10-102 and 10-082. The library half is in kscript-libraries: `kscript/job` 0.2.0-rc.16, `kscript/queue` 0.2.0-rc.14 and `kscript/worker` 0.2.0-rc.11. They use no new host operation, so they compile with the newest release, which runs jobs as before.

## What changed

- `job X(queues: [Q], timeout: 30s)`: the worker's own file calls `hostRunning` around the handler. A run that ends for lack of time is settled in a turn of its own, as a failed try with the reason `timeout`. The held job is written down in the store for it.
- `fn failed(item: X, why: queue.Reason)` in a job block.
- A built worker notes SIGINT, SIGTERM and Ctrl-C and ends after its job (`meter::stop`, unsafe code that needs the independent review of `meter`). Its provider gets a process group of its own. It goes on after a failed turn that is not its first.
- `--max-time SECONDS` on both workers. `kscript worker` takes up changed files between two jobs.
- `kscript make schedule --every`.
- `kscript queue --env` with `--service local` is refused before any file is made. `schedule` and `--workers` say the unused queue name once.

## Checks

- `cargo test --features host,mcp,fmt,lsp,debug,ide,fast-build --test it -- worker:: schedule:: local_service:: make::`: one setup failure in `local_service::production_gets_none_wherever_its_name_stands` under parallel load, which passed alone.
- `python3 -B tools/check.py`.
- In kscript-libraries, on SQLite on Linux x64: `worker_command.py` without its `--service local` part (it needs an installed release), `job_blocks.py`, `workers.py`, `worker_deaths.py`, `schedule.py` and `queue_insight.py`.
- A `--native` worker was built and run by hand.

## Not verified

- macOS, Windows, PostgreSQL and Redis.
- The size of built programs: the signal handler is in every built runtime with a host.
- A job whose time ends while its provider is in a call.
