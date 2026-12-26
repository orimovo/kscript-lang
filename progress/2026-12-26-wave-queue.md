# Compiler wave: queue and cache

| Row | Change | Test |
| --- | --- | --- |
| 10-055 | Two `event` blocks of one name are `KS_DUPLICATE` at `check` | `tests/worker.rs` |
| 10-010 | `rates->forget()` and `rates->forget("GBP")` clear kept results in this process | `tests/add_on_slots.rs`, `src/slots/tests.rs` |
| 10-047 | `fn failed(item)` of a job runs once it is kept as failed, with the program's rights | `tests/worker.rs`, libraries `tests/worker_command.py` |
| 10-044, 14-135 | A handler has its queue's `lease` as its time under `kscript worker` and a built worker. It ends with `KS_TIMEOUT` and the worker goes on | `tests/worker.rs`, libraries `tests/worker_command.py` |
| 10-064, 10-101 | A built worker finishes its job on a signal, and goes on after a failure past the first round | `tests/worker.rs` |
| 10-102 | `--max-time SECONDS`. A worker at a terminal or beside `serve` takes up a saved change between two jobs | `tests/worker.rs` |
| 10-082 | `kscript make schedule --every 10m` | `tests/schedule.rs` |
| 10-067, 10-081, 15-085 | `kscript serve --with-worker` and `--with-scheduler`, while developing | `tests/worker.rs` |

The library half is on the `feat/wave-queue` branch of kscript-libraries. The compiler change for the time limit: only the generated file of `kscript worker` may call `hostRunning` without a library.
