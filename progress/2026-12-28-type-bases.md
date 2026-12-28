# Checked types on money, lists, emails and own types

A `type` is made on `float`, `money`, `duration`, `email`, `uuid`, a list or another such type, besides `int`, `string` and `handle` (parity 02-087). `min` and `max` are written as values of the base, and count the items of a list. A type made on a hidden type is hidden. Help, `describe`, `T.schema` and route tables write the bounds; JSON Schema has no keyword for a bound of money or time.

Checks: `cargo test --all-features --test it -- refinement_bases:: refinements:: named_routes::`.
Gaps: a list type cannot be a parameter of `main`; a named bound stays a whole number; a route table gives no schema for a money type.
