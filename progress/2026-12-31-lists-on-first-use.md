# A command fetches the lists that the computer lacks

A computer with only the binary, such as a new CI runner or the build stage of an image, could not use a line without `path`: it stopped with `KS_CATALOG` and asked for `kscript lib get`.

A command that may download now fetches the signed lists first when the computer has none, with the code of `lib get`. It fails closed, `--offline` forbids it, and it never moves a computer to newer lists.

Check: `python3 -B tests/signed_catalogue.py ListsOnFirstUse`.

Not checked: an image of `server.recipe`, which takes a released `kscript`, so it can be tried only after a release.

For the release notes: on the release candidate, build the image of `server.recipe` for a `make app` project. Only the download of the released `kscript` is new in that step.
