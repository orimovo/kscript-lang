# `lib update` moves each line in its own form

`lib update` skipped a line without `path` with `elsewhere`, and took its versions only from the installed release.

- It fetches the newest signed lists with the checks of `kscript update`. With `--offline` or no network it uses the newest list this computer has taken and says which.
- A line without `path` gets the version, digest and size of the list, and the package goes into the store. A path line moves as before, to the listed version where that is newer.
- New `reason`s of a kept library: `kscript` and `download`. `elsewhere` is only a path the user chose.
- `--global` is unchanged.

Check: `cargo test --features host,ide,fast-build --bin kscript -- updating` with `KSCRIPT_CATALOG` set. It covers both forms, a mixed project, no network, a withdrawn version, one for a newer KScript, a program that would not compile, and a stop at both points of the change.

Tried by hand on 31 December with a local build against `catalog/1391.1`: a line without `path` moved to the listed version and its new shared package was added as a line without `path`.

Not done here: `lib add`, `make app` and `lib vendor --undo` keeping the project's form.
