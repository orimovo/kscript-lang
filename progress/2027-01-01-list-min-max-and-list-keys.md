# List `min` and `max`, and a list as a sort key

Gaps R-8 and R-9 of the converted C# samples, decided by the design owner on 1 January 2027. The rule is in [collections](../docs/collections.md#filter-sort-and-summarise).

- `->max()` and `->min()` take the item that `sortBy(key, descending)` or `sortBy(key)` would put first, in one pass (`#best` in `src/values.rs`). Without a key each item is its own.
- A list key is compared item by item (`order_keys`). `<` on lists is unchanged.
- Keys with no order were told as "Execution failed". The message now names both types and what to write, on the VM and in a built program. The code stays `KS_TYPE`, and the place is the call.

A number keeps its own `min(other)` and `max(other)`. On a receiver typed `any`, `->max(x)` means the list method only when `x` is known to be a function. A function held in an `any` binding is not known, so give the receiver a list type.

Checks: `cargo test --locked --features host,ide,fast-build --test it -- list_order::` (VM and built program, spans, completion), `python3 -B tools/check.py`. Growth cases: `list.max`, `list.min` and `list.sortBy list key` in `benchmarks/growth/cases.py`.
