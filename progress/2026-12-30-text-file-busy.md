# `local_service` tests no longer fail with "Text file busy"

The tests copied `kscript` inside the test process and then ran the copy. A
thread that started a program while the copy was open for writing handed the
open file to that child, and Linux does not run a file that is open for writing.
They now use `support::copy_program`, which writes through a process of its own.
`formatter` and `stylesheets` had the same copy in one case each.

Checked (Linux, four cores): `cargo test --test it local_service::`, 40 times:
17 runs failed with "Text file busy" before, none after.

`kscript test` with a fetched services program cannot meet the same race: the
one thread that writes the copy is the only one that starts programs at that
time, and the file is closed before it starts any.
