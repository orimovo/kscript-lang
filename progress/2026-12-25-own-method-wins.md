# A type's own method wins over a built-in

Bug, also in 0.16.0 and 0.17.0: a method of a struct from another file or a package, with the name of a built-in such as `get`, was never called. `value->get("k")` ran the built-in map `get` with no diagnostic. Found in `2026-12-25-a11-storage-calls.md`.

| Change | Detail |
| --- | --- |
| Own method first | It now runs over a built-in and over an imported function of the same name |
| Type that this file does not import | `KS_METHOD`, not the built-in |
| `any` receiver | `KS_METHOD` if this file or one it imports declares a type with that method. `toJson` stays by the static type |
| A bare call, such as `kept->remove('name')` | Was `KS_METHOD_AMBIGUOUS` across files. Now calls the own method, as in one file |

Check: `cargo test --locked --all-features --test it -- own_methods:: records:: bare_updates::`. The names come from `kscript describe`, so a new built-in is covered without a change.
