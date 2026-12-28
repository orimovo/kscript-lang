# Completion for a set

After `->` on a `set<T>`, the editor offers `add`, `union`, `intersect`, `difference` and the list methods that do not add (parity 03-074). A `set<int>` parameter offered nothing at all: the editor looked for the cursor's statement with a binary search, which the type the parser adds for the set broke.

Checks: `cargo test --test it completion::`.
Gaps: forms, command arguments and a set of structs.
