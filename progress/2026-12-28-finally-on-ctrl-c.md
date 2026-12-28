# `finally` runs on Ctrl+C (parity 17-008)

28 December, branch `feat/fence-types` ([language](../docs/language.md#ctrlc)).

## Verified

- `tests/ctrl_c.rs` (Linux): script, built program and native build. Each `finally`
  runs and no `catch`; exit 130; the 5 s cap; a second signal; a program without a
  `finally` ends by the signal; a question and a `sleep` end for it and `finally`
  keeps its right to ask.
- Size and time: see [performance](../docs/performance.md).

- A program that `hostProcess` started does not outlive the run: the stop ends the wait
  for it, a program that `finally` starts has what is left of the time, and on Unix a
  second signal kills it.

## Not verified

- Windows: the console handler has never run. macOS is left to CI.

## Gaps

- SIGTERM and SIGHUP, sites, developer tool commands and a run whose environment has
  `steps` or `services` do not run `finally`.
- A `finally` that is running when the signal comes is stopped too.
- A `finally` that throws replaces the stop, and a `catch` can then take that error.
  The process still ends with 130, at the latest after 5 s.

## For the security review

`meter::stop` adds `unsafe` calls: `signal`, `alarm`, `_exit` on Unix and
`SetConsoleCtrlHandler` on Windows. The handlers set an atomic, start an alarm, call
`orphan::end` and end the process.
