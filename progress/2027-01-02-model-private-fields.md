# A model takes no private field from a struct

## Changed

⚠️ A model of a library that keeps records is refused with `KS_PRIVATE` while compiling when a struct that it composes marks a field `private` or `private set`. Write the field on the model without a mark. A struct that is no model keeps its marks.

## Checks

- `tests/model_records.rs` `a_model_takes_no_private_field_from_a_struct`, with a struct of the same file, of another file and through a second struct.
- The tests of `model_records`, `model_filters`, `model_paths` and `model_visibility` pass. Their cases that gave a model a private field now use a hidden field, or expect the refusal.

## Not checked

- macOS, Windows and musl.
- The compiler still holds the rules for a private field of a record. No program reaches them until a model can declare one.
