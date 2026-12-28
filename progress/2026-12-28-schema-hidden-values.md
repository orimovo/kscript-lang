# `T.schema` lists no value of what is hidden

A field that is hidden, or whose type is, gets no `enum` in `T.schema`, as `describe` lists no `oneOf` or `not` values of a hidden type.

Checks: `cargo test --all-features --test it -- language::a_schema_lists`.
