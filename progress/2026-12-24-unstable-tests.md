# Three unstable tests

24 December. They failed on code that had passed before, and put pull requests out of the merge queue.

| Test | Cause | Change |
| --- | --- | --- |
| `process::locked_vm_and_standalone_run_only_the_granted_program_with_bounded_io`, macOS | Two programs start at the same moment. macOS makes a pipe and marks it private in two steps, so one program can hold the output pipe of the other until it ends | The case with a program that stays behind writes to files on every system, as it did on Windows |
| `debug::optional_debug_adapter_requires_development`, Linux with `cargo test` | The test copied a program and started it. Another thread that started a program in between held the copy open for writing, and Linux refuses to run such a file | `support::copy_program` lets another process write the copy. Every test that copies a program uses it |
| `sockets::tests::heads::a_stalled_head_does_not_hold_up_a_complete_one` | It allows 500 ms on a busy runner | Runs with nothing else, like its two neighbours in `.config/nextest.toml` |

**Measured on macOS:** 1,012 pairs of programs started together, each child looking for a pipe that nobody gave it. 29 children held one.

**Open:** the same can happen in the product on macOS when two threads start a program. It changes the host, so it goes with a security review in a change of its own.
