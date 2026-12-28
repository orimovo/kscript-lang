# Ctrl+C under run --watch

28 December. `run --watch` ended its program as soon as Ctrl+C arrived, so a `finally` that was running was cut off.

The watcher now waits for the program for the time that a [stopped script](../docs/language.md#ctrlc) has; a second Ctrl+C still ends both at once. A program whose watcher is gone has five seconds too. A saved file ends the running program at once, as before.

Test: `ctrl_c_under_watch_lets_finally_finish` in [dev_run.rs](../tests/dev_run.rs), which fails without the change. All of it is in developer builds. Not run: macOS, Windows, a real terminal.
