# The orm accepts only declared, visible fields from data

The compiler refuses, for a model library:

| Given | Result |
| --- | --- |
| ⚠️ Another struct's value that holds a `hidden` or `private` field of the model, to `Self`, `Self.New` or `Self.Partial` | `KS_HIDDEN` or `KS_PRIVATE` while compiling |
| ⚠️ A `map`, `any`, parsed text or another struct as a model with a `hidden` field | `KS_HIDDEN`, while compiling for a struct |
| ⚠️ Text or `any` for a column | `KS_TYPE` while compiling |
| ⚠️ A `hidden` field as a member of an enum given for a column | `KS_HIDDEN` while compiling |
| ⚠️ A `hidden` name in the model's `Field` type, also decoded from text | Not a member: `KS_ENUM` |

| ⚠️ A write that chooses a `hidden` or `private` field through an untyped value | The value is no longer the model |
| ⚠️ A hook of a model with a `hidden` field whose parameter is the model | `KS_HIDDEN` while compiling. It takes a `map` |

Unchanged: conditions, field words, named fields, a `{...}` written at the call and the model's own values. An enum of the model's fields is the closed list for a column that a visitor chooses.

Checked: `cargo test --test it -- model_visibility model_ orm sample docs_ diagnostics queries completion codes test_abilities make_fields` with the local catalogue.

Gaps:

- A `null` from data for a nullable `hidden` field cannot be told from a stored one.
- The library tests and the orm's own run-time check are a change in kscript-libraries.
