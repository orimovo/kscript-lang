# The orm accepts only declared, visible fields from data

The compiler refuses, for a model library:

| Given | Result |
| --- | --- |
| ⚠️ Another struct's value that holds a `hidden` or `private` field of the model, to `Self`, `Self.New` or `Self.Partial` | `KS_HIDDEN` or `KS_PRIVATE` while compiling |
| ⚠️ A `map` or `any` given whole, with a plain value for a `hidden` field | `KS_HIDDEN` when it runs |
| ⚠️ Text or `any` for a column | `KS_TYPE` while compiling |
| ⚠️ A `hidden` column, also as a word or an enum member | `KS_HIDDEN` while compiling |

Unchanged: conditions, field words, named fields, a `{...}` written at the call and the model's own values. An enum of the model's fields is the closed list for a column that a visitor chooses.

Checked: `cargo test --test it -- model_visibility model_ orm sample docs_ diagnostics queries completion codes test_abilities make_fields` with the local catalogue.

Gaps:

- A struct with every field of the model, first assigned to the model's type, is a value of the model.
- The library tests and the orm's own run-time check are a change in kscript-libraries.
