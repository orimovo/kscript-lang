# Errors: faults, defaults, families and two errors of one name

| Row | A person can now | Test |
| --- | --- | --- |
| 01-051, 14-130 | `catch Math` and `catch Index` take a division by zero, an overflow, a bad index and a missing key | `tests/faults.rs` |
| 01-043 | Give an `error` its message and field values in the declaration | `an_error_has_its_own_message_and_field_values` |
| 01-044, 14-122 | `error FileGone extends Storage`; `catch Storage` takes it too | `a_catch_of_a_parent_takes_its_children` |

`catch Name` goes by the declaration that the file sees, not by the name. Before, a program's own `error GiveUp` was taken by a package's `catch GiveUp`. A map that no declaration made has only its name. Tests: `a_catch_takes_the_declared_error_not_its_name` and `an_imported_error_and_its_children_are_taken_by_the_import`, in the VM, as a built program and as native code.

Changes that someone can notice:

- A bare `catch` and `catch err` now take the faults above, which ended the program before.
- A project cannot declare `error Math` or `error Index` (`KS_DUPLICATE`).
- A `catch` of a declared name no longer takes another declaration of that name.
