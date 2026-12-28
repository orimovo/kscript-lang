# What a test starts has `--read-computer` too

With `kscript test --read-computer`, `test.run`, `test.cli(["run", ..])` and a built program run with `test.exec` still gave `KS_GRANT`. The child that `test.run` starts had its own flag overwritten, and the other two never got it. A test of a library still gets none.

Check: `cargo test --test it test_abilities::what_a_test_starts`, which covers the four ways with the right, without it, beside `--app-data`, and in a library.
