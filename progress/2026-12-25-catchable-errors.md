# Errors: faults, defaults, families and two errors of one name

| Row | A person can now | Test |
| --- | --- | --- |
| 01-051, 14-130 | `catch Math`, `Index`, `Key` and `Null` take a division by zero or an overflow, a bad index, a missing key and null | `tests/caught_mistakes.rs` |
| 01-043 | Give an `error` its message and field values in the declaration | `an_error_has_its_own_message_and_field_values` |
| 01-044, 14-122 | `error FileGone extends Storage`; `catch Storage` takes it too. `catch IO` takes `FileNotFound` and `FileExists` | `a_catch_of_a_parent_takes_its_children`, `io_takes_every_failure_of_a_file` |

`catch Name` goes by the declaration that the file sees, not by the name. Before, a program's own `error GiveUp` was taken by a package's `catch GiveUp`. A map that no declaration made has only its name. Tests: `a_catch_takes_the_declared_error_not_its_name` and `an_imported_error_and_its_children_are_taken_by_the_import`, in the VM, as a built program and as native code.

Changes that someone can notice:

- Only a `catch` that names such a mistake takes it. A bare `catch` and `catch err` let it end the program, as before.
- A project cannot declare `error Math`, `Index`, `Key` or `Null` (`KS_NAME`).
- A `catch` of a declared name no longer takes another declaration of that name.
