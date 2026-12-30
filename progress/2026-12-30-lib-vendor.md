# Keep a library in the project

30 December 2026. `kscript lib vendor` moves a library of a line without `path` into `libraries/` in the form that `lib add` writes, and `--undo` moves it back ([rules](../docs/packages.md#keep-a-library-in-the-project)). `lib list` says where each first-party library is.

Checks: `cargo test --locked --features host,ide,fast-build --bin kscript -- vendoring`.

Still to do: `lib add` and `lib update` do not use the store or the packages list. The message of a production build names one missing library, not all.

Gaps: no release publishes packages yet, so `--undo` finds none outside the tests. A checkout on Windows with `core.autocrlf`, a build with the publisher's key and macOS were not run.
