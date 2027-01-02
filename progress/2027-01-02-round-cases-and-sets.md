# Float `round(places)`, rows in a `@cases` sentence, and set operations on records

Rows C-3, C-4 and the quadratic list sets of the move.

- `x->round(places)` on a `float` gives a `float`, by the shortest digits that read back as `x`, half away from zero (ruled 2 January 2027). Past 15 places it is `x`. Below 0 it is `KS_ARGUMENT` where written as a literal, else `KS_OVERFLOW`, which `catch Math` takes.
- Against `math.round` of kscript/math: 371 values at 0 to 15 places, halves, negatives and large ones among them, 0 differ. The two part above 15 places, where `math.round` still rounds.
- `{}` in the `///` sentence of a `@cases` test is the row, as in the brackets of its name.
- `difference`, `intersect`, `union` and `common` look items up when both lists hold plain data: null, bool, numbers, text, and lists and maps of these. Before, anything but whole numbers alone or texts alone was compared pair by pair. A list with a typed, native or hidden value still is. Growth cases `list.difference maps` and `list.union maps` have order 1.07 to 1.09 on both backends.

## Checks

`cargo test --features ide,testing,host --test it -- round:: list_sets:: test_runner::`, `tools/growth.py --only '^list\.(difference|union|intersect|unique|common)' --backends fast,native`, clippy with all features and `tools/check.py`. Not measured: the size of the production build. The full suite is for CI.
