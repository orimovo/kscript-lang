# `->set` and `->merge` on a struct or a model's row

Milestone: the one write path (B-4), a model's row first. Rule: language.md, Writing a field.

The rule, ruled by the design owner: a write never loses a key without a word. A model's row takes no new key. A struct or an interface takes none where the result is kept as the type (own line or assigned back), and is a plain map elsewhere. A shape that the compiler makes keeps the key. A block of settings is as before.

Before, on a value typed as a struct or a model, `->set("age", "old")` and `->set("nope", 1)` were accepted. `save` then refused the wrong type, and wrote the row without the unknown field.

Changed:

- A name written in the call is a field (`KS_FIELD` at `check`), in a chain too. A value of a known wrong type is refused at `check`.
- An untyped value for a written name is checked before the write. A `try` or a `catch Type` takes the failure.
- A computed name, or a map from elsewhere, that names no field is refused with `KS_FIELD` before the write. A `try` or a `catch Type` takes it.
- Gap B-4 is closed. The two wrong-on-purpose samples are now refused by `check`, with other words than C# (B-15).

Open: a computed name with a value of the wrong type is refused where the row is next checked, not at the write. A constant as the name is checked when it runs. Rules between fields are not checked at the write.

Check: `cargo test --locked --features host --test it -- field_writes model_visibility`.
