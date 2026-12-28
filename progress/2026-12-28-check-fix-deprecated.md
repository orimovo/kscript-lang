# `check --fix` and deprecated functions (01-117, 14-101)

`kscript check FILE --fix` now writes the replacement named by `@deprecated(use: name)` where nothing can change. The conditions are in [documentation comments and attributes](../docs/language.md).

Checked: `cargo test --test it -- doc_attributes:: lint:: mistakes::` with the developer features, clippy with and without them, and Branch tests.

Not covered: methods, functions with generics, and a single file where either name is used as a value.
