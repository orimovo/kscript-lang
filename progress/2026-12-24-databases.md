# Models that save, filter and join by themselves

What `kscript/orm` 0.1.0-rc.20 needs from the compiler. Rules: [query fields](../docs/language.md#query-fields), [conditions](../docs/language.md#conditions), [new records](../docs/language.md#a-record-before-it-is-saved), [security](../docs/security.md#records-given-to-a-model-library).

| Parity row | New in the compiler |
| --- | --- |
| 09-045 filters | `Self.Filter`: `Book->where(.pages > 300 and .title->startsWith("The"))`, checked against the model and given to the library as data |
| 09-002, 09-003 create, numbered IDs | `Self.New` and `enum Filled { Id }`: a record without what the database fills in |
| 09-027 rules between fields | A model block takes `rule` lines. A library that exports `rules` receives them as data |
| 09-075 the record a field points to | `orm.BelongsTo<Author>` is described like the other relations |
| 09-082 foreign keys | `FieldType.references` names the other table and key. `cascade` and `setNull` are ordinary flags of the library |

A verb called in a file that does not import its library, `shop.Book()->find(1)`, says which import is missing. It was "Model has no method find", or a message about argument labels.

⚠️ Fixed before release: `update(id, read: 500)` with `rule read <= pages` saved the row, then failed on reading it back, and no later read of that row worked. The compiler checks a rule only when a call names all its fields. The library now adds the rule to the `UPDATE` itself, with the stored value on the other side.

| ⚠️ Changed for programs that ran before | |
| --- | --- |
| None | `Self.Filter` and `Self.New` are new names. `rule a < b` in a block was a syntax error |

| Design said | Built | Why |
| --- | --- | --- |
| `create(values: Self)` | `create(values: Self.New)` | `Self` needs every field, so `create(title: "Dune")` would ask for the ID that the database makes |
| A failed save throws `Type` with 422 | `Validation` | `kscript/routes` answers 422 for `Validation` and 500 for `Type` |

| Not built | Why |
| --- | --- |
| A field compared with another field, `.starts < .ends` | Refused with a clear message. No row asks for it |
| Completion after `rule` in a model block | It works in a struct |

| Production CLI, measured by CI | main at `45845f40` | With this |
| --- | ---: | ---: |
| Linux musl | 2,845,088 | 2,877,856 (+32,768) |
| Linux glibc | 2,997,480 | ⚠️ 3,031,536 (+34,056), over the limit of 3,000,000 |

`perf/smaller-command` must be in main first. A local musl build with both is 2,577,120 bytes. A built program does not change.

Checks: `cargo test --locked --features host,ide --test it -- model_filters::` on the VM and as built programs. The library's own tests run on SQLite and PostgreSQL.
