# A `Self` result is believed only from a package that may read rows

Milestone: 0.25.x hardening of models with a hidden field (design owner's ruling of 2 January).

## Changed

⚠️ At a `Self`, `Self?` or `list<Self>` result, a hidden field is taken from the value as it stands only when the function's package holds the `service` right. From any other function, a project's own files included, it has to hold a hidden value already.

The failure names the hidden field and says how to grant the right. No `catch` takes it.

## Checks

- `tests/model_visibility.rs` `a_result_without_the_right_takes_no_hidden_field_from_data`.
- Tests whose library returns rows make it a local package with the right.

## Not done

- A built program says `KS_HIDDEN` without the message that names the field and the right.
- `private set` on a model, and the checks of first-party libraries in `kscript-libraries`.
