# What settles a timed job stays in the worker

Follow-up to the job time limit, from its review.

## What changed

- The worker's own file gives `hostRunning` the job's name and, on a second line, what settles the attempt. Only the first line is logged, and nothing is written to the store for it. An older pairing of KScript and `kscript/worker` leaves the job to its lease.
- `--max-time` takes a number of at least 1, by name or in its place.
- The SIGINT and SIGTERM handler of a built worker keeps `errno`. The Windows handler ignores a failed write instead of panicking.
- The guide says that `failed` has no time limit of its own.

## Checks

`cargo test --features host,mcp,fmt,lsp,debug,ide,fast-build --test it -- worker:: schedule::`, `python3 -B tools/check.py` and clippy. In kscript-libraries, `worker_command.py` on SQLite, PostgreSQL and Redis on Linux x64.

## Not verified

The handlers on macOS and Windows.
