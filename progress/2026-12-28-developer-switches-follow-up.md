# Follow-up to the developer switches

28 December. Low findings of the review of [the switches](2026-12-28-developer-switches.md), each with a test.

| Before | Now | Test |
| --- | --- | --- |
| `serve --locked` with `--with-worker` or `--with-scheduler` started a command without `--locked` | Refused | [dev_run.rs](../tests/dev_run.rs) |
| `--trace` wrote over any `.json` file, and through a link | Only a new name or an earlier trace, checked again before writing, and a new file takes the name | [dev_run.rs](../tests/dev_run.rs) |
| A killed `run --watch` left its program running | The watcher keeps a file locked, and the program ends when the lock goes | [dev_run.rs](../tests/dev_run.rs) |
| `serve` restarted the worker at each save | The worker takes a change up itself and is started again only if it ended | [worker.rs](../tests/worker.rs) |
| In an environment with services, both commands started before them and the migrations | They start after both | [managed_run.rs](../tests/managed_run.rs) |

Not run: macOS, Windows.
