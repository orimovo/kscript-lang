# A model library gets checked records

`kscript/orm` had to work around seven gaps. The compiler closes them. Rules: [query fields](../docs/language.md#query-fields), [catch](../docs/language.md#catchable-typed-boundary), [security](../docs/security.md#records-given-to-a-model-library).

| Before | Now |
| --- | --- |
| `Note->add({id: 7, title: "x"})` and `Note->add(note)` were `KS_ARGUMENT` | `Self` and `Self.Partial` take one record, checked as strictly as named fields |
| `rule starts < ends` did not run | Every rule runs before the library's code |
| A bad value stopped the program, naming no field | `catch Type` gets `err.errors` with path, code and type |
| `with([.books.notes])` was `KS_TYPE` "Incompatible refinement base" | `list<Self.Path>` receives each relation. `Self.Field` says it takes one level |
| `= null` looked like no default | `FieldType` may declare `hasDefault?: bool` |
| A default from `with [Struct]` did not reach the library | It does |
| `Paged<Self>` was `KS_TYPE` | A result may hold the caller's records in a generic record |

| ⚠️ Changed for programs that ran before | |
| --- | --- |
| A record given by name that breaks a rule between fields | `KS_REFINEMENT`, also in `where(starts: 5, ends: 2)` |
| `catch Type` or a bare `catch` after such a call | Catches a failed record or `Self` result, with or without a type on the binding. It stopped the program before |
| A field of a composed struct with a default | Can be left out, and the library gets its default |
| A field two composed structs give | Reaches the library's `field` once, not twice |
| Untyped data for `Self.Partial` | `KS_TYPE` instead of `KS_ARGUMENT` |
| A misspelt parameter beside a record or after other parameters | `KS_LABEL` instead of `KS_ARGUMENT` |
| A `hidden list<Pin>` field, parameter or constructor argument | Works. It stopped with `KS_TYPE` for every list |

| Found in review | Result |
| --- | --- |
| Another struct's value set the model's `private` field through `Self.Partial` | Fixed: `KS_PRIVATE` in every file |
| Arguments by name set another file's `private` field, in 0.16.0 too | ⚠️ Open: closing it breaks old calls. [Security](../docs/security.md#records-given-to-a-model-library) |

| Not built | Why |
| --- | --- |
| Checking `update(4, ends: 2)` against the stored row | The compiler does not know the row |
| One record plus a named field that replaces part of it | Refused for now |
| `Self` inside a generic parameter, filters on a deeper level | Not needed yet |

Checks: `cargo test --locked --features host --test it -- model_records:: model_paths:: queries::` on the VM and as built programs. The editor cases need `--features host,ide`.
