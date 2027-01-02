# A model declares `private set` fields

Milestone: 0.25.x, design owner's ruling of 2 January.

## Changed

- `name: private set T` on a model. Only the model's file names it in a literal, a write, `create` or `update`; `create` from another file takes the default; anything reads it.
- A row that a package with the `service` right returns keeps it. Data, and a library without the right, never set it.
- ⚠️ Breaking, for the release note: `update(id, ..)` and `create(..)` refuse by name a private field of another file, which they accepted.
- A plain `private` field on a model is refused, naming `private set` and `hidden`.

## Checks

`tests/model_private_set.rs`.

## Not done

- `->set` of a `private set` field in the model's own file gives a plain map, as on a struct, and does not pass as the model again. Write the field: `user.admin = true`.
- A filter by named fields, such as `where(admin: true)`, from another file is refused for now, as it takes `Self.Partial` as a write does. The message names `.admin == true`. Splitting the two follows as its own change.
- The checks of first-party libraries in `kscript-libraries`.

A `FieldType` that declares `setPrivately?: bool` is told of a `private set`
field, as for `hidden`. `kscript/ai` uses both to refuse such a block
(kscript-libraries#600). Check:
`cargo test --test it -- a_field_type_that_asks_learns_of_private_set`.
