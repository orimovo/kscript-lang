# `kscript lib update --global`

Moves user-wide tools to the releases of the installed catalogue. Rules: [packages](../docs/packages.md#your-user-wide-tools).

A project's version pin does not choose the release for it.

Checked on macOS: the `library_updates` and `versions` tests. Other systems and the rest of the tests are left to CI.
