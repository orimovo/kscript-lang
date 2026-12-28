# No program of the log.send function is left behind

A script that ends waits ten seconds for the log lines that wait. A program that the `log.send` function ran at that moment was left behind, with no time limit. Once the wait is over the program is now ended and no other one starts, in `run`, built and native programs, with and without `finally`.

Checks: `cargo test --all-features --test it -- log_send::`. The new test, three waiting lines of a four-second program each, failed before and passes.
