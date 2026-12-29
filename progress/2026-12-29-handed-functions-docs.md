# The rule for a function taken as a value is written down

[Processes](../docs/processes.md#a-librarys-own-program) now says that a package without `handlers` cannot take, as a value, a function of a package with them when a parameter of it could hold a function. Test, already there: `own_program::a_package_without_handlers_hands_no_function_on`. The planned lockless wording for `docs/packages.md` is not needed since the lock was simplified.
