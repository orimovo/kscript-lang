# Keep a library in the project

30 December 2026. `kscript lib vendor` moves a library of a line without `path` into `libraries/` in the form that `lib add` writes, and `--undo` moves it back ([rules](../docs/packages.md#keep-a-library-in-the-project)). `lib list` says where each first-party library is.

Checks: `cargo test --locked --features host,ide,fast-build --bin kscript -- vendoring`.

Still to do: `lib add` and `lib update` do not use the store or the packages list. The message of a production build names one missing library, not all.

Run once against the release `catalog/1377.1` with a build that has the publisher's key: `lib get`, `check`, `lib vendor` of `kscript/html` and `kscript/json`, commit, a clone with `core.autocrlf=true` on Linux, `lib vendor --undo` with an empty store, `check --offline`. The vendored files kept their bytes. It found that `--undo` could not get the lists on such a computer, which is fixed. A stopped `--undo` is now ended or taken back by the next `lib` command.

Gaps: a CRLF `kscript.json` reports `KS_LOCK_DRIFT`, which it does without this change too. Windows and macOS were not run.
