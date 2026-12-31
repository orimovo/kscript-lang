# `lib vendor --undo` leaves the project as it was

`lib vendor` then `--undo` left the `.gitattributes` line, and both wrote a `kscript.libs.lock` in a project that had none.

- `--undo` removes the line of a folder that is gone, and the file when nothing else is in it.
- A project without `kscript.libs.lock`, and no omitted label, gets none from either command.
- [Which command for what](../docs/packages.md#which-command-for-what), with the CI lines of a build and a daily bump.

Check: `cargo test --features host,ide,fast-build --bin kscript -- vendor_and_undo_leave_a_clean_project_as_it_was` compares every file of the project but `.kscript/`, byte for byte.

Limits: a `.gitattributes` without a last line end gets one, and a line `libraries/** -text` that you wrote yourself goes with the folder. An `--undo` killed right at its end can leave the line.
