# Sums and item updates of structs with operators

`->sum()` of a list of structs with a `plus` method adds them by it and is `null` for none. `+=`, `-=` and `*=` work on an item of a typed list through `plus`, `minus` and `times`, as they did on a variable (parity 02-095).

Checks: `cargo test --all-features --test it -- struct_operators::`.
Gaps: a struct field is never patched; an item of an untyped list or map has no known type, so it takes no struct operator.
