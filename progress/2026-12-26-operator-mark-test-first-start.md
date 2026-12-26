# A test of the operator mark timed out on a busy Mac

| What | Detail |
| --- | --- |
| Symptom | `operator_mark::a_built_program_marks_no_provider` gave `KS_TIMEOUT` under load |
| Cause | macOS scans a new script before its first start, which took over 5 seconds. A call of a program waits 5 |
| Fix | The test starts its stand-in provider once during setup |

Check: `cargo test --test it -- operator_mark::`. Test only, no product code.
