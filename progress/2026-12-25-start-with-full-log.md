# A built service that cannot start ends, also when nobody reads its log

Unreleased, programs of `kscript build`; runtime change.

A built service whose port is in use wrote the reason straight to standard error. With a full pipe there, the write waited for ever and the program never ended. `kscript serve` ended with code 3.

| Stops because of | Before, nobody reads | Now |
| --- | --- | --- |
| Port in use | Never ends | Code 3 |
| Wrong rights or memory (`--memory 1MB`) | Never ends | Code 3 |
| A word it does not know | Never ends | Code 2 |

The line goes through the thread that writes the log, and the program waits at most a second for each stream. A program that is no service still waits for its reader, as every command does.

| Program, x64 musl | Before | After |
| --- | ---: | ---: |
| startup | 631,760 | 634,640 |
| blocks | 654,544 | 657,424 |
| imported | 747,792 | 750,000 |
| interpolate | 652,784 | 655,632 |
| aliases | 784,176 | 788,048 |
| types | 905,936 | 908,880 |

Built on macOS from `kscript emit-rust` with the flags of `src/backend.rs`. The limit is 1,100,000.

```sh
cargo test --locked --features host,debug,ide,mcp,fast-build --test it -- echo::a_service_that
```

The first test fails without the change (waited 60 seconds). The second reads both streams: all lines printed before the failure and the reason after them. Run on macOS arm64. Linux in CI; the first test needs Unix.

## Review

Read and tried by somebody who did not write it, on main with 354, macOS arm64, `--fast` and `--native`, 20 cases against the compiler of `7805aa90`. No fault found.

| Case | Before | Now |
| --- | --- | --- |
| Service, port taken, nobody reads | Still there after 8 seconds | Code 3 after about a second |
| Service or plain program, log closed | Crash: abort, or code 101 | Its own code, 2 or 3 |
| Service, reader comes after 0.4 seconds | The whole reason | The same |
| Plain program, reader comes after 3 seconds | The whole reason | The same |
| The same, started with the word `--serve` | The whole reason | Nothing: it ended after a second. Repaired later that day, with the test `a_program_that_is_no_service_waits_for_its_reader` |

A service refuses `--gc-stats` with `KS_GRANT`. So that case of the first test covers refused options, not the line with the statistics.
