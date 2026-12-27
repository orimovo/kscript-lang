# Easier locks

A run renews the lock after an edit of the project's own library, and `kscript lock` renews kscript.dev.lock too. Rules: [packages](../docs/packages.md#one-lock-for-a-project). This changes the decision of 24 December, that any change of a package needs `kscript lock`, for own libraries only.

A library folder inside an own library is not counted as own.

Checked on macOS: the `project_locks`, `packages`, `library_bundles` and `library_updates` tests.
