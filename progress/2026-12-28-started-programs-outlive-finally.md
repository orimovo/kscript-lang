# A program of the log.send function lives past a script with `finally`

With a `finally` in the script, a program that the `log.send` function started was killed when the script ended, without any Ctrl+C: it was tied to the one place that the end of a run empties (follow-up to parity 17-008). Started programs now have places of their own, which only a signal that ends the process empties, so a second Ctrl+C also ends every one of several.

Checks: `cargo test --all-features --test it -- log_send:: ctrl_c::` and `cargo test -p kscript-meter`. The new test in `tests/log_send.rs` failed before (exit -1) and passes.
Gap: Windows ties no started program, as before.
