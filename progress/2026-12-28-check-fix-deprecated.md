# `check --fix` and deprecated functions (01-117, 14-101)

`kscript check FILE --fix` now writes the replacement named by `@deprecated(use: name)` for a function that only forwards to it. The conditions are in [documentation comments and attributes](../docs/language.md).

Checked: `cargo test --test it -- doc_attributes:: lint:: mistakes::` with the developer features, clippy with and without them, and Branch tests.

Not covered, and left as suggestions: methods, generic functions, functions with guards or add-ons, names from an import list, and every other body.
