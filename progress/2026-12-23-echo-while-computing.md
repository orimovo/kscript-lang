# A printed line does not wait for the work after it

**23 December.** Part of the live output of `echo` (#268). The first line went out at once, but one printed right after it waited for 8 KiB, a host call or the end. The poll that checks the deadline every 1,024 steps now writes what has waited 50 ms, on the VM, `--fast` and `--native`.

A single long operation has no such poll, so a line can still wait for that one.

Run `cargo test --locked --features host,fast-build --test echo`.
