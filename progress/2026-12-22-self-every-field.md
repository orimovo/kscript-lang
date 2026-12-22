# `Self` means every field

| Change | Detail |
|---|---|
| `payload: Self` | A missing field is `KS_FIELD` at build time. Defaults are written into the map. `null` only for `T?` |
| `values: Self.Partial` | Some of the fields, what `Self` meant before. For query verbs |
| ⚠️ Libraries | `where` and `findBy` in `kscript/orm` need `Self.Partial`. An older compiler refuses that word |
| ⚠️ Hidden fields | `Self` hands them over still hidden. A job with one is refused at dispatch, where it used to store plain text. `kscript/mail` stops with `KS_HIDDEN` when a template prints one |
| Relations | Left out of the call, and a `Self` result or a method's `item: Self` may lack them. Data from outside may not. Reading one that is not there fails |
| `values?: Self`, `Self?`, a choice | Refused in the library with `KS_TYPE` |

[Rules](../docs/language.md#query-fields). Check: `cargo test --locked --all-features --test queries --test model_relations`.

Independent security review: nothing blocking. Its findings on relations and optional `Self` are fixed with regressions.

Known gap: a block with no fields declares no record, so a job without fields is still refused. A record that lacks a relation cannot be put in another checked struct, or written with `toJson(Struct)` when that struct derives the relation: both fail.
