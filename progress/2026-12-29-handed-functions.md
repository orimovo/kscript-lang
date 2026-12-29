# A function is not handed on to a package with handlers

A package without `handlers` can no longer pass a function, also inside a list, a typed map or a record, to a package that has them, unless it is written at that call. Test: `own_program::a_package_without_handlers_hands_no_function_on`. [What still passes](../docs/processes.md#a-librarys-own-program).

Not checked: contract methods and function values of a package with `handlers`, Windows and macOS.
