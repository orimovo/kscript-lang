# Test abilities, second batch

Milestone 0. Owning rules: [docs/testing.md](../docs/testing.md). The pinned `kscript/process` 0.3.0 is in kscript-libraries.

- `process.start` with `wait`, `stop` and `kill`, under `--exec`. At most 8 run at once. All end with the run, and in a test with the case. Only in the developer CLI, in `kscript run` without `--listen` and in tests: anywhere else it is `KS_START`, as nothing would end the program. `stop` and `kill` end the program and what it started, at once. What a finished one left in its group ends too (Unix).
- A `kscript-services` built with `--features test-clock` takes the held time of a case for its SQLite files and its own reads. The test run writes the time to a file that only this user can open and names it to the provider. No release has the feature.

- `kscript run` and `serve` start the programs of `process.run` and `process.start` under the guard of the test runner, so they end when `kscript` ends, also by a signal. Only in the developer CLI: a built program and the production CLI are as before. A program with `show` stays outside it. The guard gives its program a process group of its own, so Ctrl+C reaches `kscript`, and the program is then ended, not interrupted.

For a security review: the started programs outlive the call that made them, not the run; the clock file and variable.

## Left

| Item | State |
| --- | --- |
| A terminal for a started program | Left out: pty calls are unsafe code |
| The held time in a built program | Not built. A built program carries the shipped runtime, so this needs either test code in every build or a second set of runtimes in the developer CLI |
| PostgreSQL and Redis time in a provider | Their servers' clocks |
| `process.run` in a built program | Goes on after a signal, as before |

## Checked

Linux: a unit test of `start`, a script with all four calls, a shared value that expires when the case moves its clock, `--test it -- process test_ shell parallel_reads docs_drift`, clippy, `cargo test` of the services (378 passed).
