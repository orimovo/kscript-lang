# Test abilities, second batch

Milestone 0. Owning rules: [docs/testing.md](../docs/testing.md). The pinned `kscript/process` 0.3.0 is in kscript-libraries.

- `process.start` with `wait`, `stop` and `kill`, under `--exec`. At most 8 run at once. All end with the run, and in a test with the case.
- A `kscript-services` built with `--features test-clock` takes the held time of a case for its SQLite files and its own reads. The test run writes the time to a file that only this user can open and names it to the provider. No release has the feature.

For a security review: the started programs outlive the call that made them; the clock file and variable.

## Left

| Item | State |
| --- | --- |
| A terminal for a started program | Needs pty calls, which are unsafe code. Not decided |
| The held time in a built program | Not built. A built program carries the shipped runtime, so this needs either test code in every build or a second set of runtimes in the developer CLI |
| PostgreSQL and Redis time in a provider | Their servers' clocks |
| `process.start` when `kscript` is killed outright | The program runs on, as with `process.run`. In a test it ends |

## Checked

Linux: a unit test of `start`, a script with all four calls, a shared value that expires when the case moves its clock, `--test it -- process test_ shell parallel_reads docs_drift`, clippy, `cargo test` of the services (378 passed).
